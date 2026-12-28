//! Published outputs (§4.3): an MXL writer in the own domain and an NMOS Source,
//! Flow and Sender per published signal. The MXL flow id derives from
//! `NMOS_SEED` and the signal id, so downstream readers find the same flow after a
//! restart; another channel count than the output had first gives another id, because
//! the format of a flow never changes. Writers stay open across plan swaps;
//! unpublishing, or an IS-05 activation with `master_enable: false`, releases the
//! writer, which deletes the flow.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use mxl_nmos::{
    ids, media_types, ActiveConnection, Channel, Flow, Node, Rational, ResourceType, Role, Sender,
    Source, StagedConnection,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::engine::{Command, Engine, OutputWriter, Returned, MAX_OUTPUTS};
use crate::mix::Format;
use crate::mxlio::writer::WriterInstance;
use crate::mxlio::Api;
use crate::nmos::DEVICE_KEY;

/// What a published signal is written as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputSpec {
    pub signal: String,
    pub name: String,
    pub format: Format,
    pub commit: u32,
    /// The slot (1 …) of a virtual output (C7, signal `vout:<key or slot>`); `None`: published.
    pub virtual_slot: Option<usize>,
}

struct Published {
    spec: OutputSpec,
    slot: usize,
    flow: Uuid,
}

/// What is kept of an output over a restart (`outputs.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    /// The channel count it had first: this one has the plain flow id.
    channels: usize,
    /// Off by IS-05 (`master_enable: false`): published, but no flow is written.
    enabled: bool,
}

/// An output's state for the API and the metrics.
#[derive(Debug, Clone, Serialize)]
pub struct OutputStatus {
    pub signal: String,
    pub name: String,
    pub format: Format,
    pub channels: usize,
    pub commit_samples: u32,
    pub mxl_flow_id: Uuid,
    pub nmos_sender_id: Uuid,
    /// `false`: switched off by IS-05 (`master_enable: false`), no flow is written.
    pub nmos_enabled: bool,
    /// The slot of a virtual output (C7, signal `vout:<key or slot>`); `null`: published.
    pub virtual_output: Option<usize>,
    pub blocks: u64,
    pub commits: u64,
    pub errors: u64,
    pub commit_lag_ms: f64,
    /// How far the output's head index can trail TAI now (1.5.1: the output
    /// keeps its inputs' timestamps): read offset + the largest extra delay of
    /// its inputs + its look-ahead + one commit + one block. Readers of the
    /// flow need a read offset of at least this.
    pub write_delay_ms: f64,
    /// Processing latency of the bus (look-ahead, delay compensation).
    pub processing_latency_ms: f64,
    /// Input sample to output sample for local inputs (§4.4): read offset + one
    /// block + processing latency. Mirrored inputs add their extra delay.
    pub latency_ms: f64,
    /// The strip or bus a direct out or an insert send (C4, C5, 1.6.0) takes
    /// from, and its node; left out for the others (`signal` names the source).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// `direct-out` or `insert` for those.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
    /// An insert's measured round trip (C4): send to return, in ms; `null`
    /// until measured (the return correlates with the send). Inserts only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round_trip_ms: Option<Option<f64>>,
}

pub fn nmos_key(signal: &str) -> String {
    format!("out-{signal}")
}

/// The flow (`mxl`) or NMOS description of an output.
fn describe(spec: &OutputSpec, mxl: bool) -> String {
    let signal = &spec.signal;
    match (spec.virtual_slot, mxl) {
        (Some(n), _) => format!("mxl-audio-mixer virtual output {n}"),
        (None, true) => format!("mxl-audio-mixer output {signal}"),
        (None, false) => format!("MXL audio output {signal}"),
    }
}

pub struct Outputs {
    instance: Arc<WriterInstance>,
    domain_dir: PathBuf,
    domain_id: Uuid,
    seed: String,
    /// Label and history of the domain, to make it again.
    label: String,
    history_ns: u64,
    published: HashMap<String, Published>,
    /// Per signal, also of outputs that are not published now: an output that comes
    /// back with another channel count must not take the old flow id.
    kept: BTreeMap<String, Kept>,
    kept_path: PathBuf,
}

impl Outputs {
    pub fn new(
        api: Api,
        domain_dir: &Path,
        domain_id: Uuid,
        seed: &str,
        label: &str,
        history_ns: u64,
        state_dir: &Path,
    ) -> Result<Self, String> {
        let kept_path = state_dir.join("outputs.json");
        Ok(Self {
            instance: Arc::new(WriterInstance::new(api, domain_dir)?),
            domain_dir: domain_dir.to_path_buf(),
            domain_id,
            seed: seed.to_string(),
            label: label.to_string(),
            history_ns,
            published: HashMap::new(),
            kept: load_kept(&kept_path),
            kept_path,
        })
    }

    /// The flow id of `signal` with this many channels.
    fn mxl_flow_id(&self, signal: &str, channels: usize) -> Uuid {
        let first = self.kept.get(signal).map_or(channels, |k| k.channels);
        ids::derive_id(&self.seed, &flow_key(signal, channels, first))
    }

    /// Not switched off by IS-05.
    pub fn is_enabled(&self, signal: &str) -> bool {
        self.kept.get(signal).is_none_or(|k| k.enabled)
    }

    fn save_kept(&self) {
        let body = serde_json::to_vec_pretty(&self.kept).unwrap_or_default();
        if let Err(e) = crate::state::write_atomic(&self.kept_path, &body) {
            tracing::error!("saving the state of the outputs: {e}");
        }
    }

    /// Switch the sender of `signal` on or off (IS-05 `master_enable`): off releases
    /// its writer, so the flow goes; on makes the same flow again. `false`: it was so
    /// already. The other outputs go on.
    pub fn set_enabled(
        &mut self,
        engine: &mut Engine,
        node: &Node,
        signal: &str,
        on: bool,
    ) -> Result<bool, String> {
        let Some(p) = self.published.get(signal) else {
            return Err(format!("output {signal} is not published"));
        };
        if self.is_enabled(signal) == on {
            return Ok(false);
        }
        if on {
            // A writer the DSP thread gave back late would delete the new flow.
            engine.collect();
            let output = self.open(node, &p.spec, p.flow)?;
            engine.send(Command::SetOutput {
                slot: p.slot,
                output,
            });
        } else {
            engine.send(Command::ClearOutput { slot: p.slot });
            reclaim(engine, 1);
        }
        if let Some(k) = self.kept.get_mut(signal) {
            k.enabled = on;
        }
        self.save_kept();
        Ok(true)
    }

    pub fn is_published(&self, signal: &str) -> bool {
        self.published.contains_key(signal)
    }

    /// Published signal → output slot.
    pub fn slots(&self) -> HashMap<String, usize> {
        self.published
            .iter()
            .map(|(s, p)| (s.clone(), p.slot))
            .collect()
    }

    /// Make the published set equal to `specs`: unpublish what is gone, publish
    /// what is new, re-create what changed its layout or commit size, and update
    /// the NMOS labels of renamed ones.
    pub fn sync(&mut self, engine: &mut Engine, node: &Node, specs: &[OutputSpec]) -> Vec<String> {
        let mut errors = Vec::new();
        let gone: Vec<String> = self
            .published
            .iter()
            .filter(|(s, p)| {
                !specs.iter().any(|o| {
                    &o.signal == *s && o.format == p.spec.format && o.commit == p.spec.commit
                })
            })
            .map(|(s, _)| s.clone())
            .collect();
        // A sender that is off has no writer to wait for.
        let released = gone.iter().filter(|s| self.is_enabled(s)).count();
        for signal in gone {
            // With another format the sender stays: a pending scheduled activation
            // is kept, and the sender never answers 404.
            let erase = !specs.iter().any(|o| o.signal == signal);
            self.unpublish(engine, node, &signal, erase);
        }
        // Writers come back from the DSP thread and are freed (deleting their
        // flows) before a flow id is created again.
        reclaim(engine, released);
        let before = self.kept.clone();
        for (signal, k) in &mut self.kept {
            // Unpublished: it is on when it is published again.
            k.enabled |= !specs.iter().any(|o| &o.signal == signal);
        }
        for spec in specs {
            self.kept.entry(spec.signal.clone()).or_insert(Kept {
                channels: spec.format.channels(),
                enabled: true,
            });
        }
        if self.kept != before {
            self.save_kept();
        }
        for spec in specs {
            match self.published.get_mut(&spec.signal) {
                Some(p) if p.spec.name != spec.name => {
                    p.spec.name = spec.name.clone();
                    let (flow, spec) = (p.flow, p.spec.clone());
                    if let Err(e) = self.nmos(node, &spec, flow, false) {
                        errors.push(format!("output {}: NMOS: {e}", spec.signal));
                    }
                }
                Some(_) => {}
                None => {
                    if let Err(e) = self.publish(engine, node, spec) {
                        tracing::error!("output {}: {e}", spec.signal);
                        // The sender of the format before.
                        let _ = node.erase(ResourceType::Source, &nmos_key(&spec.signal));
                        errors.push(format!("output {}: {e}", spec.signal));
                    }
                }
            }
        }
        errors
    }

    /// The domain and flow id of a published output.
    pub fn ids(&self, signal: &str) -> Option<(Uuid, Uuid)> {
        self.published.get(signal).map(|p| (self.domain_id, p.flow))
    }

    /// The writer of an output's flow.
    fn open(
        &self,
        node: &Node,
        spec: &OutputSpec,
        flow: Uuid,
    ) -> Result<Box<OutputWriter>, String> {
        let key = nmos_key(&spec.signal);
        let def = serde_json::json!({
            "id": flow.to_string(),
            "source_id": node.resource_id(ResourceType::Source, &key).to_string(),
            "device_id": node.resource_id(ResourceType::Device, DEVICE_KEY).to_string(),
            "label": spec.name,
            "description": describe(spec, true),
            "format": "urn:x-nmos:format:audio",
            "tags": {"urn:x-nmos:tag:grouphint/v1.0": [mxl_nmos::group_hint(&spec.name, "Audio")]},
            "version": "0:0",
            "parents": [],
            "media_type": "audio/float32",
            "sample_rate": {"numerator": 48000, "denominator": 1},
            "channel_count": spec.format.channels(),
            "bit_depth": 32
        });
        // The domain can be gone (removed by another instance that stopped).
        let domain = crate::mxlio::domain::ensure_output_domain(
            &self.domain_dir,
            self.domain_id,
            &self.label,
            self.history_ns,
        )?;
        if domain.foreign {
            return Err(format!(
                "{} belongs to the domain {} now",
                self.domain_dir.display(),
                domain.id
            ));
        }
        let writer = self
            .instance
            .create_samples_writer(&def.to_string(), spec.commit)?;
        if writer.channels != spec.format.channels() {
            return Err(format!(
                "flow {flow} exists with {} channels, not {}",
                writer.channels,
                spec.format.channels()
            ));
        }
        Ok(Box::new(OutputWriter::new(writer, spec.commit as usize)))
    }

    fn publish(
        &mut self,
        engine: &mut Engine,
        node: &Node,
        spec: &OutputSpec,
    ) -> Result<(), String> {
        let used: Vec<usize> = self.published.values().map(|p| p.slot).collect();
        let slot = (0..MAX_OUTPUTS)
            .find(|s| !used.contains(s))
            .ok_or("no free output slot")?;
        let flow = self.mxl_flow_id(&spec.signal, spec.format.channels());
        if self.is_enabled(&spec.signal) {
            let output = self.open(node, spec, flow)?;
            engine.send(Command::SetOutput { slot, output });
        }
        self.remove_dead_flows(&spec.signal, flow);
        self.nmos(node, spec, flow, true)
            .map_err(|e| format!("NMOS: {e}"))?;
        tracing::info!(output = %spec.signal, %flow, channels = spec.format.channels(), commit = spec.commit, "output published");
        self.published.insert(
            spec.signal.clone(),
            Published {
                spec: spec.clone(),
                slot,
                flow,
            },
        );
        Ok(())
    }

    /// Flows of this output that nobody writes: a killed process left them, and this
    /// one writes another flow id, or none because the output is off.
    fn remove_dead_flows(&self, signal: &str, flow: Uuid) {
        let own = Format::ALL.map(|f| f.channels());
        // 0 is no channel count: the plain id.
        let ids = own
            .iter()
            .map(|&n| flow_key(signal, n, 0))
            .chain([flow_key(signal, 0, 0)]);
        for id in ids.map(|key| ids::derive_id(&self.seed, &key)) {
            if (id != flow || !self.is_enabled(signal))
                && crate::mxlio::domain::remove_dead_flow(&self.domain_dir, self.domain_id, id)
            {
                tracing::info!(output = signal, flow = %id, "flow of a killed process removed");
            }
        }
    }

    fn nmos(
        &self,
        node: &Node,
        spec: &OutputSpec,
        flow: Uuid,
        first: bool,
    ) -> Result<(), mxl_nmos::Error> {
        let key = nmos_key(&spec.signal);
        let channels = spec
            .format
            .labels()
            .iter()
            .map(|l| Channel {
                label: l.to_string(),
                symbol: Format::symbol(l).map(str::to_string),
            })
            .collect();
        let description = describe(spec, false);
        let mut source = Source::audio(&key, DEVICE_KEY, channels);
        source.label = spec.name.clone();
        source.description = description.clone();
        mxl_nmos::add_group_hint(&mut source.tags, &spec.name, "Audio");
        node.insert_source(source)?;
        let mut f = Flow::audio(
            &key,
            &key,
            DEVICE_KEY,
            media_types::AUDIO_FLOAT32,
            Rational::new(48_000, 1),
            Some(32),
        );
        f.label = spec.name.clone();
        f.description = description.clone();
        mxl_nmos::add_group_hint(&mut f.tags, &spec.name, "Audio");
        node.insert_flow(f)?;
        let before = node
            .staged(Role::Sender, &key)
            .zip(node.active(Role::Sender, &key));
        let mut sender = Sender::mxl(&key, &key, DEVICE_KEY);
        sender.label = spec.name.clone();
        sender.description = description;
        sender.mxl_domain_id = Some(self.domain_id);
        sender.mxl_flow_id = Some(flow);
        mxl_nmos::add_group_hint(&mut sender.tags, &spec.name, "Audio");
        node.insert_sender(sender)?;
        if first {
            let master_enable = self.is_enabled(&spec.signal);
            // After a format change only the ids are new: what a controller has staged
            // (a scheduled "off") stays.
            let (staged, active) = before.unwrap_or((
                StagedConnection {
                    master_enable,
                    ..Default::default()
                },
                ActiveConnection::default(),
            ));
            node.set_staged(
                Role::Sender,
                &key,
                StagedConnection {
                    mxl_domain_id: Some(self.domain_id).into(),
                    mxl_flow_id: Some(flow).into(),
                    ..staged
                },
            )?;
            node.set_active(
                Role::Sender,
                &key,
                ActiveConnection {
                    master_enable,
                    mxl_domain_id: Some(self.domain_id),
                    mxl_flow_id: Some(flow),
                    ..active
                },
            )?;
        }
        Ok(())
    }

    /// Release the writer; `erase`: and its NMOS resources.
    fn unpublish(&mut self, engine: &mut Engine, node: &Node, signal: &str, erase: bool) {
        let Some(p) = self.published.remove(signal) else {
            return;
        };
        engine.send(Command::ClearOutput { slot: p.slot });
        if erase {
            if let Err(e) = node.erase(ResourceType::Source, &nmos_key(signal)) {
                tracing::warn!(output = signal, "NMOS erase: {e}");
            }
        }
        tracing::info!(output = signal, flow = %p.flow, "output unpublished");
    }

    pub fn status(&self, engine: &Engine, node: &Node) -> Vec<OutputStatus> {
        let mut out: Vec<OutputStatus> = self
            .published
            .values()
            .map(|p| {
                let c = &engine.counters.outputs[p.slot];
                use std::sync::atomic::Ordering::Relaxed;
                OutputStatus {
                    signal: p.spec.signal.clone(),
                    name: p.spec.name.clone(),
                    format: p.spec.format,
                    channels: p.spec.format.channels(),
                    commit_samples: p.spec.commit,
                    mxl_flow_id: p.flow,
                    nmos_sender_id: node
                        .resource_id(ResourceType::Sender, &nmos_key(&p.spec.signal)),
                    nmos_enabled: self.is_enabled(&p.spec.signal),
                    virtual_output: p.spec.virtual_slot,
                    blocks: c.blocks.load(Relaxed),
                    commits: c.commits.load(Relaxed),
                    errors: c.errors.load(Relaxed),
                    commit_lag_ms: c.commit_lag_us.load(Relaxed) as f64 / 1000.0,
                    write_delay_ms: f64::from(c.write_delay_samples.load(Relaxed)) / 48.0,
                    processing_latency_ms: 0.0,
                    latency_ms: 0.0,
                    source: None,
                    node: None,
                    kind: None,
                    round_trip_ms: None,
                }
            })
            .collect();
        out.sort_by(|a, b| a.signal.cmp(&b.signal));
        out
    }
}

/// The name a flow id derives from. An output with the channel count it had `first`
/// has the plain one (as before 1.9.0); any other count is another flow.
fn flow_key(signal: &str, channels: usize, first: usize) -> String {
    if channels == first {
        format!("output/{signal}/mxl-flow")
    } else {
        format!("output/{signal}/mxl-flow/{channels}ch")
    }
}

fn load_kept(path: &Path) -> BTreeMap<String, Kept> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            tracing::error!(
                "{} is not readable ({e}): every sender starts switched on",
                path.display()
            );
            BTreeMap::new()
        }),
        Err(_) => BTreeMap::new(),
    }
}

/// Wait until the DSP thread has handed back `writers` released writers (at most
/// 200 ms) and free them.
fn reclaim(engine: &mut Engine, mut writers: usize) {
    let until = Instant::now() + Duration::from_millis(200);
    while writers > 0 && Instant::now() < until {
        match engine.returned.pop() {
            Ok(item) => {
                if matches!(item, Returned::Output(_)) {
                    writers -= 1;
                }
                drop(item);
            }
            Err(_) => std::thread::sleep(Duration::from_millis(1)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_channel_count_is_another_flow() {
        // The first format keeps the id of 1.8.0.
        assert_eq!(flow_key("main", 2, 2), "output/main/mxl-flow");
        assert_eq!(flow_key("main", 6, 2), "output/main/mxl-flow/6ch");
        assert_eq!(flow_key("main", 6, 6), "output/main/mxl-flow");
    }

    #[test]
    fn a_broken_state_file_starts_with_every_sender_on() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("outputs.json");
        assert!(load_kept(&path).is_empty());
        std::fs::write(&path, "{").unwrap();
        assert!(load_kept(&path).is_empty());
        std::fs::write(&path, r#"{"main": {"channels": 2, "enabled": false}}"#).unwrap();
        assert!(!load_kept(&path)["main"].enabled);
    }
}
