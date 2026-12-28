//! The web port (G7, G10): probes, metrics, status, settings, export/import and
//! the inputs API. The mix API is in [`crate::api`].

use std::fmt::Write as _;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::config::{Config, SETTINGS};
use crate::control::Control;
use crate::engine::{EngineCounters, BLOCK_BUCKETS_US};
use crate::inputs::{ExtraDelay, InputConfig};
use crate::mix::Mix;
use crate::timing;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The MXL commit the mixer is built against (the platform pin).
pub const MXL_REVISION: &str = "218ddaa0a08c12ffe75fc475ae65aa3d9eef16d7";

#[derive(Clone)]
pub struct App {
    pub config: Arc<Config>,
    pub node: mxl_nmos::Node,
    pub control: Arc<Mutex<Control>>,
    /// Serialises mix changes, which may wait for a fade between stage and swap.
    pub changes: Arc<tokio::sync::Mutex<()>>,
    pub tai_offset_s: i64,
    pub timing_trusted: bool,
    pub started: std::time::Instant,
    /// The built-in MediaMTX child (unused with a shared one).
    pub mediamtx: Arc<crate::preview::mediamtx::Child>,
    /// Remote-link peers (§13).
    pub link: Arc<tokio::sync::Mutex<crate::link::Peers>>,
    pub livez: Arc<Heartbeat>,
}

/// How long the DSP thread may stand still before `/livez` fails.
const DSP_STUCK: Duration = Duration::from_secs(10);

/// Whether the DSP thread works off blocks, for `/livez`. Takes no lock of the
/// control side: a slow control engine does not make the mixer look dead.
pub struct Heartbeat {
    counters: Arc<EngineCounters>,
    /// The blocks last seen, and since when.
    seen: Mutex<(u64, Instant)>,
}

impl Heartbeat {
    pub fn new(counters: Arc<EngineCounters>) -> Self {
        Self {
            counters,
            seen: Mutex::new((0, Instant::now())),
        }
    }

    /// How long the DSP thread has not moved, when that is too long. Not while it
    /// starts or stops.
    fn stuck(&self, now: Instant) -> Option<Duration> {
        let c = &self.counters;
        let must_run = c.running.load(Ordering::Relaxed) && !c.stop.load(Ordering::Relaxed);
        let blocks = c.blocks.load(Ordering::Relaxed);
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if !must_run || seen.0 != blocks {
            *seen = (blocks, now);
        }
        let still = now.duration_since(seen.1);
        (still >= DSP_STUCK).then_some(still)
    }
}

impl App {
    pub fn control(&self) -> std::sync::MutexGuard<'_, Control> {
        self.control.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Ready: the engine runs, the outputs existed and, with a registry, the
    /// node was registered at least once since the start. A registry lost later
    /// only shows as `nmos_registered: false`.
    fn ready(&self) -> (bool, Value) {
        let (engine, outputs) = {
            let control = self.control();
            let running = control.engine.counters.running.load(Ordering::Relaxed);
            (running, control.outputs_existed)
        };
        let was_registered = self.node.was_registered();
        let required = self.node.registration_required();
        let reason = not_ready(engine, outputs, required, was_registered);
        (
            reason.is_none(),
            json!({
                "ready": reason.is_none(),
                "reason": reason,
                "engine_running": engine,
                "nmos_registration_required": required,
                "nmos_registered": self.node.is_registered(),
                "timing_trusted": self.timing_trusted,
                "tai_utc_offset_s": self.tai_offset_s,
            }),
        )
    }
}

/// Why `/readyz` answers 503; `None` when ready.
fn not_ready(
    engine: bool,
    outputs: bool,
    registry: bool,
    was_registered: bool,
) -> Option<&'static str> {
    if !engine {
        Some("the DSP engine does not run")
    } else if !outputs {
        Some("not every output flow exists yet")
    } else if registry && !was_registered {
        Some("the NMOS node has not been registered since the start")
    } else {
        None
    }
}

pub fn router(app: App) -> Router {
    Router::new()
        .route("/", get(ui))
        .route("/api/v1/events", get(crate::events::events))
        .route("/livez", get(livez))
        .route("/readyz", get(readyz))
        .route("/metrics", get(metrics))
        .route("/api/v1/status", get(status))
        .route("/api/v1/config", get(config))
        .route("/api/v1/config/export", get(export))
        .route("/api/v1/config/import", post(import))
        .route("/api/v1/inputs", get(inputs))
        .route("/api/v1/inputs/{input}", get(input).patch(patch_input))
        .route("/api/v1/inputs/{input}/delay/confirm", post(confirm_delay))
        .merge(crate::api::routes())
        .merge(crate::console_api::routes())
        .merge(crate::show_api::routes())
        .merge(crate::room_api::routes())
        .merge(crate::preview_api::routes())
        .merge(crate::talkback_api::routes())
        .merge(crate::group_api::routes())
        .merge(crate::operations_api::routes())
        .merge(crate::auto_api::routes())
        .merge(crate::logic_api::routes())
        .merge(crate::widgets::routes())
        .merge(crate::link::routes())
        .merge(crate::vout_api::routes())
        .merge(crate::sources::routes())
        .layer(axum::middleware::from_fn_with_state(
            app.clone(),
            mix_revision,
        ))
        .with_state(app)
}

/// Every change answers with `x-mix-revision`, the mix revision after it: a client
/// keeps its own change over pushed mixes older than that (`web/src/store.js`).
async fn mix_revision(
    State(app): State<App>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let change = !matches!(
        *req.method(),
        axum::http::Method::GET | axum::http::Method::HEAD
    );
    let mut resp = next.run(req).await;
    if change {
        let revision = app.control().revision;
        resp.headers_mut()
            .insert("x-mix-revision", axum::http::HeaderValue::from(revision));
    }
    resp
}

/// The web UI: one self-contained page embedded at build time (`build.rs`).
pub const UI: &str = include_str!(env!("MIXER_UI_HTML"));

async fn ui() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        UI,
    )
        .into_response()
}

pub fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({"error": message.into()}))).into_response()
}

async fn livez(State(app): State<App>) -> Response {
    match app.livez.stuck(Instant::now()) {
        None => "ok\n".into_response(),
        Some(still) => {
            let why = format!("the DSP thread has not moved for {} s", still.as_secs());
            tracing::error!("/livez: {why}");
            (StatusCode::SERVICE_UNAVAILABLE, why + "\n").into_response()
        }
    }
}

async fn readyz(State(app): State<App>) -> Response {
    let (ready, details) = app.ready();
    let code = if ready {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (code, Json(details)).into_response()
}

async fn status(State(app): State<App>) -> Json<Value> {
    Json(status_json(&app))
}

/// `GET /api/v1/status`, also sent on the events WebSocket.
pub fn status_json(app: &App) -> Value {
    let (_, readiness) = app.ready();
    let control = app.control();
    let c = &control.engine.counters;
    let scheduling = control
        .engine
        .scheduling
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default();
    json!({
        "application": "mxl-audio-mixer",
        "version": VERSION,
        "label": app.config.nmos_label,
        "mxl_revision": MXL_REVISION,
        "uptime_s": app.started.elapsed().as_secs(),
        "readiness": readiness,
        "nmos": {
            "node_id": app.node.node_id(),
            "host": app.node.host().to_string(),
            "port": app.config.nmos_port,
            "registry": app.node.registration_required(),
            "registered": app.node.is_registered(),
        },
        "mxl": {
            "scan_path": app.config.scan_path.display().to_string(),
            "output_domain_dir": app.config.output_domain_dir.display().to_string(),
            "output_domain_id": app.config.output_domain_id,
        },
        "dsp": {
            "block_samples": app.config.block_samples,
            "read_offset_ms": f64::from(app.config.read_offset_samples) / 48.0,
            "scheduling": scheduling,
            "blocks": c.blocks.load(Ordering::Relaxed),
            "deadline_misses": c.deadline_misses.load(Ordering::Relaxed),
            "load_ratio": c.load_ratio(),
            "plan_swaps": c.plan_swaps.load(Ordering::Relaxed),
        },
        "inputs": control.inputs.status(),
        "mix": {
            "strips": control.mix.strips.len(),
            "buses": control.mix.buses.len(),
            "sends": control.mix.sends.len(),
        },
        "outputs": control.output_status(),
        "virtual_outputs": crate::vout_api::status(&control),
        "tally": {
            "enabled": app.config.tsl_enable,
            "state": control.tally_status(),
        },
        "solo": control.solo(),
        "load_warnings": control.load_warnings,
        "label_clashes": control.current_label_clashes(),
        "auto": {
            "vad_signals": control.auto.vads.len(),
            "speech": control.auto.vads.iter().filter(|(_, v)| v.state.speech_active).map(|(s, _)| s.clone()).collect::<Vec<_>>(),
            "automixes": control.mix.automixes.len(),
            "ducks": control.mix.ducks.len(),
            "autolevels": control.mix.autolevels.len(),
        },
        "link": {
            "role": match app.config.link_role {
                crate::config::LinkRole::Off => "off",
                crate::config::LinkRole::Master => "master",
                crate::config::LinkRole::Slave => "slave",
            },
            "up": control.link.up(),
            "seen": control.link.seen,
        },
        "talkback": {
            "talking": control.talking(),
            "listen_back": control.listen_back(),
            "browser_mics": control.talkers.slots().into_keys().collect::<Vec<_>>(),
        },
        "preview": {
            "mode": if app.config.preview_publish_url.is_none() { "own" } else { "shared" },
            "child_running": app.mediamtx.running.load(Ordering::Relaxed),
            "streams": control.streams.status(&control.stream_ids()).iter().filter(|s| s.state != "idle").count(),
        },
    })
}

async fn config(State(app): State<App>) -> Json<Value> {
    let settings: Vec<Value> = app
        .config
        .values
        .iter()
        .map(|(name, value, origin)| {
            let doc = SETTINGS.iter().find(|s| s.name == *name);
            json!({
                "key": name,
                "value": value,
                "source": origin,
                "default": doc.map(|d| d.default),
                "description": doc.map(|d| d.description),
            })
        })
        .collect();
    Json(json!({"settings": settings}))
}

/// The show file (G10). There are no secrets in it; settings are listed for the
/// record and are not applied on import (they come from the environment and file).
async fn export(State(app): State<App>) -> Json<Value> {
    let settings: serde_json::Map<String, Value> = app
        .config
        .values
        .iter()
        .map(|(name, value, _)| (name.to_string(), json!(value)))
        .collect();
    Json(json!({
        "format": "mxl-audio-mixer show",
        "version": 1,
        "application_version": VERSION,
        "settings": settings,
        "inputs": app.control().inputs.configs(),
        "mix": crate::mix::rollback::for_saving(&app.control().mix),
        "connections": app.node.connections(),
    }))
}

#[derive(Deserialize)]
struct ShowFile {
    version: u32,
    #[serde(default)]
    inputs: Vec<InputConfig>,
    #[serde(default)]
    mix: Option<Mix>,
    #[serde(default)]
    connections: Vec<mxl_nmos::SavedConnection>,
}

async fn import(State(app): State<App>, body: axum::body::Bytes) -> Response {
    // An export of 1.6 carries taps and outputs for 1.5.1 too: back to its own.
    let show: ShowFile =
        match serde_json::from_slice::<serde_json::Value>(&body).and_then(|mut v| {
            if v.get("mix").is_some_and(|m| !m.is_null()) {
                crate::mix::rollback::restore(&mut v["mix"]);
            }
            serde_json::from_value(v)
        }) {
            Ok(show) => show,
            Err(e) => return error(StatusCode::BAD_REQUEST, format!("not a show file: {e}")),
        };
    if show.version != 1 {
        return error(
            StatusCode::BAD_REQUEST,
            format!("show file version {} is not supported", show.version),
        );
    }
    let mut show = show;
    // An older version's show in this one's model (a 1.5 surround panner node
    // becomes the strip's surround pan); what changes is in the answer.
    let mut upgraded = Vec::new();
    if let Some(mix) = &mut show.mix {
        let (notes, log) = crate::mix::upgrade::upgrade(mix);
        for n in log.iter().chain(&notes) {
            tracing::info!("imported show: {n}");
        }
        upgraded = notes;
    }
    if let Some(mix) = &show.mix {
        let inputs = app.control().inputs.len();
        if let Err(e) = mix.validate(inputs, app.config.block_samples) {
            return error(StatusCode::BAD_REQUEST, format!("mix: {e}"));
        }
    }
    let result = {
        let mut control = app.control();
        let c = &mut *control;
        c.inputs.replace_configs(&mut c.engine, &show.inputs)
    };
    if let Err(e) = result {
        return error(StatusCode::BAD_REQUEST, e);
    }
    for input in &show.inputs {
        let _ = app.node.insert_receiver(crate::nmos::receiver(input));
    }
    let mut output_errors = Vec::new();
    if let Some(mix) = show.mix {
        {
            let control = app.control();
            if let Err(e) = control.history.record(&control.mix, None) {
                tracing::warn!("show history before import: {e}");
            }
        }
        match crate::api::apply(&app, crate::engine::FADE_SAMPLES, move |m| {
            *m = mix;
            Ok(())
        })
        .await
        {
            Ok(errors) => output_errors = errors,
            Err(r) => return *r,
        }
        app.control().flush_mix();
    }
    app.control().fit_senders(&mut show.connections, false);
    let failed = app.node.restore(show.connections).await;
    app.control().correct_senders();
    Json(json!({
        "imported": true,
        "rejected_connections": failed.iter().map(|(_, key, reason)| json!({"key": key, "reason": reason})).collect::<Vec<_>>(),
        "output_errors": output_errors,
        "upgraded": upgraded,
    }))
    .into_response()
}

fn input_index(app: &App, input: usize) -> Result<usize, Box<Response>> {
    let count = app.control().inputs.len();
    if input == 0 || input > count {
        Err(Box::new(error(
            StatusCode::NOT_FOUND,
            format!("input {input} does not exist (1 to {count})"),
        )))
    } else {
        Ok(input - 1)
    }
}

async fn inputs(State(app): State<App>) -> Json<Value> {
    Json(json!(app.control().inputs.status()))
}

async fn input(State(app): State<App>, Path(input): Path<usize>) -> Response {
    match input_index(&app, input) {
        Ok(i) => Json(json!(app.control().inputs.status()[i])).into_response(),
        Err(r) => *r,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InputPatch {
    label: Option<String>,
    extra_delay: Option<ExtraDelay>,
}

async fn patch_input(
    State(app): State<App>,
    Path(input): Path<usize>,
    body: axum::body::Bytes,
) -> Response {
    let i = match input_index(&app, input) {
        Ok(i) => i,
        Err(r) => return *r,
    };
    let patch: InputPatch = match serde_json::from_slice(&body) {
        Ok(p) => p,
        Err(e) => return error(StatusCode::BAD_REQUEST, e.to_string()),
    };
    let (old, result) = {
        let mut control = app.control();
        let c = &mut *control;
        let old = c.inputs.configs()[i].label.clone();
        let result = c
            .inputs
            .update(&mut c.engine, i, patch.label, patch.extra_delay);
        (old, result)
    };
    match result {
        Ok(config) => {
            if config.label != old {
                let clash = format!("of input {} ", config.input);
                let clashes = app.control().current_label_clashes();
                for c in clashes.iter().filter(|c| c.contains(&clash)) {
                    tracing::warn!("{c}: the designer cannot tell them apart; rename one");
                }
            }
            let _ = app.node.insert_receiver(crate::nmos::receiver(&config));
            // C2: strips of this input still named after its old alias take the new one.
            // (Not when it is cleared: the strips keep their names.)
            let default = crate::inputs::InputConfig::default_for(i).label;
            if config.label != old && config.label != default {
                let renamed = crate::api::apply(&app, 0, |m| {
                    m.inherit_input_label(config.input, &old, &config.label);
                    Ok(())
                })
                .await;
                if let Err(r) = renamed {
                    tracing::warn!(
                        input = config.input,
                        "renaming its strips failed ({})",
                        r.status()
                    );
                }
            }
            Json(json!(app.control().inputs.status()[i])).into_response()
        }
        Err(e) => error(StatusCode::BAD_REQUEST, e),
    }
}

async fn confirm_delay(State(app): State<App>, Path(input): Path<usize>) -> Response {
    let i = match input_index(&app, input) {
        Ok(i) => i,
        Err(r) => return *r,
    };
    let result = {
        let mut control = app.control();
        let c = &mut *control;
        c.inputs.confirm_delay(&mut c.engine, i)
    };
    match result {
        Ok(()) => Json(json!(app.control().inputs.status()[i])).into_response(),
        Err(e) => error(StatusCode::CONFLICT, e),
    }
}

/// Prometheus text, prefix `mxl_audio_mixer_` (G7, §15).
async fn metrics(State(app): State<App>) -> Response {
    let link_lines = {
        let peers = app.link.lock().await;
        crate::link::metrics(&peers)
    };
    let mut out = String::new();
    let p = "mxl_audio_mixer_";
    let mut metric = |name: &str, kind: &str, help: &str, lines: Vec<String>| {
        let _ = writeln!(out, "# HELP {p}{name} {help}\n# TYPE {p}{name} {kind}");
        for line in lines {
            let _ = writeln!(out, "{p}{name}{line}");
        }
    };
    let control = app.control();
    let inputs = &control.inputs;
    let c = inputs.counters();
    let period = app.config.block_period().as_secs_f64();
    let mut cumulative = 0u64;
    let mut lines = Vec::new();
    for (i, bound) in BLOCK_BUCKETS_US.iter().enumerate() {
        cumulative += c.block_time_buckets[i].load(Ordering::Relaxed);
        lines.push(format!(
            "_bucket{{le=\"{}\"}} {cumulative}",
            *bound as f64 / 1e6
        ));
    }
    cumulative += c.block_time_buckets[BLOCK_BUCKETS_US.len()].load(Ordering::Relaxed);
    lines.push(format!("_bucket{{le=\"+Inf\"}} {cumulative}"));
    lines.push(format!(
        "_sum {}",
        c.block_time_sum_ns.load(Ordering::Relaxed) as f64 / 1e9
    ));
    lines.push(format!("_count {cumulative}"));
    metric(
        "dsp_block_seconds",
        "histogram",
        "Time the DSP thread spends on one block.",
        lines,
    );
    metric(
        "dsp_deadline_misses_total",
        "counter",
        "Blocks skipped (silence) because the DSP thread was more than 20 ms behind (once per block lost).",
        vec![format!(" {}", c.deadline_misses.load(Ordering::Relaxed))],
    );
    let mut cumulative = 0u64;
    let mut lines = Vec::new();
    for (i, bound) in BLOCK_BUCKETS_US.iter().enumerate() {
        cumulative += c.wake_late_buckets[i].load(Ordering::Relaxed);
        lines.push(format!(
            "_bucket{{le=\"{}\"}} {cumulative}",
            *bound as f64 / 1e6
        ));
    }
    cumulative += c.wake_late_buckets[BLOCK_BUCKETS_US.len()].load(Ordering::Relaxed);
    lines.push(format!("_bucket{{le=\"+Inf\"}} {cumulative}"));
    lines.push(format!(
        "_sum {}",
        c.wake_late_sum_ns.load(Ordering::Relaxed) as f64 / 1e9
    ));
    lines.push(format!("_count {cumulative}"));
    metric(
        "dsp_wake_late_seconds",
        "histogram",
        "How late the DSP thread woke after a block's deadline (the scheduler's part of a miss).",
        lines,
    );
    metric(
        "dsp_longest_stall_seconds",
        "gauge",
        "Longest stall of the DSP thread in the last 60 s: the larger of its late wake-up and the time of one block. 0: none of two blocks or more.",
        vec![format!(
            " {}",
            control.longest_stall.ns(std::time::Instant::now()) as f64 / 1e9
        )],
    );
    if let Some(t) = timing::thread_counters(c.dsp_tid.load(Ordering::Relaxed)) {
        metric(
            "dsp_thread_page_faults_total",
            "counter",
            "Page faults of the DSP thread; a major one waited for a page from disk.",
            vec![
                format!("{{kind=\"minor\"}} {}", t.minor_faults),
                format!("{{kind=\"major\"}} {}", t.major_faults),
            ],
        );
        metric(
            "dsp_thread_context_switches_total",
            "counter",
            "Context switches of the DSP thread; an involuntary one is a preemption.",
            vec![
                format!("{{kind=\"voluntary\"}} {}", t.voluntary_switches),
                format!("{{kind=\"involuntary\"}} {}", t.involuntary_switches),
            ],
        );
    }
    metric(
        "dsp_load_ratio",
        "gauge",
        &format!("Block time / block period ({period} s), last block."),
        vec![format!(" {}", c.load_ratio())],
    );
    metric(
        "dsp_realtime",
        "gauge",
        "1 when the DSP thread runs SCHED_FIFO (MIXER_RT_PRIORITY and an effective SYS_NICE).",
        vec![format!(" {}", u8::from(c.realtime.load(Ordering::Relaxed)))],
    );
    metric(
        "output_blocks_total",
        "counter",
        "Blocks written to MXL outputs (one per output and block).",
        vec![format!(" {}", c.output_blocks.load(Ordering::Relaxed))],
    );
    metric(
        "plan_swaps_total",
        "counter",
        "Execution plans swapped in by the DSP thread.",
        vec![format!(" {}", c.plan_swaps.load(Ordering::Relaxed))],
    );
    metric(
        "vad_active",
        "gauge",
        "Per analysed signal: 1 while its VAD detects speech.",
        control
            .auto
            .vads
            .iter()
            .map(|(s, v)| format!("{{signal=\"{s}\"}} {}", u8::from(v.state.speech_active)))
            .collect(),
    );
    metric(
        "meter_drops_total",
        "counter",
        "Metered blocks the meter thread did not get (its ring was full).",
        vec![format!(" {}", c.meter_drops.load(Ordering::Relaxed))],
    );
    metric(
        "vad_drops_total",
        "counter",
        "Tapped blocks the control engine did not get (the VAD ring was full).",
        vec![format!(" {}", c.vad_drops.load(Ordering::Relaxed))],
    );
    let streams = control.streams.status(&control.stream_ids());
    metric(
        "preview_state",
        "gauge",
        "Per stream: 0 idle, 1 connecting, 2 publishing.",
        streams
            .iter()
            .map(|s| {
                let v = match s.state {
                    "publishing" => 2,
                    "connecting" => 1,
                    _ => 0,
                };
                format!("{{path=\"{}\"}} {v}", s.path)
            })
            .collect(),
    );
    metric(
        "preview_readers",
        "gauge",
        "Per stream: readers on MediaMTX (with MEDIAMTX_API_URL).",
        streams
            .iter()
            .filter_map(|s| s.readers.map(|n| format!("{{path=\"{}\"}} {n}", s.path)))
            .collect(),
    );
    metric(
        "preview_child_restarts_total",
        "counter",
        "Restarts of the built-in MediaMTX.",
        vec![format!(
            " {}",
            app.mediamtx.restarts.load(Ordering::Relaxed)
        )],
    );
    metric(
        "tally_packets_total",
        "counter",
        "TSL UMD 5.0 packets received (UDP and TCP).",
        vec![format!(" {}", control.tally.packets)],
    );
    metric(
        "plan_compile_seconds",
        "gauge",
        "Duration of the last plan compile.",
        vec![format!(" {}", control.compile_seconds)],
    );
    metric(
        "signals",
        "gauge",
        "Signals of the mix (strips and buses).",
        vec![format!(" {}", control.signals())],
    );
    metric(
        "nodes",
        "gauge",
        "Steps of the running plan by type.",
        control
            .step_counts
            .iter()
            .map(|(kind, n)| format!("{{type=\"{kind}\"}} {n}"))
            .collect(),
    );
    metric(
        "virtual_output_routed",
        "gauge",
        "Per virtual output (MIXER_OUTPUT_FLOWS; output: its key or slot): 1 when a source feeds it, 0 while it is silent.",
        control
            .virtual_outputs
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let routed = control.mix.virtual_source(&v.id).is_some();
                format!(
                    "{{slot=\"{}\",output=\"{}\",label=\"{}\"}} {}",
                    i + 1,
                    v.id,
                    v.label.replace('\\', "\\\\").replace('"', "\\\""),
                    u8::from(routed)
                )
            })
            .collect(),
    );
    metric(
        "output_commit_lag_ms",
        "gauge",
        "TAI time of an output's last commit minus the time of its last sample.",
        control
            .outputs
            .status(&control.engine, &app.node)
            .iter()
            .map(|o| format!("{{output=\"{}\"}} {}", o.signal, o.commit_lag_ms))
            .collect(),
    );
    metric(
        "output_write_delay_ms",
        "gauge",
        "How far an output's head index can trail TAI now (it keeps its inputs' timestamps): the read offset its readers need at least.",
        control
            .outputs
            .status(&control.engine, &app.node)
            .iter()
            .map(|o| format!("{{output=\"{}\"}} {}", o.signal, o.write_delay_ms))
            .collect(),
    );
    metric(
        "sender_enabled",
        "gauge",
        "Per output (its sender): 0 while it is switched off by IS-05 (master_enable false) and writes no flow.",
        control
            .outputs
            .status(&control.engine, &app.node)
            .iter()
            .map(|o| format!("{{sender=\"{}\"}} {}", o.signal, u8::from(o.nmos_enabled)))
            .collect(),
    );
    // −∞ is not exported: a series without a value is absent.
    let finite = |db: crate::mix::model::Db| db.0.is_finite().then_some(db.0);
    let loudness = control.loudness.values(&control.mix.settings);
    let mut lines = Vec::new();
    for (signal, v) in &loudness {
        for (window, value) in [
            ("momentary", v.momentary_lufs),
            ("short-term", v.short_term_lufs),
            ("integrated", v.integrated_lufs),
        ] {
            if let Some(x) = finite(value) {
                lines.push(format!("{{signal=\"{signal}\",window=\"{window}\"}} {x}"));
            }
        }
    }
    metric(
        "loudness_lufs",
        "gauge",
        "Loudness (ITU-R BS.1770-4) of the measured signals by window.",
        lines,
    );
    let meters = control.meters.values();
    metric(
        "true_peak_dbtp",
        "gauge",
        "Largest true peak of a signal over its channels since the last meter update.",
        meters
            .iter()
            .filter_map(|(signal, m)| {
                let tp = m
                    .true_peak_dbtp
                    .iter()
                    .filter_map(|d| finite(*d))
                    .fold(f64::NEG_INFINITY, f64::max);
                tp.is_finite()
                    .then(|| format!("{{signal=\"{signal}\"}} {tp}"))
            })
            .collect(),
    );
    metric(
        "nmos_registered",
        "gauge",
        "1 while the NMOS node is registered with the registry (0 without a registry).",
        vec![format!(" {}", u8::from(app.node.is_registered()))],
    );
    metric(
        "build_info",
        "gauge",
        "Always 1; the labels are the version and the MXL commit.",
        vec![format!(
            "{{version=\"{VERSION}\",mxl_revision=\"{MXL_REVISION}\"}} 1"
        )],
    );
    metric(
        "timing_trusted",
        "gauge",
        "1 when CLOCK_TAI - CLOCK_REALTIME is the TAI-UTC offset (37 s).",
        vec![format!(" {}", u8::from(app.timing_trusted))],
    );

    let status = inputs.status();
    let per = |f: &dyn Fn(&crate::inputs::InputStatus) -> String| -> Vec<String> {
        status
            .iter()
            .map(|s| format!("{{input=\"{}\"}} {}", s.input, f(s)))
            .collect()
    };
    metric(
        "input_late_samples_total",
        "counter",
        "Samples the source had not written by the read (too early, or the wait timed out).",
        per(&|s| s.late_samples.to_string()),
    );
    metric(
        "input_overrun_samples_total",
        "counter",
        "Samples the ring had already overwritten (too late): the reader fell behind.",
        per(&|s| s.overrun_samples.to_string()),
    );
    metric(
        "input_missing_samples_total",
        "counter",
        "Samples replaced by silence after the input had started.",
        per(&|s| s.missing_samples.to_string()),
    );
    metric(
        "input_lag_ms",
        "gauge",
        "Arrival lag at the last read: the end of the block read minus the flow's head index.",
        per(&|s| s.lag_ms.to_string()),
    );
    let mut lag_lines = Vec::new();
    for s in &status {
        if let Some(lag) = s.arrival_lag_ms {
            for (q, v) in [("0.5", lag.p50), ("0.99", lag.p99), ("0.999", lag.p999)] {
                lag_lines.push(format!("{{input=\"{}\",quantile=\"{q}\"}} {v}", s.input));
            }
        }
    }
    metric(
        "input_arrival_lag_ms",
        "gauge",
        "Arrival lag over the sliding window, by quantile.",
        lag_lines,
    );
    metric(
        "input_effective_delay_ms",
        "gauge",
        "Read offset plus the input's extra delay.",
        per(&|s| s.effective_delay_ms.to_string()),
    );
    metric(
        "input_worst_lag_ms",
        "gauge",
        "Worst arrival lag of MIXER_INPUT_DELAY_WINDOW_S: what the automatic delay covers (with the margin).",
        status
            .iter()
            .filter_map(|s| Some(format!("{{input=\"{}\"}} {}", s.input, s.worst_lag_ms?)))
            .collect(),
    );
    metric(
        "input_delay_changes_total",
        "counter",
        "Automatic delay changes (each one a fade).",
        per(&|s| s.delay_changes.to_string()),
    );
    metric(
        "input_late_events_total",
        "counter",
        "Late events: 100 ms control ticks with a late block after one without (about the dropouts heard).",
        per(&|s| s.late_events.to_string()),
    );
    metric(
        "input_state",
        "gauge",
        "0 unrouted, 1 waiting, 2 running, 3 stalled.",
        per(&|s| (s.state as u8).to_string()),
    );
    metric(
        "input_reopens_total",
        "counter",
        "Times the input was opened again.",
        per(&|s| s.reopens.to_string()),
    );
    metric(
        "logic_ticks_total",
        "counter",
        "Logic ticks evaluated (100 Hz).",
        vec![format!(" {}", control.logic.ticks)],
    );
    metric(
        "logic_actions_total",
        "counter",
        "Logic actions run (not dry run), per graph.",
        control
            .logic
            .actions
            .iter()
            .map(|(g, n)| format!("{{graph=\"{g}\"}} {n}"))
            .collect(),
    );
    drop(control);
    metric(
        "process_cpu_seconds_total",
        "counter",
        "CPU time of the process.",
        vec![format!(" {}", timing::process_cpu_seconds())],
    );
    metric(
        "process_resident_memory_bytes",
        "gauge",
        "Resident memory of the process.",
        vec![format!(" {}", timing::process_resident_bytes())],
    );
    for (name, kind, help) in [
        (
            "remote_link_up",
            "gauge",
            "Remote link (§13): 1 while the peer is connected.",
        ),
        (
            "remote_link_rtt_ms",
            "gauge",
            "Remote link (§13): round-trip time to the peer.",
        ),
    ] {
        let lines: Vec<String> = link_lines
            .iter()
            .filter_map(|l| l.strip_prefix(name))
            .filter(|rest| rest.starts_with('{') || rest.starts_with(' '))
            .map(str::to_string)
            .collect();
        if !lines.is_empty() {
            metric(name, kind, help, lines);
        }
    }
    ([(header::CONTENT_TYPE, "text/plain; version=0.0.4")], out).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn livez_fails_only_when_the_dsp_thread_stands_still() {
        let counters = Arc::new(EngineCounters::new(1));
        let h = Heartbeat::new(counters.clone());
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        assert_eq!(h.stuck(at(60)), None, "not started yet");
        counters.running.store(true, Ordering::Relaxed);
        counters.blocks.store(5, Ordering::Relaxed);
        assert_eq!(
            h.stuck(at(100)),
            None,
            "moved since the last probe, long ago"
        );
        assert_eq!(h.stuck(at(109)), None);
        assert_eq!(h.stuck(at(110)), Some(Duration::from_secs(10)));
        counters.blocks.store(6, Ordering::Relaxed);
        assert_eq!(h.stuck(at(111)), None, "it moves again");
        counters.stop.store(true, Ordering::Relaxed);
        assert_eq!(h.stuck(at(200)), None, "stopping");
    }

    #[test]
    fn ready_once_registered_and_with_outputs() {
        assert_eq!(not_ready(true, true, false, false), None);
        assert_eq!(not_ready(true, true, true, true), None);
        assert!(not_ready(true, true, true, false).is_some_and(|r| r.contains("registered")));
        assert!(not_ready(true, false, true, true).is_some_and(|r| r.contains("output")));
        assert!(not_ready(false, true, false, false).is_some_and(|r| r.contains("engine")));
    }
}
