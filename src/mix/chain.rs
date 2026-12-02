//! Processing chains (§6): the nodes a strip or bus runs between its trim (or
//! sum) and its fader. Every node has an id unique within its signal, a `type`,
//! `bypass`, and the parameters of its type. Numeric parameters are smoothed by
//! the DSP thread; the others (band types, slopes, modes, look-ahead, delay time,
//! band count) define the node's structure, and changing them swaps the plan.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

use super::model::Tap;

/// Most nodes in one chain.
pub const MAX_NODES: usize = 32;
/// Most bands of a (dynamic) EQ (§6: up to 8).
pub const MAX_BANDS: usize = 8;
/// Longest delay node, in ms.
pub const MAX_DELAY_MS: f64 = 2000.0;
/// EQ band gain range, ± dB.
pub const EQ_GAIN_DB: f64 = 24.0;

/// A key (sidechain) source: another signal at one of its taps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub signal: String,
    pub tap: Tap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BandType {
    Bell,
    LowShelf,
    HighShelf,
    Notch,
    /// Butterworth high-pass of `slope_db_per_oct` (as the filter node; D4).
    HighPass,
    /// Butterworth low-pass of `slope_db_per_oct`.
    LowPass,
}

impl BandType {
    pub fn is_pass(self) -> bool {
        matches!(self, Self::HighPass | Self::LowPass)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EqBand {
    #[serde(rename = "type")]
    pub kind: BandType,
    pub freq_hz: f64,
    pub q: f64,
    #[serde(default)]
    pub gain_db: f64,
    /// High- and low-pass bands: 12, 24, 36 or 48 dB/oct (others: unused).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slope_db_per_oct: Option<u32>,
    /// Off (D2, 1.7.0): the band does nothing and keeps its values. Written
    /// only when off.
    #[serde(default = "on", skip_serializing_if = "is_on")]
    pub enabled: bool,
}

fn on() -> bool {
    true
}

fn is_on(v: &bool) -> bool {
    *v
}

impl EqBand {
    /// Biquad sections the band runs: a pass band's Butterworth order / 2, else 1.
    pub fn sections(&self) -> usize {
        if self.kind.is_pass() {
            self.slope_db_per_oct.unwrap_or(12) as usize / 12
        } else {
            1
        }
    }
}

/// The filter slopes (filter node, EQ pass bands).
pub const SLOPES: [u32; 4] = [12, 24, 36, 48];

/// How the M/S / width node reads or writes its two channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum StereoMode {
    /// Left and right.
    #[default]
    Lr,
    /// Mid on the first channel, side on the second.
    Ms,
}

/// Longest position of the surround panner, ± degrees.
pub const MAX_AZIMUTH_DEG: f64 = 180.0;
/// Highest position of the surround panner (straight up), degrees.
pub const MAX_ELEVATION_DEG: f64 = 90.0;
/// The surround panner's LFE level at or below this is off.
pub const LFE_OFF_DB: f64 = -100.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FilterMode {
    HighPass,
    LowPass,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DynamicBand {
    pub freq_hz: f64,
    pub q: f64,
    pub gain_db: f64,
    pub threshold_db: f64,
    pub ratio: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    /// Off (D2, 1.7.0), as [`EqBand::enabled`].
    #[serde(default = "on", skip_serializing_if = "is_on")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Detector {
    Peak,
    Rms,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DeEsserMode {
    SplitBand,
    WideBand,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MultibandBand {
    pub threshold_db: f64,
    pub ratio: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    pub makeup_db: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DelayUnit {
    Samples,
    Ms,
    Frames,
}

/// What an oscillator plays (§10.2 line-up).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Waveform {
    Sine,
    /// The stereo ident of EBU R 49: the tone on every channel, the first (left)
    /// one interrupted for 0.25 s every 3 s.
    EbuIdent,
    /// The tone during the first 20 ms of every TAI second, on every channel:
    /// a signal with a known media time, for measuring the preview latency.
    SecondPulse,
    /// White noise, independent on every channel, at `level_dbfs` RMS.
    White,
    /// Pink noise (−3 dB per octave), independent on every channel, at
    /// `level_dbfs` RMS.
    Pink,
    /// A logarithmic sweep from `freq_hz` to `sweep_to_hz` in `sweep_s`, again and
    /// again, on every channel.
    Sweep,
}

fn sweep_to() -> f64 {
    20_000.0
}

fn sweep_time() -> f64 {
    10.0
}

/// A node's type and parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", deny_unknown_fields)]
pub enum ProcKind {
    /// Parametric EQ, up to 8 bands.
    Eq { bands: Vec<EqBand> },
    /// Butterworth high- or low-pass, 12–48 dB/oct.
    Filter {
        mode: FilterMode,
        freq_hz: f64,
        slope_db_per_oct: u32,
    },
    /// Bells whose gain follows a per-band compressor on the band's level.
    DynamicEq { bands: Vec<DynamicBand> },
    /// Feed-forward compressor with soft knee, sidechain filter and key.
    Compressor {
        threshold_db: f64,
        ratio: f64,
        knee_db: f64,
        attack_ms: f64,
        release_ms: f64,
        makeup_db: f64,
        detector: Detector,
        #[serde(default)]
        sidechain_hpf_hz: Option<f64>,
        #[serde(default)]
        key: Option<Key>,
    },
    /// Look-ahead peak limiter, optionally on true peak.
    Limiter {
        ceiling_db: f64,
        release_ms: f64,
        lookahead_ms: f64,
        true_peak: bool,
    },
    /// Downward expander.
    Expander {
        threshold_db: f64,
        ratio: f64,
        range_db: f64,
        attack_ms: f64,
        release_ms: f64,
    },
    /// Gate with hysteresis and hold.
    Gate {
        threshold_db: f64,
        hysteresis_db: f64,
        attack_ms: f64,
        hold_ms: f64,
        release_ms: f64,
        range_db: f64,
    },
    /// De-esser: split-band (reduces the band above `freq_hz`) or wide-band
    /// (reduces everything when the band above `freq_hz` is loud).
    DeEsser {
        mode: DeEsserMode,
        freq_hz: f64,
        threshold_db: f64,
        range_db: f64,
        attack_ms: f64,
        release_ms: f64,
        listen: bool,
    },
    /// Ducker keyed by another signal.
    Ducker {
        key: Key,
        threshold_db: f64,
        depth_db: f64,
        attack_ms: f64,
        hold_ms: f64,
        release_ms: f64,
    },
    /// Multiband compressor, 3–5 bands with Linkwitz-Riley crossovers.
    Multiband {
        crossovers_hz: Vec<f64>,
        bands: Vec<MultibandBand>,
    },
    /// A tone generator: replaces the signal (bypass: the input again). Sine,
    /// ident, pulse and sweep at `level_dbfs` peak, noise at `level_dbfs` RMS.
    Oscillator {
        waveform: Waveform,
        freq_hz: f64,
        level_dbfs: f64,
        #[serde(default = "sweep_to")]
        sweep_to_hz: f64,
        #[serde(default = "sweep_time")]
        sweep_s: f64,
    },
    /// Bass management of a monitor (§10.1), not a chain node: the channels
    /// other than `lfe` high-passed, their sum low-passed into `lfe` (Linkwitz-
    /// Riley 24 dB/oct at `crossover_hz`), the LFE input at `lfe_gain_db`.
    #[serde(skip)]
    BassManagement {
        crossover_hz: f64,
        lfe_gain_db: f64,
        lfe: usize,
    },
    /// Where the auto gain (auto-mix × ducking, §8) acts in the chain; without
    /// one it acts after the chain, before the fader. No parameters: the
    /// control engine sets its gain.
    Auto {},
    /// Where the fader stage (fader, audio-follows-video, mute) sits in the flow
    /// (C3, 1.6.0): the nodes after it run post-fader. Without one the fader
    /// follows the chain (as before 1.6). At most one per chain.
    Fader {},
    /// A direct out (C5, 1.6.0): publishes the strip at this point of its flow
    /// as an MXL flow and NMOS sender ([`output_key`]); the signal passes on
    /// unchanged. Several per strip. Strips only (a bus has its bus out).
    /// Since 1.7.0 (C3–C5) it is a tap with a path of its own: the nodes whose
    /// `branch` names it run on that path only, and it can read the strip
    /// before its trim (`pre_trim`).
    DirectOut {
        /// Layout of the flow; `null`: the strip's format. Not wider than the
        /// strip's (C3, checked where it is set); a narrower one is down-mixed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        format: Option<super::format::Format>,
        /// Samples per MXL commit; `null`: `MIXER_OUTPUT_COMMIT_SAMPLES`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        commit_samples: Option<u32>,
        /// The down-mix preset into a narrower `format` (C3, C8); `null`: the
        /// mix's default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        downmix_set: Option<String>,
        /// Read the strip before its trim and polarity (C5): its patched input.
        /// The block's place in the chain then does not matter.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pre_trim: bool,
    },
    /// An insert (C4, 1.6.0): the signal goes out as an MXL flow the mixer
    /// writes (the send, [`output_key`]) and comes back on an input (the
    /// return), which replaces it from here on. Levels out and in, metered both
    /// ways; bypass passes the dry signal (the send keeps running). No delay
    /// compensation: the return is mixed in when it arrives; its measured round
    /// trip is in the status.
    Insert {
        #[serde(default)]
        send_db: f64,
        #[serde(default)]
        return_db: f64,
        /// The input (1 …) that carries the return flow; `null`: none yet (the
        /// signal passes dry).
        #[serde(default)]
        return_input: Option<usize>,
        /// The return's first channel on that input (1 …).
        #[serde(default = "first_channel")]
        return_channel: usize,
        /// Samples per MXL commit of the send; `null`: `MIXER_OUTPUT_COMMIT_SAMPLES`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        commit_samples: Option<u32>,
    },
    /// Delay in samples, ms or frames (at `frame_rate`).
    Delay {
        time: f64,
        unit: DelayUnit,
        #[serde(default)]
        frame_rate: Option<f64>,
    },
    /// M/S / width (D3), stereo only: decodes an M/S input, scales the side
    /// signal by `width_pct` (0 mono, 100 unchanged, 200 double side), encodes an
    /// M/S output. A 2 × 2 matrix the DSP thread ramps per sample.
    Width {
        width_pct: f64,
        #[serde(default)]
        input: StereoMode,
        #[serde(default)]
        output: StereoMode,
    },
    /// Surround panner (D5) of a mono or stereo strip into `layout` (5.1, 7.1,
    /// 5.1.4 or 7.1.4): it replaces the strip's stereo panner, so its post-pan
    /// tap (and every send from there) has `layout`'s channels. Position (0°
    /// front centre, negative left, ±180° behind), height (0° in the bed, 90° in
    /// the top layer; height layouts only, A10), spread over all speakers,
    /// centre divergence into L and R, and the LFE send.
    SurroundPan {
        layout: super::format::Format,
        azimuth_deg: f64,
        /// Left out at 0, so a show without height loads in 1.4.3
        /// (`deny_unknown_fields`).
        #[serde(default, skip_serializing_if = "is_zero")]
        elevation_deg: f64,
        #[serde(default)]
        spread_pct: f64,
        #[serde(default)]
        divergence_pct: f64,
        #[serde(default = "lfe_off")]
        lfe_db: f64,
    },
    /// Leveler (B3), for buses (streams): rides the gain slowly so the short-term
    /// loudness (BS.1770 K-weighting, 3 s) meets `target_lufs`, at most
    /// `max_gain_db` up and `max_cut_db` down, moving at most `speed_db_per_s`.
    /// Below `gate_lufs` (pauses, silence) it holds the gain. With `limiter`, a
    /// 1 ms look-ahead peak limiter at `ceiling_db` follows as a safety stage.
    /// Inspired by the idea of master_me; an own implementation, no code taken.
    Leveler {
        target_lufs: f64,
        max_gain_db: f64,
        max_cut_db: f64,
        speed_db_per_s: f64,
        gate_lufs: f64,
        #[serde(default = "yes")]
        limiter: bool,
        #[serde(default = "leveler_ceiling")]
        ceiling_db: f64,
    },
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

fn lfe_off() -> f64 {
    LFE_OFF_DB
}

fn first_channel() -> usize {
    1
}

/// The id of the direct out that publishes as the strip itself (the pre-1.6
/// key, so its MXL flow and NMOS sender keep their ids).
pub const MAIN_DIRECT_OUT: &str = "out";

/// The output key (MXL flow, NMOS sender, `GET /api/v1/outputs`) of a direct out
/// or an insert send `node` of `signal`: the signal's own id for the direct out
/// `out`, else `<signal>/<node>`.
pub fn output_key(signal: &str, node: &str, kind: &ProcKind) -> String {
    if matches!(kind, ProcKind::DirectOut { .. }) && node == MAIN_DIRECT_OUT {
        signal.to_string()
    } else {
        format!("{signal}/{node}")
    }
}

fn yes() -> bool {
    true
}

fn leveler_ceiling() -> f64 {
    -1.0
}

/// Look-ahead of the leveler's safety limiter, in samples (1 ms).
pub const LEVELER_LOOKAHEAD: usize = 48;

/// One node of a chain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proc {
    pub id: String,
    #[serde(default)]
    pub bypass: bool,
    /// The direct out (C4, 1.7.0) whose own path this node runs on, in chain
    /// order after that direct out's tap; `None`: the signal's flow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(flatten)]
    pub kind: ProcKind,
}

/// Which named taps a node delimits (§5: pre/post-EQ, pre/post-dynamics).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Eq,
    Dynamics,
    Other,
}

fn range(what: &str, v: f64, lo: f64, hi: f64) -> Result<(), String> {
    if v.is_finite() && (lo..=hi).contains(&v) {
        Ok(())
    } else {
        Err(format!("{what} must be {lo} to {hi}, not {v}"))
    }
}

fn freq(v: f64) -> Result<(), String> {
    range("freq_hz", v, 10.0, 20_000.0)
}

fn times(attack: f64, release: f64) -> Result<(), String> {
    range("attack_ms", attack, 0.0, 1000.0)?;
    range("release_ms", release, 0.0, 10_000.0)
}

/// A commit size (the mix checks the block multiple).
fn commit(c: Option<u32>) -> Result<(), String> {
    match c {
        Some(c) if c == 0 || c > 48_000 => Err("commit_samples must be 1 to 48000".into()),
        _ => Ok(()),
    }
}

fn ratio(v: f64) -> Result<(), String> {
    range("ratio", v, 1.0, 1000.0)
}

fn threshold(v: f64) -> Result<(), String> {
    range("threshold_db", v, -100.0, 0.0)
}

impl ProcKind {
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Eq { .. } => "eq",
            Self::Filter { .. } => "filter",
            Self::DynamicEq { .. } => "dynamic-eq",
            Self::Compressor { .. } => "compressor",
            Self::Limiter { .. } => "limiter",
            Self::Expander { .. } => "expander",
            Self::Oscillator { .. } => "oscillator",
            Self::BassManagement { .. } => "bass-management",
            Self::Gate { .. } => "gate",
            Self::DeEsser { .. } => "de-esser",
            Self::Ducker { .. } => "ducker",
            Self::Multiband { .. } => "multiband",
            Self::Delay { .. } => "delay",
            Self::Auto {} => "auto",
            Self::Fader {} => "fader",
            Self::DirectOut { .. } => "direct-out",
            Self::Insert { .. } => "insert",
            Self::Width { .. } => "width",
            Self::SurroundPan { .. } => "surround-pan",
            Self::Leveler { .. } => "leveler",
        }
    }

    /// Whether the node can run on a signal of `format` (a strip's when
    /// `strip`). A node that cannot is kept, bypassed and flagged when the
    /// signal's format changes (C10), and passes the signal through.
    pub fn supports(&self, format: super::format::Format, strip: bool) -> Result<(), String> {
        use super::format::Format;
        match self {
            Self::Width { .. } if format != Format::Stereo => {
                Err("M/S / width needs a stereo signal".into())
            }
            Self::SurroundPan { .. } if !strip => {
                Err("the surround panner works on strips, not on buses".into())
            }
            Self::SurroundPan { .. } if !matches!(format, Format::Mono | Format::Stereo) => {
                Err("the surround panner pans a mono or stereo strip".into())
            }
            Self::BassManagement { .. } => Err("bass management is not a chain node".into()),
            Self::DirectOut { .. } if !strip => {
                Err("a direct out is on a strip (a bus has its bus out)".into())
            }
            _ => Ok(()),
        }
    }

    /// Why a direct out's layout is refused on a strip of `format` (C3,
    /// 1.7.0): it may not be wider (more channels); a narrower one is
    /// down-mixed. Checked where a layout is set (the API), so a show of 1.6
    /// with a wider one still loads and sounds as before.
    pub fn too_wide(&self, format: super::format::Format) -> Option<String> {
        match self {
            Self::DirectOut {
                format: Some(f), ..
            } if f.channels() > format.channels() => Some(format!(
                "a direct out is not wider than its strip: {} into {} (a narrower layout is down-mixed)",
                super::compile::format_name(format),
                super::compile::format_name(*f)
            )),
            _ => None,
        }
    }

    /// A block of the flow (fader, automixer, direct out, insert), not
    /// processing.
    pub fn is_flow(&self) -> bool {
        matches!(
            self,
            Self::Fader {} | Self::Auto {} | Self::DirectOut { .. } | Self::Insert { .. }
        )
    }

    /// A node the compiler runs as a gain matrix (no processor state).
    pub fn is_matrix(&self) -> bool {
        matches!(self, Self::Width { .. } | Self::SurroundPan { .. })
    }

    pub fn category(&self) -> Category {
        match self {
            Self::Eq { .. } | Self::Filter { .. } | Self::DynamicEq { .. } => Category::Eq,
            Self::Delay { .. }
            | Self::Oscillator { .. }
            | Self::BassManagement { .. }
            | Self::Auto {}
            | Self::Fader {}
            | Self::DirectOut { .. }
            | Self::Insert { .. }
            | Self::Width { .. }
            | Self::SurroundPan { .. } => Category::Other,
            _ => Category::Dynamics,
        }
    }

    /// Bands whose gain reduction is metered one by one (multiband, dynamic EQ).
    pub fn metered_bands(&self) -> usize {
        match self {
            Self::Multiband { bands, .. } => bands.len(),
            Self::DynamicEq { bands } => bands.len(),
            _ => 0,
        }
        .min(MAX_BANDS)
    }

    pub fn key(&self) -> Option<&Key> {
        match self {
            Self::Compressor { key, .. } => key.as_ref(),
            Self::Ducker { key, .. } => Some(key),
            _ => None,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Eq { bands } => {
                if bands.is_empty() || bands.len() > MAX_BANDS {
                    return Err(format!("an EQ has 1 to {MAX_BANDS} bands"));
                }
                for b in bands {
                    freq(b.freq_hz)?;
                    range("q", b.q, 0.1, 40.0)?;
                    range("gain_db", b.gain_db, -EQ_GAIN_DB, EQ_GAIN_DB)?;
                    match (b.kind.is_pass(), b.slope_db_per_oct) {
                        (true, Some(slope)) if SLOPES.contains(&slope) => {}
                        (true, _) => {
                            return Err(
                                "a high- or low-pass band needs slope_db_per_oct 12, 24, 36 or 48"
                                    .into(),
                            )
                        }
                        (false, Some(_)) => {
                            return Err(
                                "slope_db_per_oct is for high- and low-pass bands only".into()
                            )
                        }
                        (false, None) => {}
                    }
                }
            }
            Self::Filter {
                freq_hz,
                slope_db_per_oct,
                ..
            } => {
                freq(*freq_hz)?;
                if !SLOPES.contains(slope_db_per_oct) {
                    return Err("slope_db_per_oct must be 12, 24, 36 or 48".into());
                }
            }
            Self::DynamicEq { bands } => {
                if bands.is_empty() || bands.len() > MAX_BANDS {
                    return Err(format!("a dynamic EQ has 1 to {MAX_BANDS} bands"));
                }
                for b in bands {
                    freq(b.freq_hz)?;
                    range("q", b.q, 0.1, 40.0)?;
                    range("gain_db", b.gain_db, -EQ_GAIN_DB, EQ_GAIN_DB)?;
                    threshold(b.threshold_db)?;
                    ratio(b.ratio)?;
                    times(b.attack_ms, b.release_ms)?;
                }
            }
            Self::Compressor {
                threshold_db,
                ratio: r,
                knee_db,
                attack_ms,
                release_ms,
                makeup_db,
                sidechain_hpf_hz,
                ..
            } => {
                threshold(*threshold_db)?;
                ratio(*r)?;
                range("knee_db", *knee_db, 0.0, 24.0)?;
                times(*attack_ms, *release_ms)?;
                range("makeup_db", *makeup_db, -24.0, 24.0)?;
                if let Some(f) = sidechain_hpf_hz {
                    freq(*f)?;
                }
            }
            Self::Limiter {
                ceiling_db,
                release_ms,
                lookahead_ms,
                ..
            } => {
                range("ceiling_db", *ceiling_db, -40.0, 0.0)?;
                range("release_ms", *release_ms, 1.0, 5000.0)?;
                range("lookahead_ms", *lookahead_ms, 0.1, 20.0)?;
            }
            Self::Expander {
                threshold_db,
                ratio: r,
                range_db,
                attack_ms,
                release_ms,
            } => {
                threshold(*threshold_db)?;
                ratio(*r)?;
                range("range_db", *range_db, 0.0, 100.0)?;
                times(*attack_ms, *release_ms)?;
            }
            Self::Gate {
                threshold_db,
                hysteresis_db,
                attack_ms,
                hold_ms,
                release_ms,
                range_db,
            } => {
                threshold(*threshold_db)?;
                range("hysteresis_db", *hysteresis_db, 0.0, 24.0)?;
                times(*attack_ms, *release_ms)?;
                range("hold_ms", *hold_ms, 0.0, 5000.0)?;
                range("range_db", *range_db, 0.0, 100.0)?;
            }
            Self::DeEsser {
                freq_hz,
                threshold_db,
                range_db,
                attack_ms,
                release_ms,
                ..
            } => {
                range("freq_hz", *freq_hz, 2000.0, 12_000.0)?;
                threshold(*threshold_db)?;
                range("range_db", *range_db, 0.0, 40.0)?;
                times(*attack_ms, *release_ms)?;
            }
            Self::Ducker {
                threshold_db,
                depth_db,
                attack_ms,
                hold_ms,
                release_ms,
                ..
            } => {
                threshold(*threshold_db)?;
                range("depth_db", *depth_db, 0.0, 100.0)?;
                times(*attack_ms, *release_ms)?;
                range("hold_ms", *hold_ms, 0.0, 5000.0)?;
            }
            Self::Multiband {
                crossovers_hz,
                bands,
            } => {
                if !(2..=4).contains(&crossovers_hz.len()) || bands.len() != crossovers_hz.len() + 1
                {
                    return Err("a multiband has 3 to 5 bands and one crossover fewer".into());
                }
                for w in crossovers_hz.windows(2) {
                    if w[1] <= w[0] {
                        return Err("crossovers_hz must rise".into());
                    }
                }
                for f in crossovers_hz {
                    range("crossovers_hz", *f, 20.0, 20_000.0)?;
                }
                for b in bands {
                    threshold(b.threshold_db)?;
                    ratio(b.ratio)?;
                    times(b.attack_ms, b.release_ms)?;
                    range("makeup_db", b.makeup_db, -24.0, 24.0)?;
                }
            }
            Self::BassManagement {
                crossover_hz,
                lfe_gain_db,
                ..
            } => {
                range("crossover_hz", *crossover_hz, 40.0, 250.0)?;
                range("lfe_gain_db", *lfe_gain_db, -20.0, 20.0)?;
            }
            Self::Oscillator {
                freq_hz,
                level_dbfs,
                sweep_to_hz,
                sweep_s,
                ..
            } => {
                freq(*freq_hz)?;
                freq(*sweep_to_hz)?;
                range("level_dbfs", *level_dbfs, -100.0, 0.0)?;
                range("sweep_s", *sweep_s, 0.1, 600.0)?;
            }
            Self::Delay {
                time,
                unit,
                frame_rate,
            } => {
                if *unit == DelayUnit::Frames {
                    range(
                        "frame_rate",
                        frame_rate.ok_or("frames need frame_rate")?,
                        1.0,
                        120.0,
                    )?;
                }
                if !time.is_finite() || *time < 0.0 {
                    return Err("time must be 0 or more".into());
                }
                let ms = self.delay_samples() as f64 / 48.0;
                if ms > MAX_DELAY_MS {
                    return Err(format!("a delay is at most {MAX_DELAY_MS} ms"));
                }
            }
            Self::Auto {} | Self::Fader {} => {}
            Self::DirectOut { commit_samples, .. } => commit(*commit_samples)?,
            Self::Insert {
                send_db,
                return_db,
                return_input,
                return_channel,
                commit_samples,
            } => {
                range("send_db", *send_db, -40.0, 20.0)?;
                range("return_db", *return_db, -40.0, 20.0)?;
                if *return_input == Some(0) {
                    return Err("return_input counts from 1".into());
                }
                if !(1..=64).contains(return_channel) {
                    return Err("return_channel must be 1 to 64".into());
                }
                commit(*commit_samples)?;
            }
            Self::Width { width_pct, .. } => range("width_pct", *width_pct, 0.0, 200.0)?,
            Self::SurroundPan {
                layout,
                azimuth_deg,
                elevation_deg,
                spread_pct,
                divergence_pct,
                lfe_db,
            } => {
                use super::format::Format;
                if !matches!(
                    layout,
                    Format::Surround51
                        | Format::Surround71
                        | Format::Surround514
                        | Format::Surround714
                ) {
                    return Err("a surround panner's layout is 5.1, 7.1, 5.1.4 or 7.1.4".into());
                }
                range("elevation_deg", *elevation_deg, 0.0, MAX_ELEVATION_DEG)?;
                range(
                    "azimuth_deg",
                    *azimuth_deg,
                    -MAX_AZIMUTH_DEG,
                    MAX_AZIMUTH_DEG,
                )?;
                range("spread_pct", *spread_pct, 0.0, 100.0)?;
                range("divergence_pct", *divergence_pct, 0.0, 100.0)?;
                range("lfe_db", *lfe_db, LFE_OFF_DB, 10.0)?;
            }
            Self::Leveler {
                target_lufs,
                max_gain_db,
                max_cut_db,
                speed_db_per_s,
                gate_lufs,
                ceiling_db,
                ..
            } => {
                range("target_lufs", *target_lufs, -40.0, -5.0)?;
                range("max_gain_db", *max_gain_db, 0.0, 30.0)?;
                range("max_cut_db", *max_cut_db, 0.0, 30.0)?;
                range("speed_db_per_s", *speed_db_per_s, 0.1, 20.0)?;
                range("gate_lufs", *gate_lufs, -90.0, -10.0)?;
                range("ceiling_db", *ceiling_db, -20.0, 0.0)?;
            }
        }
        Ok(())
    }

    /// A delay node's length in samples.
    pub fn delay_samples(&self) -> usize {
        match self {
            Self::Delay {
                time,
                unit,
                frame_rate,
            } => {
                let samples = match unit {
                    DelayUnit::Samples => *time,
                    DelayUnit::Ms => time * 48.0,
                    DelayUnit::Frames => time * 48_000.0 / frame_rate.unwrap_or(25.0),
                };
                samples.round().max(0.0) as usize
            }
            _ => 0,
        }
    }

    /// Latency the node adds (and delay compensation offsets), in samples. An
    /// explicit delay node is an operator's choice, not latency.
    pub fn latency(&self) -> usize {
        match self {
            Self::Limiter { lookahead_ms, .. } => (lookahead_ms * 48.0).round() as usize,
            Self::Leveler { limiter: true, .. } => LEVELER_LOOKAHEAD,
            _ => 0,
        }
    }

    /// The smoothed parameters, in a fixed order per type.
    pub fn values(&self) -> Vec<f32> {
        let v: Vec<f64> = match self {
            // Then each band on (1) or off (0), smoothed: switched without a click (D2).
            Self::Eq { bands } => bands
                .iter()
                .flat_map(|b| [b.freq_hz, b.q, b.gain_db])
                .chain(bands.iter().map(|b| f64::from(u8::from(b.enabled))))
                .collect(),
            Self::Filter { freq_hz, .. } => vec![*freq_hz],
            Self::DynamicEq { bands } => bands
                .iter()
                .flat_map(|b| {
                    [
                        b.freq_hz,
                        b.q,
                        b.gain_db,
                        b.threshold_db,
                        b.ratio,
                        b.attack_ms,
                        b.release_ms,
                    ]
                })
                .chain(bands.iter().map(|b| f64::from(u8::from(b.enabled))))
                .collect(),
            Self::Compressor {
                threshold_db,
                ratio,
                knee_db,
                attack_ms,
                release_ms,
                makeup_db,
                sidechain_hpf_hz,
                ..
            } => vec![
                *threshold_db,
                *ratio,
                *knee_db,
                *attack_ms,
                *release_ms,
                *makeup_db,
                sidechain_hpf_hz.unwrap_or(0.0),
            ],
            Self::Limiter {
                ceiling_db,
                release_ms,
                ..
            } => vec![*ceiling_db, *release_ms],
            Self::Expander {
                threshold_db,
                ratio,
                range_db,
                attack_ms,
                release_ms,
            } => vec![*threshold_db, *ratio, *range_db, *attack_ms, *release_ms],
            Self::Gate {
                threshold_db,
                hysteresis_db,
                attack_ms,
                hold_ms,
                release_ms,
                range_db,
            } => vec![
                *threshold_db,
                *hysteresis_db,
                *attack_ms,
                *hold_ms,
                *release_ms,
                *range_db,
            ],
            Self::DeEsser {
                freq_hz,
                threshold_db,
                range_db,
                attack_ms,
                release_ms,
                ..
            } => vec![*freq_hz, *threshold_db, *range_db, *attack_ms, *release_ms],
            Self::Ducker {
                threshold_db,
                depth_db,
                attack_ms,
                hold_ms,
                release_ms,
                ..
            } => vec![*threshold_db, *depth_db, *attack_ms, *hold_ms, *release_ms],
            Self::Multiband {
                crossovers_hz,
                bands,
            } => crossovers_hz
                .iter()
                .copied()
                .chain(bands.iter().flat_map(|b| {
                    [
                        b.threshold_db,
                        b.ratio,
                        b.attack_ms,
                        b.release_ms,
                        b.makeup_db,
                    ]
                }))
                .collect(),
            Self::Oscillator {
                freq_hz,
                level_dbfs,
                sweep_to_hz,
                sweep_s,
                ..
            } => vec![*freq_hz, *level_dbfs, *sweep_to_hz, *sweep_s],
            Self::BassManagement {
                crossover_hz,
                lfe_gain_db,
                ..
            } => vec![*crossover_hz, *lfe_gain_db],
            Self::Leveler {
                target_lufs,
                max_gain_db,
                max_cut_db,
                speed_db_per_s,
                gate_lufs,
                ceiling_db,
                ..
            } => vec![
                *target_lufs,
                *max_gain_db,
                *max_cut_db,
                *speed_db_per_s,
                *gate_lufs,
                *ceiling_db,
            ],
            // Matrix nodes: the compiler computes their matrix; the fader, direct
            // outs and inserts are gain steps of the compiler.
            Self::Delay { .. }
            | Self::Auto {}
            | Self::Fader {}
            | Self::DirectOut { .. }
            | Self::Insert { .. }
            | Self::Width { .. }
            | Self::SurroundPan { .. } => Vec::new(),
        };
        v.into_iter().map(|x| x as f32).collect()
    }

    /// A hash of everything that is not smoothed.
    pub fn signature(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.type_name().hash(&mut h);
        match self {
            Self::Eq { bands } => {
                for b in bands {
                    b.kind.hash(&mut h);
                    if b.kind.is_pass() {
                        b.slope_db_per_oct.hash(&mut h);
                    }
                }
            }
            Self::Filter {
                mode,
                slope_db_per_oct,
                ..
            } => (mode, slope_db_per_oct).hash(&mut h),
            Self::DynamicEq { bands } => bands.len().hash(&mut h),
            Self::Compressor {
                detector,
                sidechain_hpf_hz,
                key,
                ..
            } => {
                detector.hash(&mut h);
                sidechain_hpf_hz.is_some().hash(&mut h);
                key.as_ref()
                    .map(|k| (&k.signal, format!("{:?}", k.tap)))
                    .hash(&mut h);
            }
            Self::Limiter {
                lookahead_ms,
                true_peak,
                ..
            } => (self.latency(), lookahead_ms.to_bits(), true_peak).hash(&mut h),
            Self::DeEsser { mode, listen, .. } => (mode, listen).hash(&mut h),
            Self::Ducker { key, .. } => (&key.signal, format!("{:?}", key.tap)).hash(&mut h),
            Self::Multiband { bands, .. } => bands.len().hash(&mut h),
            Self::Delay { .. } => self.delay_samples().hash(&mut h),
            Self::Oscillator { waveform, .. } => waveform.hash(&mut h),
            Self::BassManagement { lfe, .. } => lfe.hash(&mut h),
            Self::Width { input, output, .. } => (input, output).hash(&mut h),
            Self::SurroundPan { layout, .. } => layout.hash(&mut h),
            Self::Leveler { limiter, .. } => limiter.hash(&mut h),
            Self::DirectOut {
                format,
                commit_samples,
                downmix_set,
                pre_trim,
            } => (format, commit_samples, downmix_set, pre_trim).hash(&mut h),
            Self::Insert {
                return_input,
                return_channel,
                commit_samples,
                ..
            } => (return_input, return_channel, commit_samples).hash(&mut h),
            Self::Expander { .. } | Self::Gate { .. } | Self::Auto {} | Self::Fader {} => {}
        }
        h.finish()
    }
}

impl Proc {
    /// Every value the DSP thread smooths: 0 = the wet share (bypass), then the
    /// type's parameters.
    pub fn values(&self) -> Vec<f32> {
        let mut v = vec![if self.bypass { 0.0 } else { 1.0 }];
        v.extend(self.kind.values());
        v
    }
}

/// Check a chain: ids, count, every node's parameters.
pub fn validate(chain: &[Proc]) -> Result<(), String> {
    if chain.len() > MAX_NODES {
        return Err(format!("a chain has at most {MAX_NODES} nodes"));
    }
    let mut ids = std::collections::BTreeSet::new();
    for p in chain {
        let ok = !p.id.is_empty()
            && p.id.len() <= 32
            && p.id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !ok {
            return Err(format!(
                "node id {:?} must be 1 to 32 characters a-z, 0-9 and '-'",
                p.id
            ));
        }
        if !ids.insert(p.id.as_str()) {
            return Err(format!("node id {} is used twice", p.id));
        }
        p.kind
            .validate()
            .map_err(|e| format!("node {}: {e}", p.id))?;
    }
    for p in chain {
        let Some(b) = &p.branch else { continue };
        let on = chain
            .iter()
            .any(|d| &d.id == b && matches!(d.kind, ProcKind::DirectOut { .. }));
        if !on {
            return Err(format!("node {}: branch {b} is no direct out here", p.id));
        }
        if p.kind.is_flow() {
            return Err(format!(
                "node {}: a {} cannot be on a direct out's path",
                p.id,
                p.kind.type_name()
            ));
        }
    }
    if chain.iter().filter(|p| p.kind == ProcKind::Auto {}).count() > 1 {
        return Err("a chain has at most one auto node".into());
    }
    if chain
        .iter()
        .filter(|p| p.kind == ProcKind::Fader {})
        .count()
        > 1
    {
        return Err("a chain has at most one fader".into());
    }
    let panners = chain
        .iter()
        .filter(|p| matches!(p.kind, ProcKind::SurroundPan { .. }))
        .count();
    if panners > 0 {
        return Err(
            "the surround panner is no processing node since 1.6.0: set the strip's surround pan (`surround`)"
                .into(),
        );
    }
    Ok(())
}

/// Remove node `id` from `chain`, with the nodes on its path when it is a
/// direct out (C4, 1.7.0).
pub fn remove(chain: &mut Vec<Proc>, id: &str) {
    chain.retain(|p| p.id != id && p.branch.as_deref() != Some(id));
}

/// A free node id `<type>-<n>` in `chain`.
/// The fader is `fader`; the first direct out `out` (the strip's own key),
/// the others `out-2`, `out-3` ….
pub fn next_id(chain: &[Proc], kind: &ProcKind) -> String {
    let free = |id: &str| chain.iter().all(|p| p.id != id);
    match kind {
        ProcKind::Fader {} if free("fader") => return "fader".into(),
        ProcKind::DirectOut { .. } => {
            return std::iter::once(MAIN_DIRECT_OUT.to_string())
                .chain((2..).map(|n| format!("{MAIN_DIRECT_OUT}-{n}")))
                .find(|id| free(id))
                .expect("unbounded")
        }
        _ => {}
    }
    (1..)
        .map(|n| format!("{}-{n}", kind.type_name()))
        .find(|id| chain.iter().all(|p| &p.id != id))
        .expect("unbounded")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_shape_and_validation() {
        let p: Proc = serde_json::from_str(
            r#"{"id": "eq-1", "type": "eq", "bands": [{"type": "bell", "freq_hz": 1000, "q": 1, "gain_db": 3}]}"#,
        )
        .unwrap();
        assert!(!p.bypass);
        assert_eq!(p.kind.type_name(), "eq");
        assert_eq!(validate(std::slice::from_ref(&p)), Ok(()));
        assert_eq!(
            p.values(),
            vec![1.0, 1000.0, 1.0, 3.0, 1.0],
            "wet, the band, its on (D2)"
        );
        let back = serde_json::to_value(&p).unwrap();
        assert_eq!(back["type"], "eq");
        assert_eq!(back["bands"][0]["type"], "bell");

        assert!(serde_json::from_str::<Proc>(
            r#"{"id": "x", "type": "eq", "bands": [], "extra": 1}"#
        )
        .is_err());
        let bad: Proc = serde_json::from_str(
            r#"{"id": "f", "type": "filter", "mode": "high-pass", "freq_hz": 80, "slope_db_per_oct": 18}"#,
        )
        .unwrap();
        assert!(validate(&[bad]).unwrap_err().contains("slope"));
        let de: Proc = serde_json::from_str(
            r#"{"id": "d", "type": "de-esser", "mode": "split-band", "freq_hz": 1500, "threshold_db": -30, "range_db": 6, "attack_ms": 1, "release_ms": 50, "listen": false}"#,
        )
        .unwrap();
        assert!(validate(&[de]).unwrap_err().contains("2000"));
    }

    #[test]
    fn structure_and_latency() {
        let lim = |look: f64, ceiling: f64| ProcKind::Limiter {
            ceiling_db: ceiling,
            release_ms: 50.0,
            lookahead_ms: look,
            true_peak: false,
        };
        assert_eq!(lim(1.5, -1.0).latency(), 72);
        assert_eq!(lim(1.5, -1.0).signature(), lim(1.5, -3.0).signature());
        assert_ne!(lim(1.5, -1.0).signature(), lim(2.0, -1.0).signature());
        let delay = ProcKind::Delay {
            time: 2.0,
            unit: DelayUnit::Frames,
            frame_rate: Some(25.0),
        };
        assert_eq!(delay.delay_samples(), 3840);
        assert_eq!(delay.latency(), 0);
        assert!(ProcKind::Delay {
            time: 3.0,
            unit: DelayUnit::Frames,
            frame_rate: None
        }
        .validate()
        .is_err());
        assert!(ProcKind::Delay {
            time: 2001.0,
            unit: DelayUnit::Ms,
            frame_rate: None
        }
        .validate()
        .is_err());
    }
}
