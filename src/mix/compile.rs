//! The plan compiler (§2): mix → execution plan.
//!
//! Signals are emitted in dependency order (a signal after every signal it reads
//! through a send or a key; block-delay sends excepted). A strip is patch → trim →
//! chain → fader → panner; a bus is the sum of its sends → chain → fader. Sends
//! into a bus are delay-compensated (§4.4) unless the bus turns it off; a
//! block-delay send reads its source as it was one block earlier. Then the
//! published outputs (width mapping → output slot).
//!
//! Every gain node and processor has a key (`strip/<id>/fader`, `proc/<id>/<node>`,
//! `send/<from>/<to>`, …) that maps to a stable [`NodeId`], and a signature of its
//! wiring: the control side carries values and state over a swap only when the
//! signature is the same.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use super::chain::{Category, Proc, ProcKind};
use super::format::{pan_gains, stereo_matrix, width_matrix, Format, Laws};
use super::model::{Db, InputSet, Kind, Mix, MonitorFeed, OutputSource, Patch, Tap};
use super::room::{channel_gains, check_matrix, Monitor, SoloKind, Source};
use super::talkback::{destination_gains, dims_control_room, MicInfo, Talking};
use crate::engine::plan::{NodeId, Plan, PlanBuilder, Processor, Span, Step, MAX_NODE_VALUES};

/// A gain node of a compiled plan, as the control side remembers it.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutNode {
    pub index: u32,
    pub signature: u64,
    pub values: Vec<f32>,
}

/// A compiled plan and what the control side needs to know about it.
pub struct Compiled {
    pub plan: Plan,
    pub nodes: HashMap<NodeId, LayoutNode>,
    pub procs: HashMap<NodeId, LayoutNode>,
    /// `(signal id, first meter channel, channels)`.
    pub meters: Vec<(String, u32, usize)>,
    /// `(signal id, node id, node meter slot, metered bands)`.
    pub node_meters: Vec<(String, String, usize, usize)>,
    /// Processing latency of each signal's post-fader point, in samples.
    pub latency: HashMap<String, usize>,
    /// Processing latency of each published signal at its output's tap.
    pub output_latency: HashMap<String, usize>,
    /// Equal for two compiles exactly when only values differ.
    pub structure: u64,
    /// The inserts' round-trip probes: (output key, probe index, the insert's
    /// signature: its return), C4.
    pub probes: Vec<(String, usize, u64)>,
}

#[derive(Default)]
pub struct Compiler {
    ids: HashMap<String, NodeId>,
    /// The signal and tap the analyser (spectrum, goniometer) reads, if any.
    pub analysis: Option<(String, Tap)>,
    /// The gain of each AFV strip's AFV node (1 open, its depth closed).
    pub afv: HashMap<String, f32>,
    /// The gain of each auto node per channel (auto-level × auto-mix × ducking,
    /// §8; 1 when absent or of another width).
    pub auto: HashMap<String, Vec<f32>>,
    /// The VAD tap slot of each analysed signal (§8.1).
    pub vad_slots: HashMap<String, usize>,
    /// Who is soloed, and how (the control room's runtime state).
    pub solo: std::collections::BTreeMap<String, SoloKind>,
    /// The stream slot of each monitor (by id) someone listens to.
    pub streams: HashMap<String, usize>,
    /// The personal monitors of browser clients (runtime).
    pub personal: Vec<Personal>,
    /// Who talks to what (talkback, runtime).
    pub talking: Talking,
    /// The engine's talkback slot of each browser microphone (runtime).
    pub browser_mics: std::collections::BTreeMap<String, usize>,
    /// The engine input index of talkback slot 0 (after the MXL inputs).
    pub talk_base: usize,
    /// What the monitors that follow solo play instead of their source
    /// (listen-back, runtime).
    pub listen_back: Option<Source>,
    /// The id (key or slot number) and format of each virtual output (C7),
    /// slot 1 first; its output slot is `outputs[vout_key(id)]`.
    pub vouts: Vec<(String, Format)>,
}

/// The output key of virtual output `id` (its key, else its slot number): its
/// published signal, NMOS key `out-vout:<id>` (a colon: no signal id has one).
pub fn vout_key(id: &str) -> String {
    format!("vout:{id}")
}

/// A talkback mic with where the engine reads it (input index, channel).
struct MicSource {
    info: MicInfo,
    input: u32,
    channel: u32,
}

impl Compiler {
    fn mic_sources(&self, mix: &Mix) -> Vec<MicSource> {
        let t = &mix.control_room.talkback;
        let configured = t.mics.iter().map(|m| MicSource {
            info: MicInfo {
                id: m.id.clone(),
                priority: m.priority,
                level_db: m.level_db,
                dims_control_room: m.dims_control_room,
            },
            input: (m.input - 1) as u32,
            channel: (m.channel - 1) as u32,
        });
        let browser = self.browser_mics.iter().map(|(id, slot)| MicSource {
            info: MicInfo {
                id: id.clone(),
                priority: t.browser_priority,
                level_db: 0.0,
                dims_control_room: false,
            },
            input: (self.talk_base + slot) as u32,
            channel: 0,
        });
        configured.chain(browser).collect()
    }
}

/// A browser client's own monitor path (§10.1 personal monitoring): stereo, its
/// own source and its own solo; with `monitor.follows_solo` it also plays the
/// control room's PFL/AFL while it has no solo of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct Personal {
    pub monitor: Monitor,
    pub solo: std::collections::BTreeMap<String, SoloKind>,
    pub created: std::time::Instant,
}

/// A stereo solo bus of `soloed` (PFL from the pre-fader tap with `pfl_trim_db`,
/// AFL from the output tap); none without solos. Node keys start with `key`.
fn build_solo_bus(
    c: &mut Build,
    mix: &Mix,
    taps: &HashMap<String, Taps>,
    soloed: &std::collections::BTreeMap<String, SoloKind>,
    pfl_trim_db: f64,
    key: &str,
) -> Option<Span> {
    if soloed.is_empty() {
        return None;
    }
    let soloed = &expand_solo(mix, soloed);
    let laws = mix.settings.laws();
    let bus = c.b.buffers(2);
    c.b.step(Step::Clear { dst: bus });
    for (id, kind) in soloed {
        let tap = match kind {
            SoloKind::Pfl => Tap::PreFader,
            SoloKind::Afl => mix.default_tap(id),
        };
        let (Some(t), Some(from)) = (taps.get(id), mix.tap_format(id, &tap)) else {
            continue;
        };
        let src = t.get(&tap).0;
        let w = width_matrix(from, Format::Stereo, &laws);
        let coefficients = c.b.coefficients(&w);
        let gain = match kind {
            SoloKind::Pfl => Db(pfl_trim_db).gain() as f32,
            SoloKind::Afl => 1.0,
        };
        let node = c.node(
            format!("{key}/{id}"),
            (format_name(from), *kind, matrix_hash(&w), t.chain),
            vec![gain],
        );
        c.b.step(Step::Send {
            node,
            src,
            dst: bus,
            coefficients,
        });
    }
    Some(bus)
}

/// Solos with every soloed VCA replaced by its members (a member's own solo wins).
fn expand_solo(
    mix: &Mix,
    soloed: &std::collections::BTreeMap<String, SoloKind>,
) -> std::collections::BTreeMap<String, SoloKind> {
    let mut out: std::collections::BTreeMap<String, SoloKind> = soloed
        .iter()
        .filter(|(id, _)| mix.vca(id).is_none())
        .map(|(id, k)| (id.clone(), *k))
        .collect();
    for (id, kind) in soloed.iter().filter(|(id, _)| mix.vca(id).is_some()) {
        for m in mix.vca_members(id) {
            out.entry(m).or_insert(*kind);
        }
    }
    out
}

impl Compiler {
    /// A compiler whose talkback slots start at engine input `talk_base`.
    pub fn with_talk_base(talk_base: usize) -> Self {
        Self {
            talk_base,
            ..Self::default()
        }
    }

    /// The node id of `key` (e.g. `strip/vox/afv`), once it has been compiled.
    pub fn node_id(&self, key: &str) -> Option<NodeId> {
        self.ids.get(key).copied()
    }
}

/// A signal's tap points and their latencies.
#[derive(Clone)]
struct Taps {
    input: Span,
    /// The latency at the input: a strip read from signals of the mix (D1).
    input_latency: usize,
    chain_in: Span,
    after: Vec<(String, Span, usize)>,
    pre_eq: (Span, usize),
    post_eq: (Span, usize),
    pre_dynamics: (Span, usize),
    post_dynamics: (Span, usize),
    pre_fader: (Span, usize),
    /// The chain's end (after the fader stage and every node after it).
    post: (Span, usize),
    pan: Span,
    /// Where the meter reads: a strip's after its fader and before its mute
    /// (A3), a bus's its output.
    meter: Span,
    /// Hash of the chain's structure: a change rewires the signal's outputs.
    chain: u64,
}

impl Taps {
    fn get(&self, tap: &Tap) -> (Span, usize) {
        let total = self.post.1;
        match tap {
            Tap::Input => (self.input, self.input_latency),
            Tap::PreEq => self.pre_eq,
            Tap::PostEq => self.post_eq,
            Tap::PreDynamics => self.pre_dynamics,
            Tap::PostDynamics => self.post_dynamics,
            Tap::PreFader => self.pre_fader,
            Tap::PostFader => self.post,
            Tap::PostPan => (self.pan, total),
            Tap::After(id) => self
                .after
                .iter()
                .find(|(n, _, _)| n == id)
                .map(|(_, s, l)| (*s, *l))
                .unwrap_or((self.chain_in, self.input_latency)),
        }
    }
}

/// A width matrix in a node's signature: a change of the coefficients (a law
/// or a down-mix) rewires the node with a fade; the same coefficients keep it.
fn matrix_hash(m: &[f32]) -> u64 {
    hash(m.iter().map(|g| g.to_bits()).collect::<Vec<_>>())
}

fn hash(value: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

pub fn format_name(f: Format) -> &'static str {
    match f {
        Format::Mono => "mono",
        Format::Stereo => "stereo",
        Format::Lcr => "3.0",
        Format::Surround51 => "5.1",
        Format::Surround71 => "7.1",
        Format::Surround514 => "5.1.4",
        Format::Surround714 => "7.1.4",
    }
}

struct Build<'a> {
    b: PlanBuilder,
    compiler: &'a mut Compiler,
    ramp: u32,
    nodes: HashMap<NodeId, LayoutNode>,
    procs: HashMap<NodeId, LayoutNode>,
    node_meters: Vec<(String, String, usize, usize)>,
    structure: DefaultHasher,
    /// Direct outs and insert sends (C4, C5), published after the signals.
    endpoints: Vec<Endpoint>,
    /// Meters of inserts: (key, first channel, channels).
    extra_meters: Vec<(String, u32, usize)>,
    /// Inserts' round-trip probes: (output key, send meter, return meter, signature).
    probes: Vec<(String, u32, u32, u64)>,
}

impl Build<'_> {
    fn id(&mut self, key: &str) -> NodeId {
        let next = self.compiler.ids.len() as NodeId;
        *self.compiler.ids.entry(key.to_string()).or_insert(next)
    }

    fn node(&mut self, key: String, signature: impl Hash, values: Vec<f32>) -> u32 {
        let id = self.id(&key);
        let signature = hash((&key, signature));
        let index = self.b.node(id, &values, self.ramp);
        signature.hash(&mut self.structure);
        self.nodes.insert(
            id,
            LayoutNode {
                index,
                signature,
                values,
            },
        );
        index
    }

    /// Add a processor of `kind` keyed `key`; returns its index.
    fn processor(
        &mut self,
        key: String,
        kind: &ProcKind,
        values: Vec<f32>,
        channels: usize,
        meter: usize,
    ) -> u32 {
        let id = self.id(&key);
        let signature = hash((&key, kind.signature(), channels));
        signature.hash(&mut self.structure);
        let block = self.b.block();
        let index = self
            .b
            .processor(Processor::new(id, kind, &values, channels, block, meter));
        self.procs.insert(
            id,
            LayoutNode {
                index,
                signature,
                values,
            },
        );
        index
    }

    fn state(
        &mut self,
        key: String,
        channels: usize,
        make: impl FnOnce(NodeId) -> Processor,
    ) -> u32 {
        let id = self.id(&key);
        let signature = hash((&key, channels));
        signature.hash(&mut self.structure);
        let index = self.b.processor(make(id));
        self.procs.insert(
            id,
            LayoutNode {
                index,
                signature,
                values: Vec::new(),
            },
        );
        index
    }

    /// The auto gain node `key` of `signal` on `src`; returns its output.
    fn auto_node(
        &mut self,
        key: &str,
        signal: &str,
        format: Format,
        chain: u64,
        src: Span,
    ) -> Span {
        let n = format.channels();
        let g = match self.compiler.auto.get(signal) {
            Some(g) if g.len() == n => g.clone(),
            _ => vec![1.0; n],
        };
        let node = self.node(key.to_string(), (format_name(format), chain), g);
        let dst = self.b.buffers(n);
        self.b.step(Step::Gain { node, src, dst });
        dst
    }

    /// Copy `src`'s channels to `signal`'s VAD tap slot, if it has one.
    fn vad_tap(&mut self, signal: &str, src: Span) {
        let Some(&slot) = self.compiler.vad_slots.get(signal) else {
            return;
        };
        (signal, "vad", slot).hash(&mut self.structure);
        self.b.step(Step::Vad {
            src,
            slot: slot as u32,
        });
    }

    fn single(&self, span: Span, i: usize) -> Span {
        Span {
            start: span.start + i as u32,
            len: 1,
        }
    }

    /// The gain step of node `key` on `src`; returns its output.
    fn gain(&mut self, key: String, signature: impl Hash, values: Vec<f32>, src: Span) -> Span {
        let n = values.len();
        let node = self.node(key, signature, values);
        let dst = self.b.buffers(n);
        self.b.step(Step::Gain { node, src, dst });
        dst
    }

    /// The fader stage on `src`: (where the strip's meter reads, its output).
    fn fader_stage(&mut self, stage: &FaderStage, src: Span) -> (Span, Span) {
        let (k, sig, v) = &stage.fader;
        let mut level = self.gain(k.clone(), sig, v.clone(), src);
        if let Some((k, sig, v)) = &stage.afv {
            level = self.gain(k.clone(), sig, v.clone(), level);
        }
        let out = match &stage.mute {
            Some((k, sig, v)) => self.gain(k.clone(), sig, v.clone(), level),
            None => level,
        };
        (level, out)
    }

    /// An insert (C4) on `src` of `signal` (`n` channels): the send (level,
    /// meter, the output `key`), the return (an input's channels at a level,
    /// metered) and the switch between the dry signal and the return. Returns
    /// the insert's output.
    #[allow(clippy::too_many_arguments)]
    fn insert(
        &mut self,
        signal: &str,
        p: &Proc,
        format: Format,
        src: Span,
        latency: usize,
    ) -> Span {
        let ProcKind::Insert {
            send_db,
            return_db,
            return_input,
            return_channel,
            ..
        } = &p.kind
        else {
            return src;
        };
        let n = format.channels();
        let base = format!("insert/{signal}/{}", p.id);
        let shape = (format_name(format), p.kind.signature());
        let send = self.gain(
            format!("{base}/send"),
            shape,
            vec![Db(*send_db).gain() as f32; n],
            src,
        );
        let key = super::chain::output_key(signal, &p.id, &p.kind);
        let send_meter = self.b.meter(n);
        self.b.step(Step::Meter {
            src: send,
            slot: send_meter,
        });
        self.extra_meters
            .push((format!("insert:{key}:send"), send_meter, n));
        self.endpoints.push(Endpoint {
            key: key.clone(),
            src: send,
            latency,
            from: format,
            to: None,
            open: true,
            chain: hash(shape),
            downmix_set: None,
        });
        let Some(input) = return_input else {
            return src;
        };
        let raw = self.b.buffers(n);
        for ch in 0..n {
            let dst = self.b.buffer(raw, ch);
            self.b.step(Step::Patch {
                input: (*input - 1) as u32,
                channel: (*return_channel - 1 + ch) as u32,
                dst,
            });
        }
        let ret = self.gain(
            format!("{base}/return"),
            shape,
            vec![Db(*return_db).gain() as f32; n],
            raw,
        );
        let return_meter = self.b.meter(n);
        self.b.step(Step::Meter {
            src: ret,
            slot: return_meter,
        });
        self.extra_meters
            .push((format!("insert:{key}:return"), return_meter, n));
        self.probes
            .push((key, send_meter, return_meter, hash(shape)));
        // Bypass ramps between the dry signal and the return.
        let wet = if p.bypass { 0.0 } else { 1.0 };
        let dry = self.gain(format!("{base}/dry"), shape, vec![1.0 - wet; n], src);
        let wet = self.gain(format!("{base}/wet"), shape, vec![wet; n], ret);
        let out = self.b.buffers(n);
        // The dry and the wet path are sent (added) into it: from silence every block.
        self.b.step(Step::Clear { dst: out });
        let coefficients = self
            .b
            .coefficients(&width_matrix(format, format, &Laws::default()));
        for (k, from) in [("dryin", dry), ("wetin", wet)] {
            let node = self.node(format!("{base}/{k}"), shape, vec![1.0]);
            self.b.step(Step::Send {
                node,
                src: from,
                dst: out,
                coefficients,
            });
        }
        out
    }

    /// A processing node `p` of `signal` (`n` channels) on `src`: the M/S /
    /// width node as a gain matrix (D3), every other as a processor. Returns
    /// its output and the latency it adds.
    fn process(
        &mut self,
        signal: &str,
        p: &Proc,
        n: usize,
        src: Span,
        taps: &HashMap<String, Taps>,
    ) -> (Span, usize) {
        if let ProcKind::Width {
            width_pct,
            input: mode_in,
            output: mode_out,
        } = &p.kind
        {
            let values = if p.bypass {
                vec![1.0, 0.0, 0.0, 1.0]
            } else {
                super::spatial::width_matrix(*width_pct, *mode_in, *mode_out)
                    .iter()
                    .map(|v| *v as f32)
                    .collect()
            };
            let node = self.node(
                format!("proc/{signal}/{}", p.id),
                p.kind.signature(),
                values,
            );
            let dst = self.b.buffers(n);
            self.b.step(Step::Matrix { node, src, dst });
            return (dst, 0);
        }
        let key = p
            .kind
            .key()
            .and_then(|k| taps.get(&k.signal).map(|t| t.get(&k.tap).0))
            .unwrap_or_default();
        let meter = self.b.node_meter();
        self.node_meters.push((
            signal.to_string(),
            p.id.clone(),
            meter,
            p.kind.metered_bands(),
        ));
        let proc = self.processor(
            format!("proc/{signal}/{}", p.id),
            &p.kind,
            p.values(),
            n,
            meter,
        );
        let dst = self.b.buffers(n);
        self.b.step(Step::Process {
            proc,
            src,
            dst,
            key,
        });
        (dst, p.kind.latency())
    }

    /// Emit a signal's chain on `input`; returns the taps it defines (C3,
    /// 1.6.0: the chain is the whole flow between the trim, or the sum, and the
    /// panner). With `stage` the fader stage runs where the chain's `fader`
    /// node is, or after the chain. With `auto` (the node key, format and chain
    /// hash of a signal with an auto gain) the gain goes where the chain's
    /// `auto` node is, or just before the fader stage (just after it with
    /// `FaderStage::auto_after`); the VAD always reads at its input. Direct outs and insert sends are collected as endpoints.
    ///
    /// A node that cannot run on `format` (C10) passes the signal through, as
    /// does a surround panner (it acts at the strip's panner, D5); the M/S /
    /// width node is a gain matrix (D3).
    #[allow(clippy::too_many_arguments)]
    fn chain(
        &mut self,
        signal: &str,
        chain: &[Proc],
        raw: Span,
        input: Span,
        format: Format,
        strip: bool,
        taps: &HashMap<String, Taps>,
        auto: Option<(String, Format, u64)>,
        stage: Option<&FaderStage>,
    ) -> ChainOut {
        let n = format.channels();
        let mut cur = input;
        let mut latency = 0;
        let mut after = Vec::new();
        let mut vad = None;
        let explicit_auto = chain.iter().any(|p| p.kind == (ProcKind::Auto {}));
        let marked = chain.iter().any(|p| p.kind == (ProcKind::Fader {}));
        let mut pre_fader = None;
        let mut meter = None;
        // The fader stage on `cur`, and the default auto gain (no automixer
        // node) before it, or after it on a strip made since 1.7.0.
        let auto_after = stage.is_some_and(|s| s.auto_after);
        let mut fader = |b: &mut Self, cur: &mut Span, vad: &mut Option<Span>, latency: usize| {
            let default_auto = auto.as_ref().filter(|_| !explicit_auto);
            if let (Some((key, format, sig)), false) = (default_auto, auto_after) {
                *vad = Some(*cur);
                *cur = b.auto_node(key, signal, *format, *sig, *cur);
            }
            pre_fader = Some((*cur, latency));
            if let Some(stage) = stage {
                let (level, out) = b.fader_stage(stage, *cur);
                meter = Some(level);
                *cur = out;
            }
            // After the fader the VAD reads there too, at the auto gain's input:
            // a closed fader has no voice to detect.
            if let (Some((key, format, sig)), true) = (default_auto, auto_after) {
                *vad = Some(*cur);
                *cur = b.auto_node(key, signal, *format, *sig, *cur);
            }
        };
        for p in chain {
            // A node on a direct out's path runs there (C4); its place keeps
            // the positions of the flow's taps.
            if p.branch.is_some() {
                after.push((p.id.clone(), cur, latency));
                continue;
            }
            if p.kind == (ProcKind::Fader {}) {
                fader(self, &mut cur, &mut vad, latency);
                after.push((p.id.clone(), cur, latency));
                continue;
            }
            if p.kind.supports(format, strip).is_err()
                || matches!(p.kind, ProcKind::SurroundPan { .. })
            {
                after.push((p.id.clone(), cur, latency));
                continue;
            }
            match &p.kind {
                ProcKind::Auto {} => {
                    if let (Some((key, format, sig)), false) = (&auto, p.bypass) {
                        vad = Some(cur);
                        cur = self.auto_node(key, signal, *format, *sig, cur);
                    }
                }
                ProcKind::DirectOut {
                    format: to,
                    commit_samples,
                    downmix_set,
                    pre_trim,
                } => {
                    // Its own path (C4, 1.7.0): the nodes on it, from its tap
                    // (before the trim with `pre_trim`, C5).
                    let (mut src, mut lat) = if *pre_trim { (raw, 0) } else { (cur, latency) };
                    for b in chain
                        .iter()
                        .filter(|b| b.branch.as_deref() == Some(p.id.as_str()))
                    {
                        if b.kind.supports(format, strip).is_ok() {
                            let (out, l) = self.process(signal, b, n, src, taps);
                            src = out;
                            lat += l;
                        }
                    }
                    self.endpoints.push(Endpoint {
                        key: super::chain::output_key(signal, &p.id, &p.kind),
                        src,
                        latency: lat,
                        from: format,
                        to: *to,
                        open: !p.bypass,
                        chain: hash((commit_samples, &p.id, pre_trim)),
                        downmix_set: downmix_set.clone(),
                    });
                }
                ProcKind::Insert { .. } => {
                    cur = self.insert(signal, p, format, cur, latency);
                }
                _ => {
                    let (out, l) = self.process(signal, p, n, cur, taps);
                    latency += l;
                    cur = out;
                }
            }
            after.push((p.id.clone(), cur, latency));
        }
        if !marked {
            fader(self, &mut cur, &mut vad, latency);
        }
        let at = |pos: usize| -> (Span, usize) {
            if pos == 0 {
                (input, 0)
            } else {
                (after[pos - 1].1, after[pos - 1].2)
            }
        };
        let (fe, le) = Mix::category_span(chain, Category::Eq);
        let (fd, ld) = Mix::category_span(chain, Category::Dynamics);
        let named = [at(fe), at(le), at(fd), at(ld)];
        let pre_fader = pre_fader.expect("the fader stage ran");
        ChainOut {
            named,
            pre_fader,
            meter: meter.unwrap_or(cur),
            post: (cur, latency),
            vad: vad.unwrap_or(pre_fader.0),
            after,
        }
    }
}

/// A signal's fader stage (C3): the strip's fader, audio-follows-video and
/// mute, or a bus's fader: (node key, signature, values) each.
struct FaderStage {
    /// The default auto gain (no automixer node) comes after the fader stage,
    /// not before it: strips made since 1.7.0 (`Strip::auto_after_fader`).
    auto_after: bool,
    fader: (String, u64, Vec<f32>),
    afv: Option<(String, u64, Vec<f32>)>,
    mute: Option<(String, u64, Vec<f32>)>,
}

/// What a chain gives its signal.
struct ChainOut {
    /// After each node: (node id, buffer, latency).
    after: Vec<(String, Span, usize)>,
    /// Pre-EQ, post-EQ, pre-dynamics, post-dynamics.
    named: [(Span, usize); 4],
    /// The fader stage's input.
    pre_fader: (Span, usize),
    /// Where a strip's meter reads: after its fader, before its mute.
    meter: Span,
    /// The chain's end (post-fader).
    post: (Span, usize),
    /// Where the VAD reads (the auto gain's input).
    vad: Span,
}

/// A direct out or an insert send (C4, C5): published as output `key`.
struct Endpoint {
    key: String,
    src: Span,
    latency: usize,
    from: Format,
    /// The flow's layout; `None`: `from`.
    to: Option<Format>,
    /// `false`: a bypassed direct out writes silence.
    open: bool,
    chain: u64,
    /// A direct out's down-mix preset into a narrower `to` (C3); `None`: the
    /// mix's default.
    downmix_set: Option<String>,
}

/// A control-room source (a signal at its default tap, or an input as
/// stereo, as a monitor reads it): its buffer, format, name and chain hash.
fn room_source(
    c: &mut Build,
    mix: &Mix,
    taps: &HashMap<String, Taps>,
    source: &Source,
) -> Option<(Span, Format, String, u64)> {
    match source {
        Source::Signal(id) => {
            let tap = mix.default_tap(id);
            let (t, from) = (taps.get(id)?, mix.tap_format(id, &tap)?);
            Some((t.get(&tap).0, from, id.clone(), t.chain))
        }
        Source::Input(i) => {
            let pin = c.b.buffers(2);
            for ch in 0..2 {
                let dst = c.b.buffer(pin, ch);
                c.b.step(Step::Patch {
                    input: (*i - 1) as u32,
                    channel: ch as u32,
                    dst,
                });
            }
            Some((pin, Format::Stereo, format!("input {i}"), 0))
        }
    }
}

fn chain_hash(chain: &[Proc]) -> u64 {
    hash(
        chain
            .iter()
            .map(|p| (&p.id, p.kind.signature()))
            .collect::<Vec<_>>(),
    )
}

impl Compiler {
    /// Compile `mix`. `outputs` and `loudness` map a signal to its output and
    /// loudness meter slot; signals without one are left out. New nodes ramp in
    /// over `ramp` samples.
    pub fn compile(
        &mut self,
        mix: &Mix,
        block: usize,
        ramp: u32,
        outputs: &HashMap<String, usize>,
        loudness: &HashMap<String, usize>,
    ) -> Compiled {
        let laws = mix.settings.laws();
        let mut c = Build {
            b: PlanBuilder::new(block),
            compiler: self,
            ramp,
            nodes: HashMap::new(),
            procs: HashMap::new(),
            node_meters: Vec::new(),
            structure: DefaultHasher::new(),
            endpoints: Vec::new(),
            extra_meters: Vec::new(),
            probes: Vec::new(),
        };
        let mut taps: HashMap<String, Taps> = HashMap::new();
        let mut meters = Vec::new();
        let mut latency = HashMap::new();
        // Each control-room monitor's output and format, for the virtual outputs.
        let mut monitor_out: HashMap<String, (Span, Format)> = HashMap::new();

        // Talkback mics: one mono buffer each, metered as `talkback:<id>`.
        let mics = c.compiler.mic_sources(mix);
        let talking = c.compiler.talking.clone();
        let mut mic_bufs: HashMap<String, Span> = HashMap::new();
        for m in &mics {
            let dst = c.b.buffers(1);
            let buffer = c.b.buffer(dst, 0);
            c.b.step(Step::Patch {
                input: m.input,
                channel: m.channel,
                dst: buffer,
            });
            (&m.info.id, m.input, m.channel).hash(&mut c.structure);
            let key = format!("talkback:{}", m.info.id);
            let slot = c.b.meter(1);
            c.b.step(Step::Meter { src: dst, slot });
            meters.push((key, slot, 1));
            mic_bufs.insert(m.info.id.clone(), dst);
        }
        let mic_infos: Vec<MicInfo> = mics.iter().map(|m| m.info.clone()).collect();
        // VCAs and mute groups (§9) act on the fader nodes' values only.
        let vca_effects = mix.vca_effects();
        let grouped = mix.group_muted();
        let soloed_signals = expand_solo(mix, &c.compiler.solo);
        let auto_signals = mix.auto_signals();

        // Every send, the mix-minus buses' mirrored ones too (§5).
        let all_sends = mix.all_sends();
        // Block-delay sends read last block's source, held across the block.
        let mut held: HashMap<(String, String), (u32, Span)> = HashMap::new();
        for s in all_sends.iter().filter(|s| s.block_delay) {
            let Some(f) = mix.tap_format(&s.from, &s.tap) else {
                continue;
            };
            let n = f.channels();
            let proc = c.state(format!("hold/{}/{}", s.from, s.to), n, |id| {
                Processor::hold_block(id, n, block)
            });
            let dst = c.b.buffers(n);
            c.b.step(Step::HoldOut { proc, dst });
            held.insert((s.from.clone(), s.to.clone()), (proc, dst));
        }

        let order: Vec<String> = mix
            .signal_order()
            .unwrap_or_default()
            .into_iter()
            .map(str::to_string)
            .collect();
        for id in &order {
            let t = match mix.kind(id) {
                Some(Kind::Strip) => {
                    let Some(s) = mix.strip(id) else { continue };
                    let n = s.format.channels();
                    let input = c.b.buffers(n);
                    // The input sets (B5): A (`patch`) and, if the strip has one,
                    // B (`patch_b`), each read every block into a span of its own
                    // and summed into `input` by a gain node per set (the active
                    // set's at 1, the other's at 0). A switch only moves those
                    // values, so it ramps (a crossfade) and the plan stays. A
                    // set's node changes with its sources, so a repatch of the
                    // set that is heard fades in, of the other one is silent.
                    let mut sets: Vec<(&[Option<Patch>], Span, &str)> =
                        vec![(&s.patch, c.b.buffers(n), "in")];
                    if !s.patch_b.is_empty() {
                        sets.push((&s.patch_b, c.b.buffers(n), "inb"));
                    }
                    // Per set its resolved sources (the signature of its node).
                    let mut set_sources = Vec::with_capacity(sets.len());
                    // Channels read from a signal of the mix (D1): which, and the
                    // highest latency among them (the strip's taps start there).
                    let mut input_latency = 0;
                    // Per channel of every set the latency it arrives with
                    // (`None`: silent) and its buffer.
                    let mut arrives: Vec<(Option<usize>, Span)> = Vec::with_capacity(2 * n);
                    for (patch, span, key) in &sets {
                        let mut resolved = Vec::with_capacity(n);
                        let mut from_signals = Vec::with_capacity(n);
                        for (ch, point) in patch.iter().enumerate() {
                            let at = match point {
                                Some(Patch::Input(p)) => {
                                    Some(((p.input - 1) as u32, (p.channel - 1) as u32))
                                }
                                Some(Patch::Talkback(t)) => mics
                                    .iter()
                                    .find(|m| m.info.id == t.talkback)
                                    .map(|m| (m.input, m.channel)),
                                Some(Patch::Output(o)) => match mix.virtual_source(&o.output) {
                                    Some(OutputSource::Input { input, .. }) => {
                                        Some(((input - 1) as u32, (o.channel - 1) as u32))
                                    }
                                    _ => None,
                                },
                                Some(Patch::Signal(_)) | None => None,
                            };
                            resolved.push(at);
                            // The signal's channel at its tap, compiled before this
                            // strip (signal order).
                            let channel = match point {
                                Some(Patch::Signal(p)) => Some(p.channel),
                                Some(Patch::Output(o)) => Some(o.channel),
                                _ => None,
                            };
                            let signal = point
                                .as_ref()
                                .and_then(|p| mix.patch_signal(p))
                                .zip(channel)
                                .and_then(|((signal, tap), k)| {
                                    let t = taps.get(&signal)?;
                                    let (span, lat) = t.get(&tap);
                                    (k >= 1 && k as u32 <= span.len).then(|| {
                                        (c.single(span, k - 1), lat, (signal, tap, k, t.chain))
                                    })
                                });
                            let from = signal.as_ref().map(|x| x.2.clone());
                            let here = c.single(*span, ch);
                            match (at, signal) {
                                (Some((input_index, channel)), _) => {
                                    arrives.push((Some(0), here));
                                    let dst = c.b.buffer(*span, ch);
                                    c.b.step(Step::Patch {
                                        input: input_index,
                                        channel,
                                        dst,
                                    });
                                }
                                (None, Some((src, lat, _))) => {
                                    arrives.push((Some(lat), here));
                                    input_latency = input_latency.max(lat);
                                    let node = c.node(
                                        format!("strip/{}/{key}/{ch}", s.id),
                                        &from,
                                        vec![1.0],
                                    );
                                    c.b.step(Step::Gain {
                                        node,
                                        src,
                                        dst: here,
                                    });
                                }
                                (None, None) => {
                                    arrives.push((None, here));
                                    c.b.step(Step::Clear { dst: here });
                                }
                            }
                            from_signals.push(from);
                        }
                        set_sources.push((resolved, from_signals));
                    }
                    // Channels that arrive earlier than the latest wait for it, so
                    // the strip's channels stay aligned (an input channel beside
                    // one read after a look-ahead, D1); both sets alike, so a
                    // switch keeps the timing.
                    for (k, (lat, here)) in arrives.iter().enumerate() {
                        let Some(lat) = lat.filter(|&l| l < input_latency) else {
                            continue;
                        };
                        let comp = input_latency - lat;
                        let kind = ProcKind::Delay {
                            time: comp as f64,
                            unit: super::chain::DelayUnit::Samples,
                            frame_rate: None,
                        };
                        let proc = c.processor(
                            format!("strip/{}/align/{k}", s.id),
                            &kind,
                            vec![1.0],
                            1,
                            usize::MAX,
                        );
                        let here = *here;
                        let tmp = c.b.buffers(1);
                        c.b.step(Step::Process {
                            proc,
                            src: here,
                            dst: tmp,
                            key: Span::default(),
                        });
                        let node = c.node(format!("strip/{}/align/{k}", s.id), comp, vec![1.0]);
                        c.b.step(Step::Gain {
                            node,
                            src: tmp,
                            dst: here,
                        });
                    }
                    // The sets into `input`: A by a gain per channel, B added by a
                    // send (skipped on the DSP thread while at 0).
                    let b_on = s.input_set == InputSet::B && sets.len() > 1;
                    let a_gain = if b_on { 0.0 } else { 1.0 };
                    let node = c.node(
                        format!("strip/{}/ab/a", s.id),
                        (format_name(s.format), &set_sources[0]),
                        vec![a_gain; n],
                    );
                    c.b.step(Step::Gain {
                        node,
                        src: sets[0].1,
                        dst: input,
                    });
                    if let Some((_, b, _)) = sets.get(1) {
                        let node = c.node(
                            format!("strip/{}/ab/b", s.id),
                            (format_name(s.format), &set_sources[1]),
                            vec![if b_on { 1.0 } else { 0.0 }],
                        );
                        let identity: Vec<f32> = (0..n * n)
                            .map(|k| if k % (n + 1) == 0 { 1.0 } else { 0.0 })
                            .collect();
                        let coefficients = c.b.coefficients(&identity);
                        c.b.step(Step::Send {
                            node,
                            src: *b,
                            dst: input,
                            coefficients,
                        });
                    }
                    // Per channel: the trim with its member's offset (A13).
                    let values = s
                        .polarity
                        .iter()
                        .enumerate()
                        .map(|(ch, p)| {
                            let trim = Db(s.trim_of(ch)).gain() as f32;
                            if *p {
                                -trim
                            } else {
                                trim
                            }
                        })
                        .collect();
                    let node = c.node(
                        format!("strip/{}/trim", s.id),
                        format_name(s.format),
                        values,
                    );
                    let chain_in = c.b.buffers(n);
                    c.b.step(Step::Gain {
                        node,
                        src: input,
                        dst: chain_in,
                    });
                    let chain_sig = chain_hash(&s.chain);
                    let auto = auto_signals
                        .contains(&s.id)
                        .then(|| (format!("strip/{}/auto", s.id), s.format, chain_sig));
                    let sip_muted = mix.control_room.solo.sip
                        && !soloed_signals.is_empty()
                        && !soloed_signals.contains_key(&s.id)
                        && !s.solo_safe;
                    // The fader, audio-follows-video, then the mute as a gain of
                    // its own: the strip's meter reads before the mute, so a muted
                    // strip still shows its level (A3). Where the chain's fader
                    // node is, or after the chain (C3); per channel with its
                    // member's offset (A13).
                    let fader = (0..n)
                        .map(|ch| {
                            if sip_muted {
                                0.0
                            } else {
                                let f = Db(s.fader_db.0 + s.member(ch).fader_db.0);
                                mix.fader_level(&s.id, f, &vca_effects)
                            }
                        })
                        .collect();
                    let shape = hash((format_name(s.format), chain_sig));
                    let afv = s.afv.is_some_and(|a| a.enabled).then(|| {
                        let g = c.compiler.afv.get(&s.id).copied().unwrap_or(0.0);
                        (format!("strip/{}/afv", s.id), shape, vec![g; n])
                    });
                    let silenced = mix.silenced(&s.id, s.mute, &vca_effects, &grouped);
                    let open = (0..n)
                        .map(|ch| {
                            if silenced || s.member(ch).mute {
                                0.0
                            } else {
                                1.0
                            }
                        })
                        .collect();
                    let stage = FaderStage {
                        auto_after: s.auto_after_fader,
                        fader: (format!("strip/{}/fader", s.id), shape, fader),
                        afv,
                        mute: Some((format!("strip/{}/mute", s.id), shape, open)),
                    };
                    let first_endpoint = c.endpoints.len();
                    let out = c.chain(
                        &s.id,
                        &s.chain,
                        input,
                        chain_in,
                        s.format,
                        true,
                        &taps,
                        auto,
                        Some(&stage),
                    );
                    c.vad_tap(&s.id, out.vad);
                    // Its direct outs and insert sends start at what it reads (D1).
                    for e in &mut c.endpoints[first_endpoint..] {
                        e.latency += input_latency;
                    }
                    let post = out.post.0;
                    // The L/R panner (A5): mono and stereo strips to stereo; a
                    // wider strip's balance as a gain on its left and right
                    // channels. The surround panner acts in the sends (A6).
                    let (pan_values, pan_format) = match s.format {
                        Format::Mono => {
                            let (l, r) = pan_gains(s.pan, laws.pan);
                            (Some(vec![l as f32, r as f32]), Format::Stereo)
                        }
                        Format::Stereo => (
                            Some(
                                stereo_matrix(s.width, s.pan)
                                    .iter()
                                    .map(|v| *v as f32)
                                    .collect(),
                            ),
                            Format::Stereo,
                        ),
                        _ => (None, s.format),
                    };
                    let pan = match pan_values {
                        Some(values) => {
                            let node = c.node(
                                format!("strip/{}/pan", s.id),
                                (format_name(s.format), format_name(pan_format), chain_sig),
                                values,
                            );
                            let pan = c.b.buffers(pan_format.channels());
                            c.b.step(Step::Matrix {
                                node,
                                src: post,
                                dst: pan,
                            });
                            pan
                        }
                        None => {
                            let node = c.node(
                                format!("strip/{}/balance", s.id),
                                (format_name(s.format), chain_sig),
                                super::format::balance_of(s.format, s.pan),
                            );
                            let pan = c.b.buffers(n);
                            c.b.step(Step::Gain {
                                node,
                                src: post,
                                dst: pan,
                            });
                            pan
                        }
                    };
                    // A strip read from signals starts at their latency (D1).
                    let shift = |(s, l): (Span, usize)| (s, l + input_latency);
                    Taps {
                        input,
                        input_latency,
                        chain_in,
                        after: out
                            .after
                            .into_iter()
                            .map(|(i, s, l)| (i, s, l + input_latency))
                            .collect(),
                        pre_eq: shift(out.named[0]),
                        post_eq: shift(out.named[1]),
                        pre_dynamics: shift(out.named[2]),
                        post_dynamics: shift(out.named[3]),
                        pre_fader: shift(out.pre_fader),
                        post: shift(out.post),
                        pan,
                        meter: out.meter,
                        chain: chain_sig,
                    }
                }
                Some(Kind::Bus) => {
                    let Some(bus) = mix.bus(id) else { continue };
                    let n = bus.format.channels();
                    let sum = c.b.buffers(n);
                    c.b.step(Step::Clear { dst: sum });
                    let into: Vec<_> = all_sends.iter().filter(|s| s.to == bus.id).collect();
                    // The bus's own down-mix, if it has one (D2).
                    let into_laws =
                        mix.settings
                            .laws_with(&laws, bus.downmix_set.as_deref(), bus.downmix);
                    let source = |s: &super::model::Send| -> Option<(Span, usize, u64)> {
                        if s.block_delay {
                            return held
                                .get(&(s.from.clone(), s.to.clone()))
                                .map(|(_, span)| (*span, 0, 0));
                        }
                        let t = taps.get(&s.from)?;
                        let (span, lat) = t.get(&s.tap);
                        Some((span, lat, t.chain))
                    };
                    let most = into
                        .iter()
                        .filter(|s| !s.block_delay)
                        .filter_map(|s| source(s).map(|x| x.1))
                        .max()
                        .unwrap_or(0);
                    for send in into {
                        let (Some((mut src, lat, src_chain)), Some(mut from)) =
                            (source(send), mix.tap_format(&send.from, &send.tap))
                        else {
                            continue;
                        };
                        // The send's own panner (B6) reads the source before
                        // the strip's stereo panner (not through a block delay);
                        // so does the strip's surround panner (A6) without one.
                        let pan = mix.send_pan(send).filter(|_| !send.block_delay);
                        if let (Some((_, tap, f, _)), Some(t)) = (&pan, taps.get(&send.from)) {
                            src = t.get(tap).0;
                            from = *f;
                        }
                        let surround = mix.strip_surround(send);
                        let surround_on = surround.is_some();
                        if let (Some((tap, f, _)), Some(t)) = (&surround, taps.get(&send.from)) {
                            src = t.get(tap).0;
                            from = *f;
                        }
                        let comp = if bus.compensate && !send.block_delay {
                            most - lat
                        } else {
                            0
                        };
                        if comp > 0 {
                            let kind = ProcKind::Delay {
                                time: comp as f64,
                                unit: super::chain::DelayUnit::Samples,
                                frame_rate: None,
                            };
                            let fc = from.channels();
                            let proc = c.processor(
                                format!("comp/{}/{}", send.from, send.to),
                                &kind,
                                vec![1.0],
                                fc,
                                usize::MAX,
                            );
                            let dst = c.b.buffers(fc);
                            c.b.step(Step::Process {
                                proc,
                                src,
                                dst,
                                key: Span::default(),
                            });
                            src = dst;
                        }
                        if let Some((p, _, f, bed)) = pan {
                            let m = super::spatial::surround_pan(
                                bed,
                                f.channels(),
                                p.azimuth_deg,
                                p.spread_pct,
                                p.divergence_pct,
                                p.lfe_db,
                                0.0,
                            );
                            // Into the bed; the send maps the bed into 5.1.4 /
                            // 7.1.4 (a send pan has no height: the heights get none).
                            let node = c.node(
                                format!("sendpan/{}/{}", send.from, send.to),
                                (format_name(f), format_name(bed)),
                                m,
                            );
                            let dst = c.b.buffers(bed.channels());
                            c.b.step(Step::Matrix { node, src, dst });
                            src = dst;
                            from = bed;
                        }
                        // The strip's surround panner (A6): a matrix into the bus;
                        // a wide strip's (A8) one column per channel (a node holds
                        // at most MAX_NODE_VALUES), each summed in by the send. The
                        // send skips zero coefficients, so its identity costs one
                        // multiply-add per bus channel per column (7.1.4 into
                        // 7.1.4: 12 × 12 for the columns, 12 × 12 for the sends,
                        // per sample), as much as one 12 × 12 matrix twice.
                        let mut parts = vec![src];
                        if let Some((_, f, m)) = surround {
                            let rows = bus.format.channels();
                            let cols = f.channels();
                            let columns: Vec<Vec<f32>> = if m.len() <= MAX_NODE_VALUES {
                                vec![m]
                            } else {
                                (0..cols)
                                    .map(|k| (0..rows).map(|r| m[r * cols + k]).collect())
                                    .collect()
                            };
                            let whole = columns.len() == 1;
                            parts = columns
                                .into_iter()
                                .enumerate()
                                .map(|(k, values)| {
                                    let (key, part) = if whole {
                                        (format!("surround/{}/{}", send.from, send.to), src)
                                    } else {
                                        (
                                            format!("surround/{}/{}/{k}", send.from, send.to),
                                            c.single(src, k),
                                        )
                                    };
                                    let node = c.node(
                                        key,
                                        (format_name(f), format_name(bus.format)),
                                        values,
                                    );
                                    let dst = c.b.buffers(rows);
                                    c.b.step(Step::Matrix {
                                        node,
                                        src: part,
                                        dst,
                                    });
                                    dst
                                })
                                .collect();
                            from = bus.format;
                        }
                        let w = width_matrix(from, bus.format, &into_laws);
                        let coefficients = c.b.coefficients(&w);
                        let mut gain = if send.mute {
                            0.0
                        } else {
                            send.gain_db.gain() as f32
                        };
                        if send.phase {
                            gain = -gain;
                        }
                        let node = c.node(
                            format!("send/{}/{}", send.from, send.to),
                            (
                                format_name(from),
                                format_name(bus.format),
                                matrix_hash(&w),
                                &send.tap,
                                send.block_delay,
                                comp,
                                src_chain,
                                pan.is_some(),
                                surround_on,
                            ),
                            vec![gain],
                        );
                        for src in parts {
                            c.b.step(Step::Send {
                                node,
                                src,
                                dst: sum,
                                coefficients,
                            });
                        }
                    }
                    let chain_sig = chain_hash(&bus.chain);
                    let auto = auto_signals
                        .contains(&bus.id)
                        .then(|| (format!("bus/{}/auto", bus.id), bus.format, chain_sig));
                    let fader =
                        mix.fader_gain(&bus.id, bus.fader_db, bus.mute, &vca_effects, &grouped);
                    let stage = FaderStage {
                        auto_after: false,
                        fader: (
                            format!("bus/{}/fader", bus.id),
                            hash((format_name(bus.format), chain_sig)),
                            vec![fader; n],
                        ),
                        afv: None,
                        mute: None,
                    };
                    let first_endpoint = c.endpoints.len();
                    let out = c.chain(
                        &bus.id,
                        &bus.chain,
                        sum,
                        sum,
                        bus.format,
                        false,
                        &taps,
                        auto,
                        Some(&stage),
                    );
                    c.vad_tap(&bus.id, out.vad);
                    // An insert's send on the bus carries the compensation of its sends.
                    for e in &mut c.endpoints[first_endpoint..] {
                        e.latency += most;
                    }
                    let shift = |(s, l): (Span, usize)| (s, l + most);
                    let named = out.named;
                    let after = out.after;
                    let pre = shift(out.pre_fader);
                    let post_latency = out.post.1 + most;
                    let mut post = out.post.0;
                    // Talkback into this bus (§10.2): the programme (down while an
                    // interrupt talks), plus every mic at its gain.
                    let dest = mix
                        .control_room
                        .talkback
                        .destinations
                        .iter()
                        .find(|d| d.bus == bus.id);
                    if let Some(d) = dest {
                        let (programme, gains) = destination_gains(d, &mic_infos, &talking);
                        let out = c.b.buffers(n);
                        let node = c.node(
                            format!("talkback/{}/programme", d.id),
                            (format_name(bus.format), chain_sig),
                            vec![programme; n],
                        );
                        c.b.step(Step::Gain {
                            node,
                            src: post,
                            dst: out,
                        });
                        let coefficients =
                            c.b.coefficients(&width_matrix(Format::Mono, bus.format, &laws));
                        for (m, g) in mics.iter().zip(gains) {
                            let node = c.node(
                                format!("talkback/{}/{}", d.id, m.info.id),
                                (
                                    format_name(bus.format),
                                    m.input,
                                    m.channel,
                                    f64::from(laws.pan).to_bits(),
                                ),
                                vec![g],
                            );
                            c.b.step(Step::Send {
                                node,
                                src: mic_bufs[&m.info.id],
                                dst: out,
                                coefficients,
                            });
                        }
                        post = out;
                    }
                    Taps {
                        input: sum,
                        input_latency: 0,
                        chain_in: sum,
                        after: after
                            .into_iter()
                            .map(|(i, s, l)| (i, s, l + most))
                            .collect(),
                        pre_eq: shift(named[0]),
                        post_eq: shift(named[1]),
                        pre_dynamics: shift(named[2]),
                        post_dynamics: shift(named[3]),
                        pre_fader: pre,
                        post: (post, post_latency),
                        pan: post,
                        meter: post,
                        chain: chain_sig,
                    }
                }
                None => continue,
            };
            let (_, format) = mix.signal(id).expect("signal exists");
            let n = format.channels();
            let slot = c.b.meter(n);
            // Its own meter point (C7, 1.7.0), in the signal's width.
            let src = mix.meter_tap(id).map_or(t.meter, |tap| t.get(tap).0);
            (id, "meter", mix.meter_tap(id)).hash(&mut c.structure);
            c.b.step(Step::Meter { src, slot });
            meters.push((id.clone(), slot, n));
            if let Some(&slot) = loudness.get(id) {
                c.b.step(Step::Loudness {
                    src: t.post.0,
                    slot: slot as u32,
                });
            }
            latency.insert(id.clone(), t.post.1);
            taps.insert(id.clone(), t);
        }

        // The control room: the solo bus, then every monitor path.
        let room = &mix.control_room;
        let soloed = c.compiler.solo.clone();
        let solo_bus = build_solo_bus(&mut c, mix, &taps, &soloed, room.solo.pfl_trim_db, "solo");
        if let Some(bus) = solo_bus {
            let slot = c.b.meter(2);
            c.b.step(Step::Meter { src: bus, slot });
            meters.push(("solo".into(), slot, 2));
        }
        // Monitor paths: the control room's, then the personal ones (each with its
        // own solo), each with its stream slot if someone listens.
        let listen_back = c.compiler.listen_back.clone();
        let talk_dim = dims_control_room(&mic_infos, &talking);
        let mut jobs: Vec<(Monitor, Option<Span>, Option<usize>)> = room
            .monitors
            .iter()
            .map(|m| {
                let mut m = m.clone();
                if let (Some(s), true) = (&listen_back, m.follows_solo) {
                    m.source = Some(s.clone());
                }
                let slot = c.compiler.streams.get(&m.id).copied();
                (m, solo_bus, slot)
            })
            .collect();
        let control_room_monitors = jobs.len();
        for w in c.compiler.personal.clone() {
            let bus = build_solo_bus(
                &mut c,
                mix,
                &taps,
                &w.solo,
                room.solo.pfl_trim_db,
                &format!("{}/solo", w.monitor.id),
            );
            // Its own solo wins; without one, the control room's when it follows solo.
            let bus = bus.or(solo_bus.filter(|_| w.monitor.follows_solo));
            let mut m = w.monitor;
            m.follows_solo = bus.is_some();
            let slot = c.compiler.streams.get(&m.id).copied();
            jobs.push((m, bus, slot));
        }
        let mono_sum = Db(f64::from(laws.mono_sum)).gain() as f32;
        for (j, (m, solo_bus, stream)) in jobs.iter().enumerate() {
            let solo_bus = *solo_bus;
            let talk_dimmed = talk_dim && j < control_room_monitors;
            let n = m.format.channels();
            let key = m.key();
            // The monitor's own down-mix, if it has one (D2).
            let laws = mix
                .settings
                .laws_with(&laws, m.downmix_set.as_deref(), m.downmix);
            let mon = c.b.buffers(n);
            c.b.step(Step::Clear { dst: mon });
            let under_solo = solo_bus.is_some() && m.follows_solo;
            let programme = if under_solo {
                room.solo.programme_db.gain() as f32
            } else {
                1.0
            };
            // The look-ahead of the monitored signal, for a published monitor.
            let mut source_latency = 0;
            let source = match &m.source {
                Some(Source::Signal(id)) => {
                    let tap = mix.default_tap(id);
                    match (taps.get(id), mix.tap_format(id, &tap)) {
                        (Some(t), Some(from)) => {
                            let (span, latency) = t.get(&tap);
                            source_latency = latency;
                            Some((span, from, id.clone(), t.chain))
                        }
                        _ => None,
                    }
                }
                Some(Source::Input(i)) => {
                    let pin = c.b.buffers(2);
                    for ch in 0..2 {
                        let dst = c.b.buffer(pin, ch);
                        c.b.step(Step::Patch {
                            input: (*i - 1) as u32,
                            channel: ch as u32,
                            dst,
                        });
                    }
                    Some((pin, Format::Stereo, format!("input {i}"), 0))
                }
                None => None,
            };
            if let Some((src, from, name, chain)) = source {
                let w = width_matrix(from, m.format, &laws);
                let coefficients = c.b.coefficients(&w);
                let node = c.node(
                    format!("{key}/source"),
                    (
                        format_name(from),
                        format_name(m.format),
                        name,
                        matrix_hash(&w),
                        chain,
                        under_solo,
                    ),
                    vec![programme],
                );
                c.b.step(Step::Send {
                    node,
                    src,
                    dst: mon,
                    coefficients,
                });
            }
            if let (Some(bus), true) = (solo_bus, m.follows_solo) {
                let w = width_matrix(Format::Stereo, m.format, &laws);
                let coefficients = c.b.coefficients(&w);
                let node = c.node(
                    format!("{key}/solo"),
                    (format_name(m.format), matrix_hash(&w)),
                    vec![1.0],
                );
                c.b.step(Step::Send {
                    node,
                    src: bus,
                    dst: mon,
                    coefficients,
                });
            }
            let mut cur = mon;
            if n >= 2 {
                let out = c.b.buffers(n);
                let node = c.node(
                    format!("{key}/check"),
                    format_name(m.format),
                    check_matrix(m.check, mono_sum).to_vec(),
                );
                c.b.step(Step::Matrix {
                    node,
                    src: c.b.first(cur, 2),
                    dst: c.b.first(out, 2),
                });
                if n > 2 {
                    let node = c.node(
                        format!("{key}/through"),
                        format_name(m.format),
                        vec![1.0; n - 2],
                    );
                    c.b.step(Step::Gain {
                        node,
                        src: Span {
                            start: cur.start + 2,
                            len: (n - 2) as u32,
                        },
                        dst: Span {
                            start: out.start + 2,
                            len: (n - 2) as u32,
                        },
                    });
                }
                cur = out;
            }
            let level = c.b.buffers(n);
            let node = c.node(
                format!("{key}/level"),
                format_name(m.format),
                channel_gains(m, talk_dimmed),
            );
            c.b.step(Step::Gain {
                node,
                src: cur,
                dst: level,
            });
            let out = c.chain(
                &key, &m.chain, level, level, m.format, false, &taps, None, None,
            );
            cur = out.post.0;
            let monitor_latency = source_latency + out.post.1;
            if let (Some(b), Some(lfe)) = (m.bass_management.filter(|b| b.enabled), m.lfe()) {
                let kind = ProcKind::BassManagement {
                    crossover_hz: b.crossover_hz,
                    lfe_gain_db: b.lfe_gain_db,
                    lfe,
                };
                let mut values = vec![1.0];
                values.extend(kind.values());
                let proc = c.processor(format!("{key}/bass"), &kind, values, n, usize::MAX);
                let dst = c.b.buffers(n);
                c.b.step(Step::Process {
                    proc,
                    src: cur,
                    dst,
                    key: Span::default(),
                });
                cur = dst;
            }
            if m.delay_ms > 0.0 {
                let kind = ProcKind::Delay {
                    time: m.delay_ms,
                    unit: super::chain::DelayUnit::Ms,
                    frame_rate: None,
                };
                let proc = c.processor(format!("{key}/delay"), &kind, vec![1.0], n, usize::MAX);
                let dst = c.b.buffers(n);
                c.b.step(Step::Process {
                    proc,
                    src: cur,
                    dst,
                    key: Span::default(),
                });
                cur = dst;
            }
            let slot = c.b.meter(n);
            c.b.step(Step::Meter { src: cur, slot });
            meters.push((key.clone(), slot, n));
            if let Some(slot) = stream {
                let src = if m.format == Format::Stereo {
                    cur
                } else {
                    let st = c.b.buffers(2);
                    c.b.step(Step::Clear { dst: st });
                    let w = width_matrix(m.format, Format::Stereo, &laws);
                    let coefficients = c.b.coefficients(&w);
                    let node = c.node(
                        format!("{key}/stream"),
                        (format_name(m.format), matrix_hash(&w)),
                        vec![1.0],
                    );
                    c.b.step(Step::Send {
                        node,
                        src: cur,
                        dst: st,
                        coefficients,
                    });
                    st
                };
                c.b.step(Step::Stream {
                    src,
                    slot: *slot as u32,
                });
                (&m.id, *slot).hash(&mut c.structure);
            }
            if let (true, Some(&slot)) = (m.publish, outputs.get(&key)) {
                c.b.step(Step::Output {
                    src: cur,
                    slot: slot as u32,
                });
                c.b.output_latency(slot, monitor_latency);
            }
            if j < control_room_monitors {
                monitor_out.insert(m.id.clone(), (cur, m.format));
            }
        }

        let mut output_latency = HashMap::new();
        // The published outputs: bus outs (and pre-1.6 direct outs at the input
        // or post-pan tap), then the direct outs and insert sends of the chains.
        let mut endpoints = Vec::new();
        for o in &mix.outputs {
            let Some(t) = taps.get(&o.signal) else {
                continue;
            };
            let tap = o.tap();
            let Some(from) = mix.tap_format(&o.signal, &tap) else {
                continue;
            };
            let (src, latency) = t.get(&tap);
            endpoints.push(Endpoint {
                key: o.signal.clone(),
                src,
                latency,
                from,
                to: o.format,
                open: true,
                chain: hash((t.chain, &tap)),
                downmix_set: None,
            });
        }
        endpoints.append(&mut c.endpoints);
        for e in endpoints {
            let Some(&slot) = outputs.get(&e.key) else {
                continue;
            };
            output_latency.insert(e.key.clone(), e.latency);
            let to = e.to.unwrap_or(e.from);
            let out = c.b.buffers(to.channels());
            c.b.step(Step::Clear { dst: out });
            let w = width_matrix(
                e.from,
                to,
                &mix.settings
                    .laws_with(&laws, e.downmix_set.as_deref(), None),
            );
            let coefficients = c.b.coefficients(&w);
            let node = c.node(
                format!("output/{}", e.key),
                (
                    format_name(e.from),
                    format_name(to),
                    slot,
                    matrix_hash(&w),
                    e.chain,
                ),
                vec![if e.open { 1.0 } else { 0.0 }],
            );
            c.b.step(Step::Send {
                node,
                src: e.src,
                dst: out,
                coefficients,
            });
            c.b.step(Step::Output {
                src: out,
                slot: slot as u32,
            });
            c.b.output_latency(slot, e.latency);
        }
        meters.append(&mut c.extra_meters);
        let probes: Vec<(String, usize, u64)> = std::mem::take(&mut c.probes)
            .into_iter()
            .map(|(key, send, ret, sig)| (key, c.b.probe(send, ret), sig))
            .collect();

        // Virtual outputs (C7): their source through the width rules, else silence,
        // so the flow keeps running for its readers.
        for (n, to) in c.compiler.vouts.clone() {
            let Some(&slot) = outputs.get(&vout_key(&n)) else {
                continue;
            };
            let out = c.b.buffers(to.channels());
            c.b.step(Step::Clear { dst: out });
            let mut vout_latency = 0;
            let source: Option<(Span, Format, String, u64)> = match mix.virtual_source(&n) {
                Some(OutputSource::Signal { signal, tap }) => {
                    let tap = tap.clone().unwrap_or(Tap::PostFader);
                    match (taps.get(signal), mix.tap_format(signal, &tap)) {
                        (Some(t), Some(from)) => {
                            let (span, tap_latency) = t.get(&tap);
                            vout_latency = tap_latency;
                            Some((span, from, format!("{signal}/{tap:?}"), t.chain))
                        }
                        _ => None,
                    }
                }
                Some(OutputSource::Monitor {
                    monitor,
                    feed: MonitorFeed::Speaker,
                }) => monitor_out
                    .get(monitor)
                    .map(|(span, f)| (*span, *f, format!("monitor:{monitor}"), 0)),
                // The clean feed: the monitor's own source in its format and
                // down-mix, before everything the control room does to it.
                Some(OutputSource::Monitor {
                    monitor,
                    feed: MonitorFeed::Clean,
                }) => {
                    let m = mix.control_room.monitors.iter().find(|m| &m.id == monitor);
                    let src = m.and_then(|m| {
                        Some((m, room_source(&mut c, mix, &taps, m.source.as_ref()?)?))
                    });
                    src.map(|(m, (span, from, name, chain))| {
                        let laws =
                            mix.settings
                                .laws_with(&laws, m.downmix_set.as_deref(), m.downmix);
                        let w = width_matrix(from, m.format, &laws);
                        let coefficients = c.b.coefficients(&w);
                        let dst = c.b.buffers(m.format.channels());
                        c.b.step(Step::Clear { dst });
                        let node = c.node(
                            format!("vout/{n}/clean"),
                            (
                                &name,
                                format_name(from),
                                format_name(m.format),
                                matrix_hash(&w),
                                chain,
                            ),
                            vec![1.0],
                        );
                        c.b.step(Step::Send {
                            node,
                            src: span,
                            dst,
                            coefficients,
                        });
                        (dst, m.format, format!("clean:{monitor}:{name}"), chain)
                    })
                }
                Some(OutputSource::Input { input, format }) => {
                    let from = format.unwrap_or(to);
                    let pin = c.b.buffers(from.channels());
                    for ch in 0..from.channels() {
                        let dst = c.b.buffer(pin, ch);
                        c.b.step(Step::Patch {
                            input: (*input - 1) as u32,
                            channel: ch as u32,
                            dst,
                        });
                    }
                    Some((pin, from, format!("input:{input}"), 0))
                }
                None => None,
            };
            if let Some((src, from, name, chain)) = source {
                let w = width_matrix(from, to, &laws);
                let coefficients = c.b.coefficients(&w);
                let node = c.node(
                    format!("vout/{n}"),
                    (
                        name,
                        format_name(from),
                        format_name(to),
                        slot,
                        matrix_hash(&w),
                        chain,
                    ),
                    vec![1.0],
                );
                c.b.step(Step::Send {
                    node,
                    src,
                    dst: out,
                    coefficients,
                });
            }
            c.b.step(Step::Output {
                src: out,
                slot: slot as u32,
            });
            c.b.output_latency(slot, vout_latency);
        }

        for s in all_sends.iter().filter(|s| s.block_delay) {
            let (Some((proc, _)), Some(t)) =
                (held.get(&(s.from.clone(), s.to.clone())), taps.get(&s.from))
            else {
                continue;
            };
            let src = t.get(&s.tap).0;
            c.b.step(Step::HoldIn { proc: *proc, src });
        }

        if let Some((signal, tap)) = c.compiler.analysis.clone() {
            if let Some(t) = taps.get(&signal) {
                let span = t.get(&tap).0;
                let src = c.b.first(span, 2);
                c.b.step(Step::Analyse { src });
                (signal, &tap).hash(&mut c.structure);
            }
        }

        let structure = c.structure.finish();
        Compiled {
            plan: c.b.finish(),
            nodes: c.nodes,
            procs: c.procs,
            meters,
            node_meters: c.node_meters,
            latency,
            output_latency,
            structure,
            probes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::plan::{InputSource, OutputSink};
    use crate::mix::model::{Bus, Output, PatchPoint, Send, Strip};

    struct Inputs(Vec<Vec<Vec<f32>>>);
    impl InputSource for Inputs {
        fn channel(&self, input: usize, channel: usize) -> Option<&[f32]> {
            self.0.get(input)?.get(channel).map(|c| c.as_slice())
        }
    }
    #[derive(Default)]
    struct Outputs(HashMap<usize, Vec<Vec<f32>>>);
    impl OutputSink for Outputs {
        fn write(&mut self, slot: usize, channel: usize, channels: usize, samples: &[f32]) {
            let out = self
                .0
                .entry(slot)
                .or_insert_with(|| vec![Vec::new(); channels]);
            out[channel].extend_from_slice(samples);
        }
    }

    fn strip(id: &str, format: Format, input: usize) -> Strip {
        let n = format.channels();
        Strip {
            id: id.into(),
            name: id.into(),
            format,
            patch: (0..n)
                .map(|c| {
                    Some(
                        PatchPoint {
                            input,
                            channel: c + 1,
                        }
                        .into(),
                    )
                })
                .collect(),
            trim_db: 0.0,
            polarity: vec![false; n],
            fader_db: Db(0.0),
            mute: false,
            pan: 0.0,
            width: 1.0,
            chain: Vec::new(),
            loudness: false,
            meter_tap: None,
            colour: None,
            recall_safe: false,
            solo_safe: false,
            mute_safe: false,
            tally_index: None,
            afv: None,
            surround: Vec::new(),
            members: Vec::new(),
            unlinked: false,
            auto_after_fader: false,
            preamp: Default::default(),
            patch_b: Vec::new(),
            input_set: Default::default(),
        }
    }

    fn bus(id: &str, format: Format) -> Bus {
        Bus {
            id: id.into(),
            name: id.into(),
            format,
            fader_db: Db(0.0),
            mute: false,
            chain: Vec::new(),
            loudness: false,
            meter_tap: None,
            compensate: true,
            colour: None,
            recall_safe: false,
            solo_safe: false,
            mute_safe: false,
            minus: None,
            subgroup: false,
            kind: None,
            downmix: None,
            downmix_set: None,
        }
    }

    fn send(from: &str, to: &str, tap: Tap) -> Send {
        Send {
            from: from.into(),
            to: to.into(),
            tap,
            gain_db: Db(0.0),
            mute: false,
            phase: false,
            block_delay: false,
            pan: None,
        }
    }

    fn mix() -> Mix {
        let mut mix = Mix::default();
        mix.strips.push(strip("vox", Format::Mono, 1));
        mix.strips.push(strip("music", Format::Stereo, 2));
        mix.buses.push(Bus {
            name: "Main".into(),
            ..bus("main", Format::Stereo)
        });
        mix.sends.push(send("vox", "main", Tap::PostPan));
        mix.sends.push(send("music", "main", Tap::PostFader));
        mix.outputs.push(Output {
            signal: "main".into(),
            format: None,
            commit_samples: None,
            tap: None,
        });
        mix
    }

    fn run(compiled: &mut Compiled, inputs: &Inputs, blocks: usize) -> Outputs {
        let mut out = Outputs::default();
        for k in 0..blocks {
            compiled
                .plan
                .process((k * compiled.plan.block) as u64, inputs, &mut out);
        }
        out
    }

    fn slots() -> HashMap<String, usize> {
        HashMap::from([("main".to_string(), 3)])
    }

    fn compile(compiler: &mut Compiler, mix: &Mix, block: usize) -> Compiled {
        compiler.compile(mix, block, 0, &slots(), &HashMap::new())
    }

    #[test]
    fn strips_into_a_bus_into_an_output() {
        let mut compiler = Compiler::default();
        let mut c = compile(&mut compiler, &mix(), 48);
        let inputs = Inputs(vec![
            vec![vec![0.5; 48]],
            vec![vec![0.1; 48], vec![0.2; 48]],
        ]);
        let out = run(&mut c, &inputs, 1);
        let main = &out.0[&3];
        // vox centred at −3 dB: 0.5·0.7071; music: L 0.1, R 0.2.
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert!(
            (main[0][0] - (0.5 * h + 0.1)).abs() < 1e-6,
            "{}",
            main[0][0]
        );
        assert!((main[1][0] - (0.5 * h + 0.2)).abs() < 1e-6);
        assert_eq!(c.meters.len(), 3);
        let kinds: Vec<&str> = c.plan.steps.iter().map(|s| s.kind()).collect();
        assert_eq!(kinds.iter().filter(|k| **k == "send").count(), 3);
    }

    /// D1: a strip reads a bus (its bus out) and a strip's direct out in the
    /// same block, and starts at their latency.
    #[test]
    fn a_strip_reads_a_bus_and_a_direct_out() {
        use crate::mix::model::SignalPoint;
        let mut mix = mix();
        mix.buses[0].chain = vec![limiter()];
        let mut back = strip("back", Format::Stereo, 1);
        back.patch = (1..=2)
            .map(|channel| {
                Some(Patch::Signal(SignalPoint {
                    signal: "main".into(),
                    tap: None,
                    channel,
                }))
            })
            .collect();
        mix.strips.push(back);
        let mut dry = strip("dry", Format::Mono, 1);
        dry.patch[0] = Some(Patch::Signal(SignalPoint {
            signal: "music".into(),
            tap: Some(Tap::PreFader),
            channel: 2,
        }));
        mix.strips.push(dry);
        // Input 2's R beside main's L (72 samples of look-ahead): aligned.
        let mut mixed = strip("mixed", Format::Stereo, 2);
        mixed.patch[0] = Some(Patch::Signal(SignalPoint {
            signal: "main".into(),
            tap: None,
            channel: 1,
        }));
        mix.strips.push(mixed);
        for signal in ["back", "dry", "mixed"] {
            mix.outputs.push(Output {
                signal: signal.into(),
                format: None,
                commit_samples: None,
                tap: None,
            });
        }
        assert_eq!(mix.validate(4, 48), Ok(()));
        let order = mix.signal_order().unwrap();
        let at = |id: &str| order.iter().position(|x| *x == id).unwrap();
        assert!(at("main") < at("back") && at("music") < at("dry"));
        let mut compiler = Compiler::default();
        let outputs = HashMap::from([
            ("main".to_string(), 3),
            ("back".to_string(), 4),
            ("dry".to_string(), 5),
            ("mixed".to_string(), 6),
        ]);
        let mut c = compiler.compile(&mix, 48, 0, &outputs, &HashMap::new());
        assert_eq!(c.latency["back"], c.latency["main"], "{:?}", c.latency);
        assert!(c.latency["main"] > 0);
        let inputs = Inputs(vec![
            vec![vec![0.05; 48]],
            vec![vec![0.01; 48], vec![0.02; 48]],
        ]);
        let out = run(&mut c, &inputs, 200);
        let (main, back) = (&out.0[&3], &out.0[&4]);
        let last = 200 * 48 - 1;
        for ch in 0..2 {
            assert!(
                (main[ch][last] - back[ch][last]).abs() < 1e-6,
                "channel {ch}"
            );
            assert!(main[ch][last].abs() > 1e-3);
        }
        assert!(
            (out.0[&5][0][last] - 0.02).abs() < 1e-6,
            "music R, pre-fader"
        );
        // The input channel waits for the look-ahead: it starts 72 samples late.
        assert_eq!(c.latency["mixed"], 72);
        let first = out.0[&6][1].iter().position(|v| v.abs() > 1e-6).unwrap();
        assert_eq!(first, 72, "input channel delayed by the look-ahead");
    }

    #[test]
    fn virtual_outputs_take_their_source_or_stay_silent() {
        let mut compiler = Compiler {
            vouts: [
                Format::Surround51,
                Format::Stereo,
                Format::Stereo,
                Format::Mono,
                Format::Stereo,
                Format::Stereo,
            ]
            .into_iter()
            .enumerate()
            .map(|(i, f)| ((i + 1).to_string(), f))
            .collect(),
            ..Default::default()
        };
        let mut m = mix();
        // 1: the main bus (stereo) up-mixed into 5.1; 2: nothing; 3: input 2
        // straight through; 4: the vox strip's direct out.
        m.set_virtual_source(
            "1",
            Some(OutputSource::Signal {
                signal: "main".into(),
                tap: None,
            }),
        );
        m.set_virtual_source(
            "3",
            Some(OutputSource::Input {
                input: 2,
                format: None,
            }),
        );
        m.set_virtual_source(
            "4",
            Some(OutputSource::Signal {
                signal: "vox".into(),
                tap: Some(Tap::PreFader),
            }),
        );
        // 5: a control-room monitor listening to the music strip.
        let mut monitor: Monitor = serde_json::from_value(serde_json::json!({
            "id": "cr", "name": "CR", "kind": "speakers", "format": "stereo"
        }))
        .unwrap();
        monitor.source = Some(Source::Signal("music".into()));
        m.control_room.monitors.push(monitor);
        m.set_virtual_source(
            "5",
            Some(OutputSource::Monitor {
                monitor: "cr".into(),
                feed: MonitorFeed::Speaker,
            }),
        );
        // 6: input 1 said to carry mono, into stereo: −3 dB on both sides.
        m.set_virtual_source(
            "6",
            Some(OutputSource::Input {
                input: 1,
                format: Some(Format::Mono),
            }),
        );
        m.validate(2, 48).unwrap();
        let slots = HashMap::from([
            (vout_key("6"), 6),
            (vout_key("5"), 5),
            ("main".to_string(), 0),
            (vout_key("1"), 1),
            (vout_key("2"), 2),
            (vout_key("3"), 3),
            (vout_key("4"), 4),
        ]);
        let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        let inputs = Inputs(vec![
            vec![vec![0.5; 48]],
            vec![vec![0.1; 48], vec![0.2; 48]],
        ]);
        let out = run(&mut c, &inputs, 1);
        let main = &out.0[&0];
        let surround = &out.0[&1];
        assert_eq!(surround.len(), 6);
        assert_eq!(surround[0][0], main[0][0], "L to L");
        assert_eq!(surround[1][0], main[1][0], "R to R");
        assert_eq!(surround[2][0], 0.0, "no centre from stereo");
        // A slot without a source is written, silent.
        assert_eq!(out.0[&2].len(), 2);
        assert!(out.0[&2].iter().all(|ch| ch.iter().all(|v| *v == 0.0)));
        assert_eq!(out.0[&3][0][0], 0.1);
        assert_eq!(out.0[&3][1][0], 0.2);
        assert_eq!(out.0[&4][0][0], 0.5, "pre-fader direct out");
        assert!(out.0[&5][1][0] > 0.0, "the monitor's output");
        let h = 0.5 * std::f32::consts::FRAC_1_SQRT_2;
        assert!((out.0[&6][0][0] - h).abs() < 1e-6 && (out.0[&6][1][0] - h).abs() < 1e-6);
        // 1.5.1: each slot takes the time of the inputs that reach it (engine
        // inputs from 0): main has both, input 2 straight through only input 2,
        // the silent slot none.
        let sources = &c.plan.output_sources;
        assert_eq!(sources[0], vec![0, 1], "main");
        assert_eq!(sources[1], vec![0, 1], "main up-mixed");
        assert!(sources[2].is_empty(), "no source");
        assert_eq!(sources[3], vec![1], "input 2 straight through");
        assert_eq!(sources[4], vec![0], "vox direct out");
        assert_eq!(sources[5], vec![1], "monitor on music");
        assert_eq!(sources[6], vec![0], "input 1 straight through");
        assert!(
            c.plan.output_latency.iter().all(|l| *l == 0),
            "no look-ahead"
        );
        // A source that is gone leaves the slot silent, never an error.
        m.remove_signal("main");
        assert!(m.virtual_source("1").is_none());
        // Bad sources are refused.
        let mut bad = mix();
        bad.set_virtual_source(
            "1",
            Some(OutputSource::Monitor {
                monitor: "x".into(),
                feed: MonitorFeed::Clean,
            }),
        );
        assert!(bad.validate(2, 48).is_err());
        let mut bad = mix();
        bad.set_virtual_source(
            "1",
            Some(OutputSource::Input {
                input: 3,
                format: None,
            }),
        );
        assert!(bad.validate(2, 48).is_err());
    }

    #[test]
    fn a_muted_strips_direct_out_is_silent_in_a_virtual_output() {
        let mut compiler = Compiler {
            vouts: vec![("1".into(), Format::Mono), ("2".into(), Format::Mono)],
            ..Default::default()
        };
        let mut m = mix();
        m.strips[0].mute = true;
        m.set_virtual_source(
            "1",
            Some(OutputSource::Signal {
                signal: "vox".into(),
                tap: None,
            }),
        );
        m.set_virtual_source(
            "2",
            Some(OutputSource::Signal {
                signal: "vox".into(),
                tap: Some(Tap::PreFader),
            }),
        );
        m.validate(2, 48).unwrap();
        let slots = HashMap::from([(vout_key("1"), 1), (vout_key("2"), 2)]);
        let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        let inputs = Inputs(vec![
            vec![vec![0.5; 48]],
            vec![vec![0.1; 48], vec![0.2; 48]],
        ]);
        let out = run(&mut c, &inputs, 2);
        assert!(
            out.0[&1][0].iter().all(|v| *v == 0.0),
            "post-fader of a muted strip"
        );
        assert_eq!(out.0[&2][0][60], 0.5, "pre-fader still plays");
    }

    #[test]
    fn a_monitors_clean_feed_ignores_solo_its_speaker_feed_follows() {
        let mut compiler = Compiler {
            vouts: vec![
                ("clean".into(), Format::Stereo),
                ("speaker".into(), Format::Stereo),
            ],
            ..Default::default()
        };
        let mut m = mix();
        let mut monitor: Monitor = serde_json::from_value(serde_json::json!({
            "id": "cr", "name": "CR", "kind": "speakers", "format": "stereo",
            "follows_solo": true, "level_db": -10
        }))
        .unwrap();
        monitor.source = Some(Source::Signal("music".into()));
        m.control_room.monitors.push(monitor);
        for (id, feed) in [
            ("clean", MonitorFeed::Clean),
            ("speaker", MonitorFeed::Speaker),
        ] {
            m.set_virtual_source(
                id,
                Some(OutputSource::Monitor {
                    monitor: "cr".into(),
                    feed,
                }),
            );
        }
        m.validate(2, 48).unwrap();
        let slots = HashMap::from([(vout_key("clean"), 1), (vout_key("speaker"), 2)]);
        let inputs = Inputs(vec![
            vec![vec![0.5; 48]],
            vec![vec![0.1; 48], vec![0.2; 48]],
        ]);
        let heard = |compiler: &mut Compiler| {
            let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
            let out = run(&mut c, &inputs, 1);
            (out.0[&1][0][0], out.0[&1][1][0], out.0[&2][0][0])
        };
        let (l, r, speaker) = heard(&mut compiler);
        // Clean: the music strip as it is, without the monitor's −10 dB level.
        assert!((l - 0.1).abs() < 1e-6 && (r - 0.2).abs() < 1e-6, "{l} {r}");
        assert!(speaker < l, "the speaker feed has the level: {speaker}");
        // A PFL of vox: the speaker feed plays it, the clean feed does not change.
        compiler.solo.insert("vox".into(), SoloKind::Pfl);
        let (l2, r2, speaker2) = heard(&mut compiler);
        assert_eq!((l2, r2), (l, r));
        assert_ne!(speaker2, speaker);
    }

    #[test]
    fn strips_inherit_their_inputs_alias() {
        let mut m = mix();
        m.strips[0].name = "Input 1".into();
        m.strips[1].name = "Input 1".into(); // reads input 2: stays
        m.inherit_input_label(1, "Input 1", "Host");
        assert_eq!(m.strips[0].name, "Host");
        assert_eq!(m.strips[1].name, "Input 1");
        // A strip renamed by hand keeps its name.
        m.strips[0].name = "Anchor".into();
        m.inherit_input_label(1, "Host", "Guest");
        assert_eq!(m.strips[0].name, "Anchor");
    }

    #[test]
    fn virtual_output_sources_round_trip_in_json() {
        for text in [
            r#"{"output":"1","source":{"signal":"main"}}"#,
            r#"{"output":"pgm","source":{"signal":"vox","tap":"pre-fader"}}"#,
            r#"{"output":"3","source":{"monitor":"cr"}}"#,
            r#"{"output":"5","source":{"monitor":"cr","feed":"speaker"}}"#,
            r#"{"output":"4","source":{"input":2,"format":"mono"}}"#,
        ] {
            let r: crate::mix::model::VirtualRoute = serde_json::from_str(text).unwrap();
            assert_eq!(serde_json::to_string(&r).unwrap(), text);
        }
        // Mixed or unknown fields are refused.
        for bad in [
            r#"{"signal":"main","monitor":"cr"}"#,
            r#"{"monitor":"cr","tap":"pre-fader"}"#,
            r#"{"signal":"main","format":"mono"}"#,
            r#"{"signal":"main","gain":1}"#,
            r#"{"input":1,"feed":"clean"}"#,
            r#"{"monitor":"cr","feed":"loud"}"#,
            r#"{}"#,
        ] {
            assert!(serde_json::from_str::<OutputSource>(bad).is_err(), "{bad}");
        }
        // An old mix has none, and an empty list is left out (rollback to 1.4).
        let m: Mix = serde_json::from_str("{}").unwrap();
        assert!(m.virtual_outputs.is_empty());
        assert!(!serde_json::to_string(&m)
            .unwrap()
            .contains("virtual_outputs"));
    }

    #[test]
    fn a_direct_out_is_taken_at_its_tap() {
        let mut m = mix();
        m.strips[0].fader_db = Db(-20.0);
        m.outputs.push(Output {
            signal: "vox".into(),
            format: None,
            commit_samples: None,
            tap: Some(Tap::PreFader),
        });
        assert_eq!(m.validate(2, 48), Ok(()));
        let mut compiler = Compiler::default();
        let slots = HashMap::from([("main".to_string(), 3), ("vox".to_string(), 4)]);
        let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        let inputs = Inputs(vec![
            vec![vec![0.5; 48]],
            vec![vec![0.1; 48], vec![0.2; 48]],
        ]);
        let out = run(&mut c, &inputs, 1);
        // Pre-fader: the fader's −20 dB is not in it.
        assert!((out.0[&4][0][0] - 0.5).abs() < 1e-6, "{}", out.0[&4][0][0]);
        // A tap the signal does not have is refused.
        m.outputs[1].tap = Some(Tap::After("nope".into()));
        assert!(m.validate(2, 48).unwrap_err().contains("nope"));
    }

    #[test]
    fn a_personal_monitor_follows_the_control_room_solo_when_asked() {
        // Streams of the personal monitors, by slot.
        #[derive(Default)]
        struct Streams(HashMap<usize, Vec<Vec<f32>>>);
        impl OutputSink for Streams {
            fn write(&mut self, _: usize, _: usize, _: usize, _: &[f32]) {}
            fn stream(&mut self, slot: usize, channel: usize, samples: &[f32]) {
                let s = self.0.entry(slot).or_insert_with(|| vec![Vec::new(); 2]);
                s[channel].extend_from_slice(samples);
            }
        }
        let personal = |id: &str, follows_solo: bool| {
            let mut monitor: Monitor = serde_json::from_value(serde_json::json!({
                "id": id, "name": id, "kind": "headphones", "format": "stereo"
            }))
            .unwrap();
            // Its source: the music strip, which plays nothing here.
            monitor.source = Some(Source::Signal("music".into()));
            monitor.follows_solo = follows_solo;
            Personal {
                monitor,
                solo: Default::default(),
                created: std::time::Instant::now(),
            }
        };
        let mut compiler = Compiler {
            personal: vec![personal("personal-1", true), personal("personal-2", false)],
            streams: HashMap::from([("personal-1".to_string(), 0), ("personal-2".to_string(), 1)]),
            ..Default::default()
        };
        compiler.solo.insert("vox".into(), SoloKind::Pfl);
        let inputs = Inputs(vec![
            vec![vec![0.5; 48]],
            vec![vec![0.0; 48], vec![0.0; 48]],
        ]);
        let heard = |compiler: &mut Compiler| {
            let mut c = compile(compiler, &mix(), 48);
            let mut out = Streams::default();
            c.plan.process(0, &inputs, &mut out);
            (out.0[&0][0][0], out.0[&1][0][0])
        };
        // PFL of vox centred (−3 dB): the follower hears it, the other does not.
        let h = 0.5 * std::f32::consts::FRAC_1_SQRT_2;
        let (follows, own) = heard(&mut compiler);
        assert!((follows - h).abs() < 1e-6, "{follows}");
        assert_eq!(own, 0.0);
        // Its own solo wins: music (silent) instead of the control room's vox.
        compiler.personal[0]
            .solo
            .insert("music".into(), SoloKind::Pfl);
        let (follows, _) = heard(&mut compiler);
        assert_eq!(follows, 0.0);
    }

    #[test]
    fn a_strip_published_as_its_direct_out() {
        // vox (mono) at −6 dB and panned hard left: its own flow is post-fader, before the pan.
        let mut m = mix();
        m.strips[0].fader_db = Db(-6.0);
        m.strips[0].pan = -1.0;
        m.outputs.push(Output {
            signal: "vox".into(),
            format: None,
            commit_samples: None,
            tap: None,
        });
        assert_eq!(m.validate(2, 48), Ok(()));
        let slots = HashMap::from([("main".to_string(), 3), ("vox".to_string(), 4)]);
        let mut compiler = Compiler::default();
        let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        let inputs = Inputs(vec![
            vec![vec![0.5; 48]],
            vec![vec![0.0; 48], vec![0.0; 48]],
        ]);
        let out = run(&mut c, &inputs, 1);
        let direct = &out.0[&4];
        assert_eq!(direct.len(), 1, "mono, the strip's format");
        let want = 0.5 * Db(-6.0).gain() as f32;
        assert!((direct[0][0] - want).abs() < 1e-6, "{}", direct[0][0]);
    }

    #[test]
    fn talkback_into_a_bus_with_interrupt_and_priority() {
        use crate::mix::model::{Patch, TalkbackPoint};
        use crate::mix::talkback::{Destination, Mic, Mode};
        let mut m = Mix::default();
        m.strips.push(strip("vox", Format::Mono, 1));
        m.buses.push(bus("ifb", Format::Mono));
        m.sends.push(send("vox", "ifb", Tap::PostFader));
        m.outputs.push(Output {
            signal: "ifb".into(),
            format: None,
            commit_samples: None,
            tap: None,
        });
        // A strip on the browser microphone, into its own bus.
        let mut remote = strip("remote", Format::Mono, 1);
        remote.patch[0] = Some(Patch::Talkback(TalkbackPoint {
            talkback: "browser-1".into(),
        }));
        m.strips.push(remote);
        m.buses.push(bus("rec", Format::Mono));
        m.sends.push(send("remote", "rec", Tap::PostFader));
        m.outputs.push(Output {
            signal: "rec".into(),
            format: None,
            commit_samples: None,
            tap: None,
        });
        let mic = |id: &str, channel, priority| Mic {
            id: id.into(),
            name: id.into(),
            input: 2,
            channel,
            level_db: 0.0,
            priority,
            dims_control_room: true,
        };
        let t = &mut m.control_room.talkback;
        t.mics.push(mic("dir", 1, 5));
        t.mics.push(mic("prod", 2, 1));
        t.destinations.push(Destination {
            id: "ifb".into(),
            name: "IFB".into(),
            bus: "ifb".into(),
            mode: Mode::Interrupt,
            interrupt_db: Db::MINUS_INF,
            level_db: 0.0,
            return_feed: None,
        });
        assert_eq!(m.validate(2, 48), Ok(()));
        let slots = HashMap::from([("ifb".to_string(), 3), ("rec".to_string(), 4)]);
        let mut compiler = Compiler::with_talk_base(2);
        compiler.browser_mics.insert("browser-1".into(), 0);
        // vox 0.5, dir 0.3, prod 0.2, the browser 0.05 (talkback slot 0).
        let inputs = Inputs(vec![
            vec![vec![0.5; 48]],
            vec![vec![0.3; 48], vec![0.2; 48]],
            vec![vec![0.05; 48]],
        ]);
        let level = |compiler: &mut Compiler, talking: &[(&str, &str)], mix: &Mix| {
            compiler.talking.clear();
            for (mic, dest) in talking {
                compiler
                    .talking
                    .entry(mic.to_string())
                    .or_default()
                    .insert(dest.to_string());
            }
            let mut c = compiler.compile(mix, 48, 0, &slots, &HashMap::new());
            let out = run(&mut c, &inputs, 1);
            (out.0[&3][0][0], out.0[&4][0][0], c.structure)
        };
        let (idle, rec, structure) = level(&mut compiler, &[], &m);
        assert_eq!((idle, rec), (0.5, 0.05));
        let (dir, _, s) = level(&mut compiler, &[("dir", "ifb")], &m);
        assert_eq!(dir, 0.3, "interrupt: the programme cut");
        assert_eq!(s, structure, "talk is a value change, not a new plan");
        let (both, _, _) = level(&mut compiler, &[("dir", "ifb"), ("prod", "ifb")], &m);
        assert_eq!(both, 0.3, "the director outranks the producer");
        let (prod, _, _) = level(&mut compiler, &[("prod", "ifb")], &m);
        assert_eq!(prod, 0.2);
        let mut mixed = m.clone();
        mixed.control_room.talkback.destinations[0].mode = Mode::Mix;
        let (sum, _, _) = level(&mut compiler, &[("dir", "ifb"), ("prod", "ifb")], &mixed);
        assert!(
            (sum - 1.0).abs() < 1e-6,
            "mix: programme and both mics: {sum}"
        );
    }

    #[test]
    fn vcas_and_mute_groups_change_values_not_the_plan() {
        let mut compiler = Compiler::default();
        let base = mix();
        let inputs = Inputs(vec![
            vec![vec![0.5; 48]],
            vec![vec![0.1; 48], vec![0.2; 48]],
        ]);
        let mut level = |m: &Mix| {
            let mut c = compile(&mut compiler, m, 48);
            let out = run(&mut c, &inputs, 1);
            (out.0[&3][0][0], c.structure)
        };
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let (plain, structure) = level(&base);
        assert!((plain - (0.5 * h + 0.1)).abs() < 1e-6);
        let mut with = base.clone();
        with.vcas.push(crate::mix::vca::Vca {
            id: "talent".into(),
            name: "Talent".into(),
            fader_db: Db(-6.0),
            mute: false,
            members: vec!["vox".into()],
            colour: None,
            recall_safe: false,
        });
        let (vca, s) = level(&with);
        assert!((vca - (0.5 * h * 0.501_187_2 + 0.1)).abs() < 1e-6, "{vca}");
        assert_eq!(s, structure, "a VCA is a value change");
        with.vcas[0].mute = true;
        let (muted, _) = level(&with);
        assert!((muted - 0.1).abs() < 1e-6);
        with.vcas[0].mute = false;
        with.mute_groups.push(crate::mix::vca::MuteGroup {
            id: "playout".into(),
            name: "Playout".into(),
            active: true,
            members: vec!["music".into()],
        });
        let (grouped, s) = level(&with);
        assert!((grouped - 0.5 * h * 0.501_187_2).abs() < 1e-6);
        assert_eq!(s, structure);
        with.strips[1].mute_safe = true;
        let (safe, _) = level(&with);
        assert!((safe - vca).abs() < 1e-6, "mute-safe");
    }

    /// The plan's cost per 96-sample block: 32 mono and 8 stereo strips into
    /// a stereo main and 4 aux buses (`cargo test --release plan_cost --
    /// --ignored --nocapture`).
    #[test]
    #[ignore]
    fn plan_cost() {
        let mut m = Mix::default();
        for i in 0..40 {
            let f = if i < 32 { Format::Mono } else { Format::Stereo };
            m.strips.push(strip(&format!("s{i}"), f, 1 + i % 2));
        }
        m.buses.push(bus("main", Format::Stereo));
        for a in 0..4 {
            m.buses.push(bus(&format!("aux{a}"), Format::Mono));
        }
        for i in 0..40 {
            m.sends.push(send(&format!("s{i}"), "main", Tap::PostPan));
            for a in 0..4 {
                m.sends
                    .push(send(&format!("s{i}"), &format!("aux{a}"), Tap::PreFader));
            }
        }
        m.outputs.push(Output {
            signal: "main".into(),
            format: None,
            commit_samples: None,
            tap: None,
        });
        let mut compiler = Compiler::default();
        let mut c = compile(&mut compiler, &m, 96);
        let inputs = Inputs(vec![
            vec![vec![0.1; 96]],
            vec![vec![0.1; 96], vec![0.2; 96]],
        ]);
        let mut out = Outputs::default();
        let blocks = 20_000;
        for k in 0..1000 {
            c.plan.process((k * 96) as u64, &inputs, &mut out);
            out.0.clear();
        }
        let start = std::time::Instant::now();
        for k in 0..blocks {
            c.plan.process((k * 96) as u64, &inputs, &mut out);
            out.0.clear();
        }
        let us = start.elapsed().as_secs_f64() * 1e6 / blocks as f64;
        println!("plan: {us:.1} µs per 96-sample block");
    }

    #[test]
    fn a_muted_strip_meters_its_level_and_is_silent() {
        #[derive(Default)]
        struct Seen(Outputs, HashMap<usize, f32>);
        impl OutputSink for Seen {
            fn write(&mut self, slot: usize, channel: usize, channels: usize, samples: &[f32]) {
                self.0.write(slot, channel, channels, samples);
            }
            fn meter(&mut self, _: u32, slot: usize, chans: &[&[f32]]) {
                self.1.insert(slot, chans[0][0]);
            }
        }
        let mut compiler = Compiler::default();
        let mut m = mix();
        m.strips[0].fader_db = Db(-6.0206);
        let inputs = Inputs(vec![
            vec![vec![0.5; 48]],
            vec![vec![0.1; 48], vec![0.2; 48]],
        ]);
        let mut play = |m: &Mix| {
            let mut c = compile(&mut compiler, m, 48);
            let mut seen = Seen::default();
            c.plan.process(0, &inputs, &mut seen);
            let slot = c.meters.iter().find(|(id, ..)| id == "vox").unwrap().1 as usize;
            (seen.1[&slot], seen.0 .0[&3][0][0], c.structure)
        };
        let (metered, open, structure) = play(&m);
        assert!((metered - 0.25).abs() < 1e-4, "{metered}");
        m.strips[0].mute = true;
        let (muted_meter, muted, s) = play(&m);
        // The meter still reads the fader's level; the mix has the strip no more.
        assert!((muted_meter - 0.25).abs() < 1e-4, "{muted_meter}");
        assert!((open - muted - 0.25 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4);
        assert_eq!(s, structure, "a mute is a value change");
    }

    /// The mute node (A3): a pre-fader send and the meter keep the strip, its
    /// direct out and the mix lose it, for its own mute, a muted VCA and a mute
    /// group alike; muting ramps without a step.
    #[test]
    fn the_mute_node_silences_after_the_fader_only() {
        #[derive(Default)]
        struct Seen(Outputs, HashMap<usize, f32>);
        impl OutputSink for Seen {
            fn write(&mut self, slot: usize, channel: usize, channels: usize, samples: &[f32]) {
                self.0.write(slot, channel, channels, samples);
            }
            fn meter(&mut self, _: u32, slot: usize, chans: &[&[f32]]) {
                self.1.insert(slot, chans[0][0]);
            }
        }
        let mut base = mix();
        base.buses.push(bus("aux", Format::Mono));
        base.sends.push(send("vox", "aux", Tap::PreFader));
        for signal in ["aux", "vox"] {
            base.outputs.push(Output {
                signal: signal.into(),
                format: None,
                commit_samples: None,
                tap: None,
            });
        }
        let slots = HashMap::from([
            ("main".to_string(), 3),
            ("aux".to_string(), 4),
            ("vox".to_string(), 5),
        ]);
        let inputs = Inputs(vec![
            vec![vec![0.5; 96]],
            vec![vec![0.1; 96], vec![0.2; 96]],
        ]);
        let mut compiler = Compiler::default();
        let mut play = |m: &Mix| {
            assert_eq!(m.validate(2, 96), Ok(()));
            let mut c = compiler.compile(m, 96, 0, &slots, &HashMap::new());
            let mut seen = Seen::default();
            c.plan.process(0, &inputs, &mut seen);
            let slot = c.meters.iter().find(|(id, ..)| id == "vox").unwrap().1 as usize;
            let o = &seen.0 .0;
            (seen.1[&slot], o[&3][0][0], o[&4][0][0], o[&5][0][0])
        };
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
        let (meter, main, aux, direct) = play(&base);
        assert!(
            close(meter, 0.5)
                && close(main, 0.5 * h + 0.1)
                && close(aux, 0.5)
                && close(direct, 0.5)
        );
        let mut own = base.clone();
        own.strips[0].mute = true;
        let mut vca = base.clone();
        vca.vcas.push(crate::mix::vca::Vca {
            id: "talent".into(),
            name: "Talent".into(),
            fader_db: Db(0.0),
            mute: true,
            members: vec!["vox".into()],
            colour: None,
            recall_safe: false,
        });
        let mut group = base.clone();
        group.mute_groups.push(crate::mix::vca::MuteGroup {
            id: "g".into(),
            name: "G".into(),
            active: true,
            members: vec!["vox".into()],
        });
        for (what, m) in [("mute", own), ("VCA", vca), ("group", group)] {
            let (meter, main, aux, direct) = play(&m);
            assert!(close(meter, 0.5), "{what}: meter {meter}");
            assert!(close(main, 0.1), "{what}: main {main}");
            assert!(close(aux, 0.5), "{what}: pre-fader send {aux}");
            assert!(close(direct, 0.0), "{what}: direct out {direct}");
        }
        // Muting ramps: over 48 samples from the level to nothing, no step.
        let mut c = compiler.compile(&base, 96, 0, &slots, &HashMap::new());
        let id = compiler.node_id("strip/vox/mute").expect("mute node");
        assert!(c.plan.set_param(id, &[0.0], 48));
        let mut out = Outputs::default();
        c.plan.process(0, &inputs, &mut out);
        let l = &out.0[&3][0];
        let most = l
            .windows(2)
            .map(|w| (w[0] - w[1]).abs())
            .fold(0.0f32, f32::max);
        assert!(most <= 0.5 * h / 48.0 * 1.01, "a step of {most}");
        assert!(close(l[47], 0.1) && close(l[95], 0.1) && l[0] > 0.1 + 0.4 * h);
    }

    #[test]
    fn afv_adds_a_gain_after_the_fader() {
        let mut compiler = Compiler::default();
        let base = mix();
        let a = compile(&mut compiler, &base, 48);
        assert!(compiler.node_id("strip/vox/afv").is_none());
        let mut with = base.clone();
        with.strips[0].afv = Some(crate::mix::model::Afv {
            enabled: true,
            depth_db: Db(-20.0),
            fade_in_ms: 100.0,
            fade_out_ms: 500.0,
        });
        compiler.afv.insert("vox".into(), 0.1);
        let b = compile(&mut compiler, &with, 48);
        assert_ne!(a.structure, b.structure);
        let id = compiler.node_id("strip/vox/afv").expect("afv node");
        assert_eq!(b.nodes[&id].values, vec![0.1]);
        let gains = |c: &Compiled| c.plan.steps.iter().filter(|s| s.kind() == "gain").count();
        assert_eq!(gains(&b), gains(&a) + 1);
        // Off again: the node goes.
        with.strips[0].afv.as_mut().unwrap().enabled = false;
        let c = compile(&mut compiler, &with, 48);
        assert_eq!(gains(&c), gains(&a));
    }

    #[derive(Default)]
    struct Taps(HashMap<usize, Vec<Vec<f32>>>);
    impl OutputSink for Taps {
        fn write(&mut self, _: usize, _: usize, _: usize, _: &[f32]) {}
        fn vad(&mut self, _: u32, slot: usize, chans: &[&[f32]]) {
            let t = self.0.entry(slot).or_default();
            t.resize(chans.len(), Vec::new());
            for (t, c) in t.iter_mut().zip(chans) {
                t.extend_from_slice(c);
            }
        }
    }

    #[test]
    fn auto_node_before_the_fader_or_where_the_chain_has_it() {
        let mut compiler = Compiler::default();
        let mut m = mix();
        m.strips[0].fader_db = Db(-6.0);
        m.automixes.push(crate::mix::auto::Automix {
            id: "am".into(),
            name: "am".into(),
            enabled: true,
            last_mic_hold: true,
            vad_weighting: false,
            members: vec![crate::mix::auto::AutomixMember::new("vox")],
            recall_safe: false,
        });
        let mut d = crate::mix::auto::Duck::new("bed");
        d.keys = vec!["vox".into()];
        d.targets = vec!["main".into()];
        m.ducks.push(d);
        assert_eq!(m.validate(2, 48), Ok(()));
        compiler.vad_slots = HashMap::from([("vox".to_string(), 5)]);
        compiler.auto = HashMap::from([
            ("vox".to_string(), vec![0.5]),
            ("main".to_string(), vec![0.25, 0.25]),
        ]);
        let mut c = compile(&mut compiler, &m, 48);
        let inputs = Inputs(vec![
            vec![vec![0.5; 48]],
            vec![vec![0.1; 48], vec![0.2; 48]],
        ]);
        let out = run(&mut c, &inputs, 1);
        let h = std::f32::consts::FRAC_1_SQRT_2;
        // vox: fader −6 dB × auto 0.5, panned; the bus × 0.25.
        let want = (0.5 * 0.501_187_2 * 0.5 * h + 0.1) * 0.25;
        assert!((out.0[&3][0][0] - want).abs() < 1e-6, "{}", out.0[&3][0][0]);
        let mut taps = Taps::default();
        c.plan.process(0, &inputs, &mut taps);
        assert_eq!(
            taps.0[&5],
            vec![vec![0.5; 48]],
            "the VAD reads before the fader"
        );
        // The stereo music strip's tap carries both channels.
        compiler.vad_slots.insert("music".into(), 6);
        let structure = c.structure;
        let mut c = compile(&mut compiler, &m, 48);
        assert_ne!(c.structure, structure, "a new tap is a new plan");
        let mut taps = Taps::default();
        c.plan.process(0, &inputs, &mut taps);
        assert_eq!(taps.0[&6], vec![vec![0.1; 48], vec![0.2; 48]]);
        // Another gain is a value change.
        compiler.auto.insert("vox".into(), vec![1.0]);
        let d = compile(&mut compiler, &m, 48);
        assert_eq!(d.structure, c.structure);
        let id = compiler.node_id("strip/vox/auto").unwrap();
        assert_eq!(d.nodes[&id].values, vec![1.0]);
        assert!(compiler.node_id("bus/main/auto").is_some());

        // Before the fader: a pre-fader send carries the auto gain.
        compiler.auto.insert("vox".into(), vec![0.5]);
        let mut pre = m.clone();
        pre.buses.push(bus("aux", Format::Mono));
        pre.sends.push(send("vox", "aux", Tap::PreFader));
        pre.outputs.push(Output {
            signal: "aux".into(),
            format: None,
            commit_samples: None,
            tap: None,
        });
        let aux_slots = HashMap::from([("aux".to_string(), 4)]);
        let mut c = compiler.compile(&pre, 48, 0, &aux_slots, &HashMap::new());
        let out = run(&mut c, &inputs, 1);
        assert!((out.0[&4][0][0] - 0.25).abs() < 1e-6, "{}", out.0[&4][0][0]);
        // A strip made since 1.7.0: the default auto gain comes after the
        // fader, so the pre-fader send does not carry it.
        let mut after = pre.clone();
        after.strips[0].auto_after_fader = true;
        let mut c = compiler.compile(&after, 48, 0, &aux_slots, &HashMap::new());
        let out = run(&mut c, &inputs, 1);
        assert!((out.0[&4][0][0] - 0.5).abs() < 1e-6, "{}", out.0[&4][0][0]);
        // Its VAD reads where the auto gain acts: after the −6 dB fader.
        let mut taps = Taps::default();
        c.plan.process(0, &inputs, &mut taps);
        let v = taps.0[&5][0][0];
        assert!(
            (v - 0.5 * 0.501_187_2).abs() < 1e-6,
            "the VAD reads after the fader: {v}"
        );
        // An auto node first in the chain: the gain and the VAD tap move there,
        // before a +6 dB EQ.
        pre.strips[0].chain = vec![
            crate::mix::chain::Proc {
                id: "auto".into(),
                bypass: false,
                branch: None,
                kind: ProcKind::Auto {},
            },
            crate::mix::chain::Proc {
                id: "eq".into(),
                bypass: false,
                branch: None,
                kind: ProcKind::Eq {
                    bands: vec![crate::mix::chain::EqBand {
                        kind: crate::mix::chain::BandType::LowShelf,
                        freq_hz: 20_000.0,
                        q: 0.7,
                        gain_db: 6.0,
                        slope_db_per_oct: None,
                        enabled: true,
                    }],
                },
            },
        ];
        assert_eq!(pre.validate(2, 48), Ok(()));
        let mut c = compiler.compile(&pre, 48, 0, &aux_slots, &HashMap::new());
        let mut taps = Taps::default();
        c.plan.process(0, &inputs, &mut taps);
        assert_eq!(
            taps.0[&5],
            vec![vec![0.5; 48]],
            "the VAD reads before the auto node"
        );
        let mut twice = pre.clone();
        twice.strips[0].chain.push(crate::mix::chain::Proc {
            id: "auto-2".into(),
            bypass: false,
            branch: None,
            kind: ProcKind::Auto {},
        });
        assert!(twice.validate(2, 48).is_err(), "one auto node per chain");
    }

    #[test]
    fn parameter_changes_keep_the_structure_and_rewiring_does_not() {
        let mut compiler = Compiler::default();
        let base = mix();
        let a = compile(&mut compiler, &base, 48);
        let mut faded = base.clone();
        faded.strips[0].fader_db = Db(-6.0);
        faded.strips[1].pan = 0.5;
        faded.sends[0].mute = true;
        let b = compile(&mut compiler, &faded, 48);
        assert_eq!(a.structure, b.structure);
        let changed: Vec<_> = b
            .nodes
            .iter()
            .filter(|(id, n)| a.nodes[id].values != n.values)
            .collect();
        assert_eq!(changed.len(), 3);
        assert!(b
            .nodes
            .iter()
            .all(|(id, n)| a.nodes[id].signature == n.signature));

        let mut rewired = base.clone();
        rewired.sends[0].tap = Tap::PreFader;
        let c = compile(&mut compiler, &rewired, 48);
        assert_ne!(a.structure, c.structure);
        let differing = c
            .nodes
            .iter()
            .filter(|(id, n)| a.nodes[id].signature != n.signature)
            .count();
        assert_eq!(differing, 1, "only the send changed its wiring");

        let mut repatched = base;
        repatched.strips[0].patch[0] = Some(
            PatchPoint {
                input: 2,
                channel: 2,
            }
            .into(),
        );
        let d = compile(&mut compiler, &repatched, 48);
        assert_ne!(a.structure, d.structure);
    }

    /// B5: a strip with a B input set reads both every block; switching A/B
    /// only moves values (the plan stays, the gains ramp), adding the B set or
    /// repatching the set that is not heard keeps the heard path's nodes.
    #[test]
    fn input_sets_a_and_b() {
        use crate::mix::model::{InputSet, PatchPoint};
        let mut compiler = Compiler::default();
        let at = |input, channel| Some(Patch::Input(PatchPoint { input, channel }));
        let base = mix();
        let a = compile(&mut compiler, &base, 48);
        // vox (mono, input 1·1) gets a B set: input 2·2.
        let mut with_b = base.clone();
        with_b.strips[0].patch_b = vec![at(2, 2)];
        assert_eq!(with_b.validate(2, 48), Ok(()));
        let b = compile(&mut compiler, &with_b, 48);
        assert_ne!(a.structure, b.structure);
        // The heard path is carried: the trim and A's node keep their wiring.
        for key in ["strip/vox/trim", "strip/vox/ab/a"] {
            let id = compiler.ids[key];
            assert_eq!(a.nodes[&id].signature, b.nodes[&id].signature, "{key}");
        }
        let inputs = Inputs(vec![
            vec![vec![0.5; 48]],
            vec![vec![0.1; 48], vec![0.2; 48]],
        ]);
        let level = |c: &mut Compiled| run(c, &inputs, 1).0[&3][0][0];
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let mut b = b;
        // On A: 0.5 (vox) + 0.1 (music L).
        assert!((level(&mut b) - (0.5 * h + 0.1)).abs() < 1e-6);
        // On B: 0.2 (input 2·2) + 0.1; only values differ.
        let mut on_b = with_b.clone();
        on_b.strips[0].input_set = InputSet::B;
        let mut c = compile(&mut compiler, &on_b, 48);
        assert_eq!(b.structure, c.structure);
        assert!((level(&mut c) - (0.2 * h + 0.1)).abs() < 1e-6);
        let changed: Vec<_> = c
            .nodes
            .iter()
            .filter(|(id, n)| b.nodes[id].values != n.values)
            .map(|(id, _)| *id)
            .collect();
        let ab = [
            compiler.ids["strip/vox/ab/a"],
            compiler.ids["strip/vox/ab/b"],
        ];
        assert_eq!(changed.len(), 2);
        assert!(changed.iter().all(|id| ab.contains(id)));
        // The switch ramps: halfway through a 48-sample ramp both sets are heard.
        let node = |c: &Compiled, k: &str| c.nodes[&compiler.ids[k]].index;
        b.plan.set_param(
            b.plan.nodes[node(&b, "strip/vox/ab/a") as usize].id,
            &[0.0],
            48,
        );
        b.plan.set_param(
            b.plan.nodes[node(&b, "strip/vox/ab/b") as usize].id,
            &[1.0],
            48,
        );
        let out = run(&mut b, &inputs, 1).0[&3][0].clone();
        let mid = out[23];
        assert!(mid > 0.2 * h + 0.1 && mid < 0.5 * h + 0.1, "{mid}");
        assert!((out[47] - (0.2 * h + 0.1)).abs() < 1e-6);
        // Repatching B while A is heard leaves A's node and the trim alone.
        let mut re_b = with_b.clone();
        re_b.strips[0].patch_b = vec![at(2, 1)];
        let d = compile(&mut compiler, &re_b, 48);
        for key in ["strip/vox/trim", "strip/vox/ab/a"] {
            let id = compiler.ids[key];
            assert_eq!(b.nodes[&id].signature, d.nodes[&id].signature, "{key}");
        }
        let id = compiler.ids["strip/vox/ab/b"];
        assert_ne!(b.nodes[&id].signature, d.nodes[&id].signature);
        // B needs a B set; a B set has one entry per channel.
        let mut bad = base.clone();
        bad.strips[0].input_set = InputSet::B;
        assert!(bad.validate(2, 48).is_err());
        bad.strips[0].patch_b = vec![at(1, 1), at(1, 2)];
        assert!(bad.validate(2, 48).is_err());
        // The show file: without a B set as before; with one, it round-trips.
        let j = serde_json::to_value(&base.strips[0]).unwrap();
        assert!(j.get("patch_b").is_none() && j.get("input_set").is_none());
        let j = serde_json::to_value(&on_b.strips[0]).unwrap();
        assert_eq!(j["input_set"], "b");
        let back: crate::mix::model::Strip = serde_json::from_value(j).unwrap();
        assert_eq!(back, on_b.strips[0]);
    }

    #[test]
    fn polarity_trim_mute_and_nested_buses() {
        let mut m = mix();
        m.strips[0].polarity = vec![true];
        m.strips[0].trim_db = 6.0206;
        m.strips[1].mute = true;
        m.buses.push(Bus {
            fader_db: Db(-6.0206),
            ..bus("sub", Format::Mono)
        });
        m.sends.push(send("main", "sub", Tap::PostFader));
        m.outputs.push(Output {
            signal: "sub".into(),
            format: Some(Format::Stereo),
            commit_samples: None,
            tap: None,
        });
        assert_eq!(m.validate(2, 48), Ok(()));
        let mut compiler = Compiler::default();
        let slots = HashMap::from([("main".to_string(), 0), ("sub".to_string(), 1)]);
        let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        let inputs = Inputs(vec![
            vec![vec![0.25; 48]],
            vec![vec![0.5; 48], vec![0.5; 48]],
        ]);
        let out = run(&mut c, &inputs, 1);
        let h = std::f32::consts::FRAC_1_SQRT_2;
        // vox: −0.25 · 2 = −0.5, centred → −0.5·h per side; music muted.
        let l = -0.5 * h;
        assert!((out.0[&0][0][0] - l).abs() < 1e-5, "{}", out.0[&0][0][0]);
        // sub (mono) = (L + R) · −3 dB sum · −6 dB fader; published as stereo (C).
        let sub = 2.0 * l * 0.707_945_8 * 0.5;
        assert!((out.0[&1][0][0] - sub * h).abs() < 1e-5);
        assert_eq!(out.0[&1].len(), 2);
    }

    /// D326 (1.7.0): a subgroup is a label: a send into it plays as stored
    /// (here pre-fader at −20 dB), the same as into a plain bus.
    #[test]
    fn subgroup_sends_play_as_stored() {
        let mut m = Mix::default();
        m.strips.push(Strip {
            fader_db: Db(-6.0206),
            ..strip("vox", Format::Mono, 1)
        });
        m.buses.push(Bus {
            subgroup: true,
            kind: None,
            fader_db: Db(-6.0206),
            ..bus("sub", Format::Stereo)
        });
        m.sends.push(Send {
            gain_db: Db(-20.0),
            ..send("vox", "sub", Tap::PreFader)
        });
        m.outputs.push(Output {
            signal: "sub".into(),
            format: None,
            commit_samples: None,
            tap: None,
        });
        assert_eq!(m.validate(1, 48), Ok(()));
        let slots = HashMap::from([("sub".to_string(), 0)]);
        let inputs = Inputs(vec![vec![vec![0.5; 48]]]);
        let level = |m: &Mix| {
            let mut compiler = Compiler::default();
            let mut c = compiler.compile(m, 48, 0, &slots, &HashMap::new());
            run(&mut c, &inputs, 1).0[&0][0][0]
        };
        let as_sub = level(&m);
        m.buses[0].subgroup = false;
        assert_eq!(level(&m), as_sub, "the flag changes nothing");
        // 0.5 pre-fader at −20 dB, centred mono into stereo (−3 dB), bus fader −6 dB.
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let want = 0.5 * 0.1 * h * 0.5;
        assert!((as_sub - want).abs() < 1e-4, "{as_sub} != {want}");
    }

    fn limiter() -> Proc {
        serde_json::from_str(
            r#"{"id": "lim", "type": "limiter", "ceiling_db": -1, "release_ms": 50, "lookahead_ms": 1.5, "true_peak": false}"#,
        )
        .unwrap()
    }

    /// §17: delay compensation keeps parallel paths phase-coherent. One input on
    /// two strips, one with a 72-sample look-ahead limiter (not limiting), summed
    /// with opposite polarity: the bus nulls; without compensation it does not.
    #[test]
    fn delay_compensation_null_test() {
        let mut m = Mix::default();
        m.strips.push(strip("a", Format::Mono, 1));
        m.strips.push(strip("b", Format::Mono, 1));
        m.strips[0].chain.push(limiter());
        m.buses.push(bus("main", Format::Mono));
        m.sends.push(send("a", "main", Tap::PostFader));
        m.sends.push(Send {
            phase: true,
            ..send("b", "main", Tap::PostFader)
        });
        m.outputs.push(Output {
            signal: "main".into(),
            format: None,
            commit_samples: None,
            tap: None,
        });
        assert_eq!(m.validate(1, 96), Ok(()));
        let signal: Vec<f32> = (0..96 * 50)
            .map(|k| (k as f32 * 0.01).sin() * 0.3)
            .collect();
        let feed = |c: &mut Compiled| {
            let mut out = Outputs::default();
            for (k, block) in signal.chunks(96).enumerate() {
                let inputs = Inputs(vec![vec![block.to_vec()]]);
                c.plan.process((k * 96) as u64, &inputs, &mut out);
            }
            out.0[&3][0][960..].iter().fold(0f32, |m, v| m.max(v.abs()))
        };
        let mut compiler = Compiler::default();
        let mut c = compile(&mut compiler, &m, 96);
        assert_eq!(c.latency["main"], 72);
        assert!(feed(&mut c) < 1e-6, "compensated paths must null");
        m.buses[0].compensate = false;
        let mut c = compile(&mut compiler, &m, 96);
        assert!(feed(&mut c) > 0.01, "uncompensated paths do not null");
    }

    /// The leveler's safety limiter (48 samples) is compensated like a limiter:
    /// at unity gain the two paths null. An output taken before it reports no
    /// processing latency.
    #[test]
    fn leveler_latency_is_compensated() {
        let mut m = Mix::default();
        m.strips.push(strip("a", Format::Mono, 1));
        m.strips.push(strip("b", Format::Mono, 1));
        m.strips[0].chain = serde_json::from_str(
            r#"[{"id": "lev", "type": "leveler", "target_lufs": -23, "max_gain_db": 0, "max_cut_db": 0, "speed_db_per_s": 1, "gate_lufs": -50, "limiter": true, "ceiling_db": 0}]"#,
        )
        .unwrap();
        m.buses.push(bus("main", Format::Mono));
        m.sends.push(send("a", "main", Tap::PostFader));
        m.sends.push(Send {
            phase: true,
            ..send("b", "main", Tap::PostFader)
        });
        for (signal, tap) in [("main", None), ("a", Some(Tap::Input))] {
            m.outputs.push(Output {
                signal: signal.into(),
                format: None,
                commit_samples: None,
                tap,
            });
        }
        assert_eq!(m.validate(1, 96), Ok(()));
        let slots = HashMap::from([("main".to_string(), 3), ("a".to_string(), 4)]);
        let mut compiler = Compiler::default();
        let mut c = compiler.compile(&m, 96, 0, &slots, &HashMap::new());
        assert_eq!(c.latency["a"], 48);
        assert_eq!(c.output_latency["a"], 0);
        assert_eq!(c.output_latency["main"], 48);
        // 1.5.1: the DSP thread takes the look-ahead off the output's index.
        assert_eq!(c.plan.output_latency[3], 48);
        assert_eq!(c.plan.output_latency[4], 0);
        let mut out = Outputs::default();
        for k in 0..50 {
            let block: Vec<f32> = (0..96)
                .map(|i| ((k * 96 + i) as f32 * 0.01).sin() * 0.3)
                .collect();
            c.plan
                .process((k * 96) as u64, &Inputs(vec![vec![block]]), &mut out);
        }
        let rest = out.0[&3][0][960..].iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(rest < 1e-6, "{rest}");
    }

    /// §4.4: a loop closes through an explicit block delay; the signal comes back
    /// one block later at the send's gain.
    #[test]
    fn block_delay_feedback() {
        let mut m = Mix::default();
        m.strips.push(strip("s", Format::Mono, 1));
        m.buses.push(bus("main", Format::Mono));
        m.buses.push(bus("echo", Format::Mono));
        m.sends.push(send("s", "main", Tap::PostFader));
        m.sends.push(send("main", "echo", Tap::PostFader));
        m.sends.push(Send {
            gain_db: Db(-6.0206),
            block_delay: true,
            pan: None,
            ..send("echo", "main", Tap::PostFader)
        });
        m.outputs.push(Output {
            signal: "main".into(),
            format: None,
            commit_samples: None,
            tap: None,
        });
        assert_eq!(m.validate(1, 48), Ok(()));
        let mut compiler = Compiler::default();
        let mut c = compile(&mut compiler, &m, 48);
        let mut out = Outputs::default();
        for k in 0..4u64 {
            let x = if k == 0 { 1.0 } else { 0.0 };
            c.plan
                .process(k * 48, &Inputs(vec![vec![vec![x; 48]]]), &mut out);
        }
        // The loop's hold carries the input to main's output too.
        assert_eq!(c.plan.output_sources[3], vec![0]);
        let main = &out.0[&3][0];
        for (k, expected) in [1.0f32, 0.5, 0.25, 0.125].iter().enumerate() {
            assert!(
                (main[k * 48 + 10] - expected).abs() < 1e-4,
                "block {k}: {}",
                main[k * 48 + 10]
            );
        }
    }

    #[test]
    fn chain_taps_and_keys() {
        let mut m = mix();
        // vox → +6 dB in a dynamic-free chain (a delay node, then a compressor that
        // never acts); music ducked by vox.
        m.strips[0].chain = serde_json::from_str(
            r#"[{"id": "d", "type": "delay", "time": 10, "unit": "samples"},
                {"id": "c", "type": "compressor", "threshold_db": 0, "ratio": 2, "knee_db": 0, "attack_ms": 1, "release_ms": 50, "makeup_db": 6.0206, "detector": "peak"}]"#,
        )
        .unwrap();
        m.strips[1].chain = serde_json::from_str(
            r#"[{"id": "duck", "type": "ducker", "key": {"signal": "vox", "tap": "post-fader"}, "threshold_db": -40, "depth_db": 20, "attack_ms": 0, "hold_ms": 0, "release_ms": 0}]"#,
        )
        .unwrap();
        m.buses.push(bus("pre", Format::Mono));
        m.sends.push(send("vox", "pre", Tap::After("d".into())));
        m.outputs.push(Output {
            signal: "pre".into(),
            format: None,
            commit_samples: None,
            tap: None,
        });
        assert_eq!(m.validate(2, 48), Ok(()));
        let mut compiler = Compiler::default();
        let slots = HashMap::from([("main".to_string(), 0), ("pre".to_string(), 1)]);
        let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        assert_eq!(c.node_meters.len(), 3);
        let inputs = Inputs(vec![
            vec![vec![0.25; 48]],
            vec![vec![0.1; 48], vec![0.1; 48]],
        ]);
        let out = run(&mut c, &inputs, 3);
        let h = std::f32::consts::FRAC_1_SQRT_2;
        // pre: vox after the delay node (10 samples late), before the +6 dB compressor.
        assert_eq!(out.0[&1][0][5], 0.0);
        assert!((out.0[&1][0][100] - 0.25).abs() < 1e-6);
        // main: vox × 2 centred, music −20 dB (ducked).
        assert!(
            (out.0[&0][0][120] - (0.5 * h + 0.01)).abs() < 1e-4,
            "{}",
            out.0[&0][0][120]
        );
    }

    /// A 5.1 strip on input 1 with distinct levels per channel.
    fn surround_inputs() -> Inputs {
        Inputs(vec![[0.1f32, 0.2, 0.4, 0.8, 0.05, 0.0]
            .iter()
            .map(|v| vec![*v; 48])
            .collect()])
    }

    #[test]
    fn down_mix_global_and_per_bus() {
        use crate::mix::format::Downmix;
        let mut m = Mix::default();
        m.strips.push(strip("film", Format::Surround51, 1));
        m.buses.push(bus("main", Format::Stereo));
        m.buses.push(Bus {
            downmix: Some(Downmix {
                centre_db: Db(0.0),
                lfe_db: Db(0.0),
                ..Downmix::default()
            }),
            ..bus("own", Format::Stereo)
        });
        m.sends.push(send("film", "main", Tap::PostFader));
        m.sends.push(send("film", "own", Tap::PostFader));
        for b in ["main", "own"] {
            m.outputs.push(Output {
                signal: b.into(),
                format: None,
                commit_samples: None,
                tap: None,
            });
        }
        assert_eq!(m.validate(1, 48), Ok(()));
        let slots = HashMap::from([("main".to_string(), 0), ("own".to_string(), 1)]);
        let mut compiler = Compiler::default();
        let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        let out = run(&mut c, &surround_inputs(), 1);
        let h = std::f32::consts::FRAC_1_SQRT_2;
        // main: the default (L + 0.707 C + 0.707 Ls, LFE dropped).
        assert!((out.0[&0][0][0] - (0.1 + 0.4 * h + 0.05 * h)).abs() < 1e-6);
        assert!((out.0[&0][1][0] - (0.2 + 0.4 * h)).abs() < 1e-6);
        // own: C and LFE at 0 dB.
        assert!((out.0[&1][0][0] - (0.1 + 0.4 + 0.8 + 0.05 * h)).abs() < 1e-6);
        // A new global down-mix changes main's send, not own's: a rewire with a
        // fade (the send's signature), not a jump of the coefficients.
        let mut changed = m.clone();
        changed.settings.downmix.centre_db = Db(-6.0);
        let d = compiler.compile(&changed, 48, 0, &slots, &HashMap::new());
        assert_ne!(c.structure, d.structure);
        let differing: Vec<_> = d
            .nodes
            .iter()
            .filter(|(id, n)| c.nodes[id].signature != n.signature)
            .map(|(id, _)| *id)
            .collect();
        assert_eq!(differing, vec![compiler.node_id("send/film/main").unwrap()]);
        let mut d = d;
        let out = run(&mut d, &surround_inputs(), 1);
        let c6 = Db(-6.0).gain() as f32;
        assert!((out.0[&0][0][0] - (0.1 + 0.4 * c6 + 0.05 * h)).abs() < 1e-6);
        assert!((out.0[&1][0][0] - (0.1 + 0.4 + 0.8 + 0.05 * h)).abs() < 1e-6);
    }

    #[test]
    fn monitor_and_solo_down_mix() {
        use crate::mix::format::Downmix;
        let mut m = Mix::default();
        m.strips.push(strip("film", Format::Surround51, 1));
        m.control_room.monitors.push(
            serde_json::from_value(serde_json::json!({
                "id": "cr", "name": "CR", "format": "stereo",
                "source": {"signal": "film"}, "publish": true,
                "downmix": {"centre_db": "-inf", "surround_db": "-inf"}
            }))
            .unwrap(),
        );
        assert_eq!(m.validate(1, 48), Ok(()));
        let slots = HashMap::from([("monitor:cr".to_string(), 0)]);
        let mut compiler = Compiler::default();
        let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        let out = run(&mut c, &surround_inputs(), 1);
        // The monitor's own down-mix: front pair only.
        assert!((out.0[&0][0][0] - 0.1).abs() < 1e-6);
        assert!((out.0[&0][1][0] - 0.2).abs() < 1e-6);
        // The solo bus (AFL) follows the mix's down-mix; the monitor maps the
        // stereo solo bus as it is.
        m.control_room.monitors[0].downmix = None;
        m.settings.downmix = Downmix {
            centre_db: Db(0.0),
            ..Downmix::default()
        };
        compiler.solo = [("film".to_string(), SoloKind::Afl)].into();
        let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        let out = run(&mut c, &surround_inputs(), 1);
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let programme = Db(-21.0).gain() as f32;
        let front = 0.1 + 0.4 + 0.05 * h;
        assert!(
            (out.0[&0][0][0] - (front * programme + front)).abs() < 1e-5,
            "{}",
            out.0[&0][0][0]
        );
    }

    #[test]
    fn width_node_is_a_ramped_matrix() {
        let mut m = mix();
        m.strips[1].chain =
            serde_json::from_str(r#"[{"id": "w", "type": "width", "width_pct": 0}]"#).unwrap();
        m.buses.push(bus("after", Format::Stereo));
        m.sends.push(send("music", "after", Tap::After("w".into())));
        m.outputs.push(Output {
            signal: "after".into(),
            format: None,
            commit_samples: None,
            tap: None,
        });
        assert_eq!(m.validate(2, 48), Ok(()));
        let slots = HashMap::from([("main".to_string(), 0), ("after".to_string(), 1)]);
        let mut compiler = Compiler::default();
        let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        let inputs = Inputs(vec![
            vec![vec![0.0; 48]],
            vec![vec![0.1; 48], vec![0.3; 48]],
        ]);
        let out = run(&mut c, &inputs, 1);
        // 0 %: mono (L + R) / 2 on both, after the node and at the output.
        for slot in [0, 1] {
            assert!((out.0[&slot][0][0] - 0.2).abs() < 1e-6);
            assert!((out.0[&slot][1][0] - 0.2).abs() < 1e-6);
        }
        // Width and bypass are values of the node: the structure stays.
        let mut wide = m.clone();
        wide.strips[1].chain[0].bypass = true;
        let d = compiler.compile(&wide, 48, 0, &slots, &HashMap::new());
        assert_eq!(c.structure, d.structure);
        let id = compiler.node_id("proc/music/w").unwrap();
        assert_eq!(d.nodes[&id].values, vec![1.0, 0.0, 0.0, 1.0]);
        let mut w = m.clone();
        w.strips[1].chain[0] =
            serde_json::from_str(r#"{"id": "w", "type": "width", "width_pct": 200}"#).unwrap();
        let e = compiler.compile(&w, 48, 0, &slots, &HashMap::new());
        assert_eq!(c.structure, e.structure);
        // The mode is structure.
        w.strips[1].chain[0] = serde_json::from_str(
            r#"{"id": "w", "type": "width", "width_pct": 100, "output": "ms"}"#,
        )
        .unwrap();
        let f = compiler.compile(&w, 48, 0, &slots, &HashMap::new());
        assert_ne!(c.structure, f.structure);
        // On a mono strip it cannot run: it passes the signal through.
        let mut mono = mix();
        mono.strips[0].chain =
            serde_json::from_str(r#"[{"id": "w", "type": "width", "width_pct": 0}]"#).unwrap();
        let mut g = compiler.compile(&mono, 48, 0, &slots, &HashMap::new());
        let out = run(
            &mut g,
            &Inputs(vec![
                vec![vec![0.5; 48]],
                vec![vec![0.0; 48], vec![0.0; 48]],
            ]),
            1,
        );
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert!((out.0[&0][0][0] - 0.5 * h).abs() < 1e-6);
        assert_eq!(mono.chain_warnings("vox").len(), 1);
    }

    fn pos(azimuth_deg: f64) -> crate::mix::model::SurroundPos {
        crate::mix::model::SurroundPos {
            azimuth_deg,
            elevation_deg: 0.0,
            spread_pct: 0.0,
            divergence_pct: 0.0,
            lfe_db: crate::mix::chain::LFE_OFF_DB,
            lfe_only: false,
        }
    }

    /// B2: "LFE only" sends the strip into the LFE alone.
    #[test]
    fn surround_panner_lfe_only() {
        let mut m = Mix::default();
        m.strips.push(strip("fx", Format::Mono, 1));
        m.strips[0].surround = vec![Some(crate::mix::model::SurroundPos {
            lfe_only: true,
            ..pos(30.0)
        })];
        m.buses.push(bus("surround", Format::Surround51));
        m.sends.push(send("fx", "surround", Tap::PostPan));
        let (_, _, matrix) = m.strip_surround(&m.sends[0]).unwrap();
        assert_eq!(matrix, vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn surround_panner_feeds_a_surround_bus() {
        let mut m = Mix::default();
        m.strips.push(strip("fx", Format::Mono, 1));
        m.strips.push(strip("amb", Format::Stereo, 2));
        m.strips[0].surround = vec![Some(crate::mix::model::SurroundPos {
            lfe_db: -6.0,
            ..pos(110.0)
        })];
        m.strips[1].surround = vec![Some(pos(0.0))];
        m.strips[0].pan = -1.0; // the L/R pan: hard left, for the stereo bus
        m.buses.push(bus("surround", Format::Surround51));
        m.buses.push(bus("wide", Format::Surround71));
        m.buses.push(bus("st", Format::Stereo));
        m.sends.push(send("fx", "surround", Tap::PostPan));
        m.sends.push(send("amb", "wide", Tap::PostPan));
        m.sends.push(send("fx", "st", Tap::PostPan));
        for b in ["surround", "wide", "st"] {
            m.outputs.push(Output {
                signal: b.into(),
                format: None,
                commit_samples: None,
                tap: None,
            });
        }
        assert_eq!(m.validate(2, 48), Ok(()));
        // The post-pan tap is the L/R panner's: stereo.
        assert_eq!(m.tap_format("fx", &Tap::PostPan), Some(Format::Stereo));
        assert_eq!(m.tap_format("amb", &Tap::PostPan), Some(Format::Stereo));
        let slots = HashMap::from([
            ("surround".to_string(), 0),
            ("wide".to_string(), 1),
            ("st".to_string(), 2),
        ]);
        let mut compiler = Compiler::default();
        let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        let inputs = Inputs(vec![
            vec![vec![0.5; 48]],
            vec![vec![0.1; 48], vec![0.3; 48]],
        ]);
        let out = run(&mut c, &inputs, 1);
        let surround = &out.0[&0];
        // At 110°: Rs alone; the LFE at −6 dB.
        for (ch, expected) in [(0, 0.0), (1, 0.0), (2, 0.0), (4, 0.0), (5, 0.5)] {
            assert!(
                (surround[ch][0] - expected).abs() < 1e-6,
                "{ch}: {}",
                surround[ch][0]
            );
        }
        assert!((surround[3][0] - 0.5 * Db(-6.0).gain() as f32).abs() < 1e-6);
        // Stereo into 7.1 at 0°: L on L, R on R (a 16-value matrix).
        let wide = &out.0[&1];
        assert!((wide[0][0] - 0.1).abs() < 1e-6 && (wide[1][0] - 0.3).abs() < 1e-6);
        assert!(wide[2..].iter().all(|ch| ch[0].abs() < 1e-6));
        // The stereo bus gets the L/R pan: hard left.
        let st = &out.0[&2];
        assert!((st[0][0] - 0.5).abs() < 1e-6 && st[1][0].abs() < 1e-6);
        // Moving it is a value change; removing it is a rewire back to the
        // L/R panner, up-mixed into 5.1 L and R.
        let mut moved = m.clone();
        moved.strips[0].surround[0] = Some(crate::mix::model::SurroundPos {
            spread_pct: 50.0,
            ..pos(-30.0)
        });
        let d = compiler.compile(&moved, 48, 0, &slots, &HashMap::new());
        assert_eq!(c.structure, d.structure);
        let mut off = m.clone();
        off.strips[0].surround.clear();
        off.strips[0].pan = 0.0;
        let mut e = compiler.compile(&off, 48, 0, &slots, &HashMap::new());
        assert_ne!(c.structure, e.structure);
        let out = run(&mut e, &inputs, 1);
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert!((out.0[&0][0][0] - 0.5 * h).abs() < 1e-6);
        // A send of its own (B6) comes first; a pre-fader send is not panned.
        let mut own = m.clone();
        own.sends[0].pan = Some(crate::mix::model::SendPan {
            azimuth_deg: -110.0,
            spread_pct: 0.0,
            divergence_pct: 0.0,
            lfe_db: crate::mix::chain::LFE_OFF_DB,
        });
        let mut f = compiler.compile(&own, 48, 0, &slots, &HashMap::new());
        let out = run(&mut f, &inputs, 1);
        assert!((out.0[&0][4][0] - 0.5).abs() < 1e-6, "Ls");
        assert!(out.0[&0][5][0].abs() < 1e-6, "not Rs");
        let mut pre = m.clone();
        pre.sends[0].tap = Tap::PreFader;
        assert!(pre.strip_surround(&pre.sends[0]).is_none());
        // Wrong lengths are refused; a format change fits it.
        let mut bad = m.clone();
        bad.strips[0].surround.push(Some(pos(0.0)));
        assert!(bad.validate(2, 48).unwrap_err().contains("surround"));
        let mut wider = m;
        crate::mix::reformat::change_format(&mut wider, "fx", Format::Surround51).unwrap();
        assert!(wider.strips[0].surround.is_empty());
    }

    /// A 5.1 strip with a position per channel (A8): a moved channel is panned,
    /// the others (and the LFE) stay 1:1.
    #[test]
    fn a_wide_strip_pans_each_channel() {
        let mut m = Mix::default();
        m.strips.push(strip("film", Format::Surround51, 1));
        let mut p = vec![None; 6];
        p[2] = Some(pos(110.0)); // the centre channel to Rs
        p[3] = Some(pos(0.0)); // the LFE is never panned
        m.strips[0].surround = p;
        m.buses.push(bus("sur", Format::Surround51));
        m.sends.push(send("film", "sur", Tap::PostPan));
        m.outputs.push(Output {
            signal: "sur".into(),
            format: None,
            commit_samples: None,
            tap: None,
        });
        assert_eq!(m.validate(1, 48), Ok(()));
        let slots = HashMap::from([("sur".to_string(), 0)]);
        let mut compiler = Compiler::default();
        let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        let inputs = Inputs(vec![(0..6)
            .map(|ch| vec![0.1 * (ch + 1) as f32; 48])
            .collect()]);
        let out = run(&mut c, &inputs, 1);
        let sur = &out.0[&0];
        let want = [0.1, 0.2, 0.0, 0.4, 0.5, 0.6 + 0.3];
        for (ch, w) in want.iter().enumerate() {
            assert!((sur[ch][0] - w).abs() < 1e-6, "{ch}: {}", sur[ch][0]);
        }
        // A send pan left from when the strip was mono does not apply to a 5.1
        // source (B6), so it does not stop the strip's panner either.
        let mut stale = m.clone();
        stale.sends[0].pan = Some(crate::mix::model::SendPan {
            azimuth_deg: -110.0,
            spread_pct: 0.0,
            divergence_pct: 0.0,
            lfe_db: crate::mix::chain::LFE_OFF_DB,
        });
        assert!(stale.strip_surround(&stale.sends[0]).is_some());
        let mut d = compiler.compile(&stale, 48, 0, &slots, &HashMap::new());
        let out = run(&mut d, &inputs, 1);
        for (ch, w) in want.iter().enumerate() {
            assert!(
                (out.0[&0][ch][0] - w).abs() < 1e-6,
                "stale {ch}: {}",
                out.0[&0][ch][0]
            );
        }
        // A mono strip's position cannot be null.
        m.strips.push(strip("vox", Format::Mono, 1));
        m.strips[1].surround = vec![None];
        assert!(m.validate(1, 48).is_err());
    }

    /// Unfolded members (A13): offsets on the fader and trim, a member mute;
    /// the L/R balance of a wide strip (A5).
    #[test]
    fn members_offset_fader_trim_and_mute() {
        use crate::mix::model::Member;
        let mut m = Mix::default();
        m.strips.push(strip("fx", Format::Stereo, 1));
        m.strips[0].fader_db = Db(-6.0);
        m.strips[0].members = vec![
            Member {
                fader_db: Db(6.0),
                trim_db: -6.0,
                mute: false,
            },
            Member {
                fader_db: Db(0.0),
                trim_db: 0.0,
                mute: true,
            },
        ];
        m.strips.push(strip("film", Format::Surround51, 2));
        m.strips[1].pan = 1.0; // right only: the left channels go
        m.buses.push(bus("st", Format::Stereo));
        m.buses.push(bus("sur", Format::Surround51));
        m.sends.push(send("fx", "st", Tap::PostPan));
        m.sends.push(send("film", "sur", Tap::PostPan));
        for b in ["st", "sur"] {
            m.outputs.push(Output {
                signal: b.into(),
                format: None,
                commit_samples: None,
                tap: None,
            });
        }
        assert_eq!(m.validate(2, 48), Ok(()));
        let slots = HashMap::from([("st".to_string(), 0), ("sur".to_string(), 1)]);
        let mut compiler = Compiler::default();
        let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        let inputs = Inputs(vec![
            vec![vec![0.5; 48], vec![0.5; 48]],
            vec![vec![0.5; 48]; 6],
        ]);
        let out = run(&mut c, &inputs, 1);
        // L: −6 + 6 fader, −6 trim; R muted.
        let st = &out.0[&0];
        assert!(
            (st[0][0] - 0.5 * Db(-6.0).gain() as f32).abs() < 1e-6,
            "{}",
            st[0][0]
        );
        assert!(st[1][0].abs() < 1e-6);
        let sur = &out.0[&1];
        for (ch, w) in [0.0, 0.5, 0.5, 0.5, 0.0, 0.5].iter().enumerate() {
            assert!((sur[ch][0] - w).abs() < 1e-6, "{ch}: {}", sur[ch][0]);
        }
        // Moving a member or the balance is a value change.
        let mut moved = m.clone();
        moved.strips[0].members[1].fader_db = Db(-3.0);
        moved.strips[1].pan = 0.0;
        let d = compiler.compile(&moved, 48, 0, &slots, &HashMap::new());
        assert_eq!(c.structure, d.structure);
        // A snapshot recalls the member offsets by class: fader, trim, mute.
        let snap = crate::mix::show::capture(&m, "s".into(), "S".into(), 0);
        let mut later = m.clone();
        later.strips[0].members[0] = Member {
            fader_db: Db(-20.0),
            trim_db: 3.0,
            mute: true,
        };
        let only = |c| crate::mix::show::Filter {
            classes: Some(vec![c]),
            ..Default::default()
        };
        crate::mix::show::recall(&mut later, &snap, &only(crate::mix::show::Class::Fader));
        assert_eq!(
            later.strips[0].members[0],
            Member {
                fader_db: Db(6.0),
                trim_db: 3.0,
                mute: true
            }
        );
        crate::mix::show::recall(&mut later, &snap, &only(crate::mix::show::Class::Trim));
        crate::mix::show::recall(&mut later, &snap, &only(crate::mix::show::Class::Mute));
        assert_eq!(later.strips[0].members, m.strips[0].members);
        // The member list has one entry per channel.
        let mut bad = m.clone();
        bad.strips[0].members.pop();
        assert!(bad.validate(2, 48).unwrap_err().contains("members"));
        // It saves without the new fields while unset (a 1.5 show).
        let plain = serde_json::to_value(Strip::new("x", Format::Stereo)).unwrap();
        for k in ["surround", "members", "unlinked"] {
            assert!(plain.get(k).is_none(), "{k}");
        }
    }

    #[test]
    fn surround_panner_lifts_into_a_height_bus() {
        let mut m = Mix::default();
        m.strips.push(strip("fx", Format::Mono, 1));
        m.strips[0].surround = vec![Some(crate::mix::model::SurroundPos {
            elevation_deg: 90.0,
            ..pos(-45.0)
        })];
        m.strips.push(strip("amb", Format::Stereo, 2));
        m.strips[1].surround = vec![Some(crate::mix::model::SurroundPos {
            elevation_deg: 45.0,
            ..pos(0.0)
        })];
        m.buses.push(bus("imm", Format::Surround714));
        m.sends.push(send("fx", "imm", Tap::PostPan));
        m.sends.push(send("amb", "imm", Tap::PostPan));
        m.outputs.push(Output {
            signal: "imm".into(),
            format: None,
            commit_samples: None,
            tap: None,
        });
        assert_eq!(m.validate(3, 48), Ok(()));
        let slots = HashMap::from([("imm".to_string(), 0)]);
        let mut compiler = Compiler::default();
        let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        let silent = vec![vec![0.0; 48], vec![0.0; 48]];
        let out = run(
            &mut c,
            &Inputs(vec![vec![vec![0.5; 48]], silent.clone()]),
            1,
        );
        // Up at −45°: Ltf (channel 9 of 12) alone.
        let imm = &out.0[&0];
        for (ch, v) in imm.iter().enumerate() {
            let expected = if ch == 8 { 0.5 } else { 0.0 };
            assert!((v[0] - expected).abs() < 1e-6, "{ch}: {}", v[0]);
        }
        // The stereo strip at 0°, 45° up: L (at −30°) half its power on the L
        // speaker, half in the top layer.
        let out = run(
            &mut c,
            &Inputs(vec![
                vec![vec![0.0; 48]],
                vec![vec![0.4; 48], vec![0.0; 48]],
            ]),
            1,
        );
        let imm = &out.0[&0];
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert!((imm[0][0] - 0.4 * h).abs() < 1e-6);
        let top: f32 = imm[8..].iter().map(|ch| ch[0] * ch[0]).sum();
        assert!((top - 0.08).abs() < 1e-6, "{top}");
        // At 0° the height is not written; above 90° is refused.
        let flat = serde_json::to_value(pos(0.0)).unwrap();
        assert!(flat.get("elevation_deg").is_none(), "{flat}");
        let mut high = m;
        high.strips[0].surround[0] = Some(crate::mix::model::SurroundPos {
            elevation_deg: 95.0,
            ..pos(0.0)
        });
        assert!(high.validate(3, 48).unwrap_err().contains("elevation_deg"));
    }

    /// The new nodes and the down-mix (D1–D5) as one plan.
    #[test]
    fn a_send_pans_a_mono_strip_into_a_surround_bus() {
        use crate::mix::model::SendPan;
        let mut m = Mix::default();
        m.strips.push(strip("vox", Format::Mono, 1));
        m.strips[0].pan = -1.0; // the strip's own panner: hard left
        m.buses.push(bus("s51", Format::Surround51));
        m.buses.push(bus("s514", Format::Surround514));
        m.buses.push(bus("st", Format::Stereo));
        let pan = SendPan {
            azimuth_deg: 110.0,
            spread_pct: 0.0,
            divergence_pct: 0.0,
            lfe_db: crate::mix::chain::LFE_OFF_DB,
        };
        for to in ["s51", "s514", "st"] {
            m.sends.push(Send {
                pan: Some(pan),
                ..send("vox", to, Tap::PostPan)
            });
            m.outputs.push(Output {
                signal: to.into(),
                format: None,
                commit_samples: None,
                tap: None,
            });
        }
        assert_eq!(m.validate(2, 48), Ok(()));
        // Not for a stereo bus: the strip's panner as before.
        assert!(m.send_pan(&m.sends[2]).is_none());
        let slots = HashMap::from([
            ("s51".to_string(), 0),
            ("s514".to_string(), 1),
            ("st".to_string(), 2),
        ]);
        let mut compiler = Compiler::default();
        let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        let inputs = Inputs(vec![vec![vec![0.5; 48]]]);
        let out = run(&mut c, &inputs, 1);
        // At 110°: all in Rs (channel 6), whatever the strip's panner says.
        for slot in [0, 1] {
            let o = &out.0[&slot];
            for (ch, x) in o.iter().enumerate() {
                let want = if ch == 5 { 0.5 } else { 0.0 };
                assert!((x[0] - want).abs() < 1e-5, "slot {slot} ch {ch}: {}", x[0]);
            }
        }
        assert!((out.0[&2][0][0] - 0.5).abs() < 1e-5 && out.0[&2][1][0].abs() < 1e-6);
        // Moving it changes only values: no new structure.
        let before = c.structure;
        m.sends[0].pan.as_mut().unwrap().azimuth_deg = -30.0;
        let c2 = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        assert_eq!(c2.structure, before);
        // The send reads the strip after its mute: muted, nothing arrives.
        m.strips[0].mute = true;
        let mut c3 = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        let out = run(&mut c3, &inputs, 2);
        assert!(out.0[&0]
            .iter()
            .all(|ch| ch[48..].iter().all(|x| x.abs() < 1e-6)));
        m.strips[0].mute = false;
        // Out of range is refused.
        m.sends[0].pan.as_mut().unwrap().spread_pct = 120.0;
        assert!(m.validate(2, 48).unwrap_err().contains("spread_pct"));
    }

    #[test]
    fn a_send_pans_a_stereo_strip_into_7_1_4() {
        use crate::mix::model::SendPan;
        let mut m = Mix::default();
        m.strips.push(strip("music", Format::Stereo, 1));
        m.buses.push(bus("imm", Format::Surround714));
        m.sends.push(Send {
            pan: Some(SendPan {
                azimuth_deg: 0.0,
                spread_pct: 0.0,
                divergence_pct: 0.0,
                lfe_db: crate::mix::chain::LFE_OFF_DB,
            }),
            ..send("music", "imm", Tap::PostPan)
        });
        m.outputs.push(Output {
            signal: "imm".into(),
            format: None,
            commit_samples: None,
            tap: None,
        });
        assert_eq!(m.validate(2, 48), Ok(()));
        let slots = HashMap::from([("imm".to_string(), 0)]);
        let mut compiler = Compiler::default();
        let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        let inputs = Inputs(vec![vec![vec![0.5; 48], vec![0.25; 48]]]);
        let out = run(&mut c, &inputs, 1);
        let o = &out.0[&0];
        assert_eq!(o.len(), 12);
        // Front centre: the strip's L at −30° (L), its R at +30° (R); nothing
        // else, the heights (channels 9–12) included.
        for (ch, x) in o.iter().enumerate() {
            let want = match ch {
                0 => 0.5,
                1 => 0.25,
                _ => 0.0,
            };
            assert!((x[0] - want).abs() < 1e-5, "ch {ch}: {}", x[0]);
        }
    }

    fn spatial_mix() -> Mix {
        let mut m = Mix::default();
        m.strips.push(strip("film", Format::Surround51, 1));
        m.strips.push(strip("music", Format::Stereo, 2));
        m.strips.push(strip("fx", Format::Mono, 3));
        m.strips[0].chain = serde_json::from_str(
            r#"[{"id": "eq", "type": "eq", "bands": [
                    {"type": "high-pass", "freq_hz": 40, "q": 0.7, "slope_db_per_oct": 24},
                    {"type": "bell", "freq_hz": 1000, "q": 1, "gain_db": 3},
                    {"type": "low-pass", "freq_hz": 16000, "q": 0.7, "slope_db_per_oct": 12}]},
                {"id": "w", "type": "width", "width_pct": 50, "bypass": true}]"#,
        )
        .unwrap();
        m.strips[1].chain = serde_json::from_str(
            r#"[{"id": "w", "type": "width", "width_pct": 150, "input": "ms"}]"#,
        )
        .unwrap();
        m.strips[2].surround = vec![Some(crate::mix::model::SurroundPos {
            azimuth_deg: 60.0,
            elevation_deg: 0.0,
            spread_pct: 20.0,
            divergence_pct: 30.0,
            lfe_db: -10.0,
            lfe_only: false,
        })];
        m.buses.push(bus("surround", Format::Surround51));
        m.buses.push(Bus {
            downmix: Some(crate::mix::format::Downmix {
                centre_db: Db(-4.5),
                normalise: true,
                ..Default::default()
            }),
            ..bus("main", Format::Stereo)
        });
        for (from, to) in [
            ("film", "surround"),
            ("music", "surround"),
            ("fx", "surround"),
            ("film", "main"),
            ("fx", "main"),
            ("surround", "main"),
        ] {
            m.sends.push(send(from, to, m.default_tap(from)));
        }
        m.outputs.push(Output {
            signal: "main".into(),
            format: None,
            commit_samples: None,
            tap: None,
        });
        m
    }

    #[test]
    fn spatial_nodes_never_allocate_on_the_dsp_thread() {
        struct Null;
        impl OutputSink for Null {
            fn write(&mut self, _: usize, _: usize, _: usize, _: &[f32]) {}
        }
        let m = spatial_mix();
        assert_eq!(m.validate(3, 96), Ok(()));
        let mut compiler = Compiler::default();
        let mut c = compiler.compile(&m, 96, 480, &slots(), &HashMap::new());
        let tone: Vec<f32> = (0..96).map(|k| (k as f32 * 0.1).sin() * 0.3).collect();
        let inputs = Inputs(vec![
            vec![tone.clone(); 6],
            vec![tone.clone(); 2],
            vec![tone.clone()],
        ]);
        let width = compiler.node_id("proc/music/w").unwrap();
        let pan = compiler.node_id("surround/fx/surround").unwrap();
        let eq = compiler.node_id("proc/film/eq").unwrap();
        // (Computed on the control side, as the compiler does.)
        let moved =
            super::super::spatial::surround_pan(Format::Surround51, 1, -100.0, 0.0, 0.0, 0.0, 0.0);
        let before = crate::test_alloc::allocations();
        for k in 0..200u64 {
            if k == 50 {
                // Ramps: the width, the panner's matrix, a pass band's frequency.
                assert!(c.plan.set_param(width, &[0.5, 0.5, 0.5, 0.5], 4800));
                assert!(c.plan.set_param(pan, &moved, 4800));
                assert!(c.plan.set_proc_param(eq, 1, 120.0, 4800));
            }
            c.plan.process(k * 96, &inputs, &mut Null);
        }
        assert_eq!(crate::test_alloc::allocations() - before, 0);
    }

    fn node(id: &str, kind: ProcKind) -> Proc {
        Proc {
            id: id.into(),
            bypass: false,
            branch: None,
            kind,
        }
    }

    fn tone() -> ProcKind {
        ProcKind::Oscillator {
            waveform: super::super::chain::Waveform::White,
            freq_hz: 1000.0,
            level_dbfs: -20.0,
            sweep_to_hz: 20_000.0,
            sweep_s: 10.0,
        }
    }

    #[test]
    fn nodes_after_the_fader_run_post_fader() {
        let mut compiler = Compiler::default();
        let inputs = Inputs(vec![
            vec![vec![0.5; 48]],
            vec![vec![0.1; 48], vec![0.2; 48]],
        ]);
        // A tone after the fader plays with the fader closed; before it, not.
        let mut m = mix();
        m.strips[0].fader_db = Db::MINUS_INF;
        m.strips[0].chain = vec![node("fader", ProcKind::Fader {}), node("osc", tone())];
        assert_eq!(m.validate(2, 48), Ok(()));
        let mut c = compile(&mut compiler, &m, 48);
        let out = run(&mut c, &inputs, 2);
        assert!(
            out.0[&3][0].iter().any(|v| (v - 0.1).abs() > 1e-3),
            "tone post-fader"
        );
        m.strips[0].chain.swap(0, 1);
        let mut c = compile(&mut compiler, &m, 48);
        let out = run(&mut c, &inputs, 2);
        assert!(
            out.0[&3][0].iter().all(|v| (v - 0.1).abs() < 1e-6),
            "only music: the tone is before the closed fader"
        );
        // Two faders are refused.
        m.strips[0].chain.push(node("fader-2", ProcKind::Fader {}));
        assert!(m.validate(2, 48).unwrap_err().contains("one fader"));
    }

    #[test]
    fn post_fader_is_the_end_of_the_flow_and_after_fader_right_after_it() {
        let mut compiler = Compiler::default();
        let mut m = mix();
        m.strips[0].chain = vec![
            node("fader", ProcKind::Fader {}),
            node(
                "d",
                ProcKind::Delay {
                    time: 10.0,
                    unit: super::super::chain::DelayUnit::Samples,
                    frame_rate: None,
                },
            ),
        ];
        m.buses.push(bus("a", Format::Mono));
        m.buses.push(bus("b", Format::Mono));
        m.sends.push(Send {
            ..send("vox", "a", Tap::PostFader)
        });
        m.sends.push(send("vox", "b", Tap::After("fader".into())));
        m.buses[1].compensate = false;
        m.buses[2].compensate = false;
        assert_eq!(m.validate(2, 48), Ok(()));
        let slots = HashMap::from([("a".to_string(), 1), ("b".to_string(), 2)]);
        for id in ["a", "b"] {
            m.outputs.push(Output {
                signal: id.into(),
                format: None,
                commit_samples: None,
                tap: None,
            });
        }
        let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        let inputs = Inputs(vec![vec![vec![0.5; 48]], vec![]]);
        let out = run(&mut c, &inputs, 1);
        assert_eq!(out.0[&1][0][9], 0.0, "post-fader: after the delay");
        assert_eq!(out.0[&1][0][10], 0.5);
        assert_eq!(out.0[&2][0][0], 0.5, "after the fader: before the delay");
    }

    #[test]
    fn a_lifted_direct_out_sounds_as_before() {
        let inputs = Inputs(vec![
            vec![(0..48).map(|i| i as f32 / 48.0).collect()],
            vec![vec![0.1; 48], vec![0.2; 48]],
        ]);
        let eq = node(
            "eq-1",
            ProcKind::Eq {
                bands: vec![super::super::chain::EqBand {
                    kind: super::super::chain::BandType::Bell,
                    freq_hz: 1000.0,
                    q: 1.0,
                    gain_db: 6.0,
                    slope_db_per_oct: None,
                    enabled: true,
                }],
            },
        );
        for tap in [
            None,
            Some(Tap::PreFader),
            Some(Tap::PostEq),
            Some(Tap::PreEq),
            Some(Tap::After("eq-1".into())),
            Some(Tap::Input),
            Some(Tap::PostPan),
        ] {
            let mut m = mix();
            m.strips[0].fader_db = Db(-6.0);
            m.strips[0].chain = vec![eq.clone()];
            m.automixes.push(crate::mix::auto::Automix {
                id: "am".into(),
                name: "am".into(),
                enabled: true,
                last_mic_hold: true,
                vad_weighting: false,
                members: vec![crate::mix::auto::AutomixMember::new("vox")],
                recall_safe: false,
            });
            m.outputs.push(Output {
                signal: "vox".into(),
                format: None,
                commit_samples: None,
                tap: tap.clone(),
            });
            let mut lifted = m.clone();
            let changed = lifted.lift_direct_outs();
            assert_eq!(
                changed,
                !matches!(tap, Some(Tap::Input | Tap::PostPan)),
                "{tap:?}"
            );
            assert_eq!(lifted.validate(2, 48), Ok(()), "{tap:?}");
            assert_eq!(lifted.chain_outputs().len(), usize::from(changed));
            let slots = HashMap::from([("main".to_string(), 3), ("vox".to_string(), 4)]);
            let run_one = |mix: &Mix| {
                let mut compiler = Compiler {
                    auto: HashMap::from([("vox".to_string(), vec![0.5])]),
                    ..Default::default()
                };
                let mut c = compiler.compile(mix, 48, 0, &slots, &HashMap::new());
                (run(&mut c, &inputs, 2), c.output_latency["vox"])
            };
            let (before, lb) = run_one(&m);
            let (after, la) = run_one(&lifted);
            assert_eq!(before.0[&4], after.0[&4], "{tap:?}: the direct out");
            assert_eq!(before.0[&3], after.0[&3], "{tap:?}: the bus");
            assert_eq!(lb, la);
            assert!(before.0[&4][0].iter().any(|v| *v != 0.0));
        }
    }

    #[test]
    fn several_direct_outs_have_their_own_keys() {
        let mut m = mix();
        m.strips[0].fader_db = Db(-6.0);
        m.strips[0].chain = vec![
            node(
                "out",
                ProcKind::DirectOut {
                    format: None,
                    commit_samples: None,
                    downmix_set: None,
                    pre_trim: false,
                },
            ),
            node("fader", ProcKind::Fader {}),
            node(
                "out-2",
                ProcKind::DirectOut {
                    format: Some(Format::Stereo),
                    commit_samples: None,
                    downmix_set: None,
                    pre_trim: false,
                },
            ),
        ];
        assert_eq!(m.validate(2, 48), Ok(()));
        let keys: Vec<String> = m.chain_outputs().into_iter().map(|o| o.key).collect();
        assert_eq!(keys, ["vox", "vox/out-2"]);
        let slots = HashMap::from([("vox".to_string(), 1), ("vox/out-2".to_string(), 2)]);
        let mut c = Compiler::default().compile(&m, 48, 0, &slots, &HashMap::new());
        let out = run(&mut c, &Inputs(vec![vec![vec![0.5; 48]], vec![]]), 1);
        assert_eq!(out.0[&1][0][0], 0.5, "pre-fader");
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let post = 0.5 * 0.501_187_2 * h;
        assert!(
            (out.0[&2][1][0] - post).abs() < 1e-6,
            "post-fader, mono into stereo"
        );
        // A bypassed direct out writes silence; a bus has none.
        m.strips[0].chain[2].bypass = true;
        let mut c = Compiler::default().compile(&m, 48, 0, &slots, &HashMap::new());
        let out = run(&mut c, &Inputs(vec![vec![vec![0.5; 48]], vec![]]), 1);
        assert!(out.0[&2][0].iter().all(|v| *v == 0.0));
        m.buses[0].chain.push(node(
            "out",
            ProcKind::DirectOut {
                format: None,
                commit_samples: None,
                downmix_set: None,
                pre_trim: false,
            },
        ));
        assert!(m.validate(2, 48).is_err());
    }

    #[test]
    fn an_insert_sends_and_returns_and_bypass_passes_dry() {
        let mut m = mix();
        m.strips[0].chain = vec![node(
            "insert-1",
            ProcKind::Insert {
                send_db: -6.0,
                return_db: 6.0,
                return_input: Some(2),
                return_channel: 2,
                commit_samples: None,
            },
        )];
        m.sends[0].tap = Tap::PostFader;
        assert_eq!(m.validate(2, 48), Ok(()));
        assert_eq!(m.chain_outputs()[0].key, "vox/insert-1");
        let slots = HashMap::from([("main".to_string(), 3), ("vox/insert-1".to_string(), 1)]);
        let inputs = Inputs(vec![
            vec![vec![0.5; 48]],
            vec![vec![0.1; 48], vec![0.2; 48]],
        ]);
        let mut compiler = Compiler::default();
        let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        // Several blocks: the insert's output must not add up from block to block.
        let out = run(&mut c, &inputs, 4);
        assert!(
            (out.0[&1][0][0] - 0.5 * 0.501_187_2).abs() < 1e-6,
            "send at −6 dB"
        );
        let h = std::f32::consts::FRAC_1_SQRT_2;
        // The return (input 2, channel 2: 0.2) at +6 dB replaces vox, plus music.
        let want = 0.2 * 1.995_262_3 * h + 0.1;
        assert_eq!(out.0[&3][0].len(), 4 * 48);
        assert!(
            out.0[&3][0].iter().all(|v| (v - want).abs() < 1e-5),
            "{:?}",
            &out.0[&3][0][..]
        );
        let ids: Vec<&String> = c.meters.iter().map(|(k, _, _)| k).collect();
        assert!(ids.contains(&&"insert:vox/insert-1:send".to_string()));
        assert!(ids.contains(&&"insert:vox/insert-1:return".to_string()));
        assert_eq!(c.plan.meters.probes.len(), 1);
        // Bypass: the dry signal, the send keeps going; a value change only.
        let structure = c.structure;
        m.strips[0].chain[0].bypass = true;
        let mut c = compiler.compile(&m, 48, 0, &slots, &HashMap::new());
        assert_eq!(c.structure, structure);
        let out = run(&mut c, &inputs, 4);
        assert!(out.0[&3][0]
            .iter()
            .all(|v| (v - (0.5 * h + 0.1)).abs() < 1e-6));
        assert!((out.0[&1][0][0] - 0.5 * 0.501_187_2).abs() < 1e-6);
        // An input that does not exist is refused.
        if let ProcKind::Insert { return_input, .. } = &mut m.strips[0].chain[0].kind {
            *return_input = Some(3);
        }
        assert!(m.validate(2, 48).is_err());
    }

    #[test]
    fn named_down_mixes_for_the_mix_and_a_bus() {
        use crate::mix::downmix::{DownmixSet, Matrix, Rules};
        let mut m = Mix::fresh();
        m.strips.push(strip("film", Format::Surround51, 1));
        m.buses.push(bus("main", Format::Stereo));
        m.buses.push(bus("own", Format::Stereo));
        m.buses.push(bus("wide", Format::Surround71));
        for b in ["main", "own", "wide"] {
            m.sends.push(send("film", b, Tap::PostFader));
            m.outputs.push(Output {
                signal: b.into(),
                format: None,
                commit_samples: None,
                tap: None,
            });
        }
        let mut side = DownmixSet {
            id: "side".into(),
            name: "Side".into(),
            rules: Rules::SurroundToSide,
            ..DownmixSet::reference()
        };
        let mut g = crate::mix::downmix::matrix_db(&side, Format::Surround51, Format::Stereo);
        g[0][2] = Db(0.0); // C fully into L
        side.matrices.push(Matrix {
            from: Format::Surround51,
            to: Format::Stereo,
            gains_db: g,
        });
        m.settings.downmixes.push(side);
        m.buses[1].downmix_set = Some("side".into());
        m.buses[2].downmix_set = Some("side".into());
        assert_eq!(m.validate(1, 48), Ok(()));
        let slots = HashMap::from([
            ("main".to_string(), 0),
            ("own".to_string(), 1),
            ("wide".to_string(), 2),
        ]);
        let mut c = Compiler::default().compile(&m, 48, 0, &slots, &HashMap::new());
        let out = run(&mut c, &surround_inputs(), 1);
        let h = std::f32::consts::FRAC_1_SQRT_2;
        // main: the reference (C −3, Ls −6.02, LFE −3 into L and R).
        let want = 0.1 + 0.4 * h + 0.8 * h + 0.05 * 0.5;
        assert!((out.0[&0][0][0] - want).abs() < 1e-5, "{}", out.0[&0][0][0]);
        // own: C at 0 dB into L (edited).
        let want = 0.1 + 0.4 + 0.8 * h + 0.05 * 0.5;
        assert!((out.0[&1][0][0] - want).abs() < 1e-5, "{}", out.0[&1][0][0]);
        // wide: the 5.1 surrounds to the sides of 7.1.
        assert_eq!(out.0[&2][4][0], 0.05);
        assert_eq!(out.0[&2][6][0], 0.0);
        // An unknown set is refused.
        m.buses[1].downmix_set = Some("nope".into());
        assert!(m.validate(1, 48).is_err());
    }

    fn direct_out(format: Option<Format>, downmix_set: Option<&str>, pre_trim: bool) -> ProcKind {
        ProcKind::DirectOut {
            format,
            commit_samples: None,
            downmix_set: downmix_set.map(str::to_string),
            pre_trim,
        }
    }

    /// C4, C5 (1.7.0): a direct out's own path runs only for it; one before the
    /// trim reads the patched input.
    #[test]
    fn a_direct_out_has_its_own_path_and_can_read_before_the_trim() {
        let mut m = mix();
        m.strips[0].trim_db = -6.0206;
        let mut osc = node("osc", tone());
        osc.branch = Some("out".into());
        m.strips[0].chain = vec![
            node("out", direct_out(None, None, false)),
            osc,
            node("out-2", direct_out(None, None, true)),
        ];
        assert_eq!(m.validate(2, 48), Ok(()));
        let slots = HashMap::from([
            ("main".to_string(), 3),
            ("vox".to_string(), 1),
            ("vox/out-2".to_string(), 2),
        ]);
        let mut c = Compiler::default().compile(&m, 48, 0, &slots, &HashMap::new());
        let out = run(&mut c, &Inputs(vec![vec![vec![0.5; 48]], vec![]]), 1);
        // The oscillator on the path of `out` replaces its signal only.
        assert!(out.0[&1][0].iter().any(|v| (v - 0.25).abs() > 1e-3));
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert!(
            (out.0[&3][0][0] - 0.25 * h).abs() < 1e-5,
            "the flow is untouched"
        );
        // Before the trim: the input as it comes.
        assert_eq!(out.0[&2][0][0], 0.5);
        // A node on a path is no tap and does not count for the named taps.
        assert!(m.check_tap("vox", &Tap::After("osc".into())).is_err());
        assert!(!m.taps("vox").contains(&Tap::After("osc".into())));
        // Only processing goes on a path, and only on a direct out's.
        let mut bad = m.clone();
        bad.strips[0].chain[1].branch = Some("nope".into());
        assert!(bad.validate(2, 48).is_err());
        let mut bad = m.clone();
        bad.strips[0].chain.push(Proc {
            branch: Some("out".into()),
            ..node("fader", ProcKind::Fader {})
        });
        assert!(bad.validate(2, 48).is_err());
        // Deleting the direct out deletes its path.
        let mut gone = m.clone();
        crate::mix::chain::remove(&mut gone.strips[0].chain, "out");
        assert_eq!(gone.strips[0].chain.len(), 1);
    }

    /// C3 (1.7.0): a direct out narrower than its strip takes its own preset, or
    /// the mix's default; one wider is refused where it is set.
    #[test]
    fn a_direct_out_down_mixes_with_its_preset() {
        use crate::mix::downmix::DownmixSet;
        let mut m = Mix::fresh();
        m.strips.push(strip("film", Format::Surround51, 1));
        let mut own = DownmixSet {
            id: "own".into(),
            name: "Own".into(),
            ..DownmixSet::reference()
        };
        let mut g = crate::mix::downmix::matrix_db(&own, Format::Surround51, Format::Stereo);
        g[0][2] = Db(0.0); // C fully into L
        own.matrices.push(crate::mix::downmix::Matrix {
            from: Format::Surround51,
            to: Format::Stereo,
            gains_db: g,
        });
        m.settings.downmixes.push(own);
        m.strips[0].chain = vec![
            node("out", direct_out(Some(Format::Stereo), None, false)),
            node(
                "out-2",
                direct_out(Some(Format::Stereo), Some("own"), false),
            ),
        ];
        assert_eq!(m.validate(1, 48), Ok(()));
        let slots = HashMap::from([("film".to_string(), 0), ("film/out-2".to_string(), 1)]);
        let mut c = Compiler::default().compile(&m, 48, 0, &slots, &HashMap::new());
        let out = run(&mut c, &surround_inputs(), 1);
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let reference = 0.1 + 0.4 * h + 0.8 * h + 0.05 * 0.5;
        assert!(
            (out.0[&0][0][0] - reference).abs() < 1e-5,
            "{}",
            out.0[&0][0][0]
        );
        let edited = 0.1 + 0.4 + 0.8 * h + 0.05 * 0.5;
        assert!(
            (out.0[&1][0][0] - edited).abs() < 1e-5,
            "{}",
            out.0[&1][0][0]
        );
        assert!(direct_out(Some(Format::Surround71), None, false)
            .too_wide(Format::Surround51)
            .is_some());
        assert!(direct_out(Some(Format::Mono), None, false)
            .too_wide(Format::Surround51)
            .is_none());
        m.strips[0].chain[1] = node("out-2", direct_out(None, Some("nope"), false));
        assert!(m.validate(1, 48).is_err(), "an unknown preset");
    }

    /// C7 (1.7.0): the meter reads at its tap; one whose point is gone reads at
    /// the default again; a change of it rebuilds the plan.
    #[test]
    fn the_meter_reads_at_its_tap() {
        #[derive(Default)]
        struct Seen(HashMap<usize, f32>);
        impl OutputSink for Seen {
            fn write(&mut self, _: usize, _: usize, _: usize, _: &[f32]) {}
            fn meter(&mut self, _: u32, slot: usize, chans: &[&[f32]]) {
                self.0.insert(slot, chans[0][0]);
            }
        }
        let mut m = mix();
        m.strips[0].trim_db = -6.0206;
        m.strips[0].fader_db = Db(-6.0206);
        let inputs = Inputs(vec![
            vec![vec![0.5; 48]],
            vec![vec![0.1; 48], vec![0.2; 48]],
        ]);
        let play = |m: &Mix| {
            let mut c = compile(&mut Compiler::default(), m, 48);
            let mut seen = Seen::default();
            c.plan.process(0, &inputs, &mut seen);
            let slot = c.meters.iter().find(|(id, ..)| id == "vox").unwrap().1 as usize;
            (seen.0[&slot], c.structure)
        };
        let (default, s0) = play(&m);
        assert!((default - 0.125).abs() < 1e-4, "{default}");
        m.strips[0].meter_tap = Some(Tap::Input);
        assert_eq!(m.validate(2, 48), Ok(()));
        let (input, s1) = play(&m);
        assert_eq!(input, 0.5);
        assert_ne!(s0, s1);
        m.strips[0].meter_tap = Some(Tap::PreFader);
        assert!((play(&m).0 - 0.25).abs() < 1e-4);
        // Not the strip's width: refused.
        m.strips[0].meter_tap = Some(Tap::PostPan);
        assert!(m.validate(2, 48).is_err());
        // A node that is gone: back to the default.
        m.strips[0].meter_tap = Some(Tap::After("eq".into()));
        assert!(m.validate(2, 48).is_err());
        assert!(m.fit_meter_taps());
        assert_eq!(m.strips[0].meter_tap, None);
        m.buses[0].meter_tap = Some(Tap::PreFader);
        assert_eq!(m.validate(2, 48), Ok(()));
    }
}
