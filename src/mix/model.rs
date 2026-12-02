//! The mix (§5): strips, buses, sends and published outputs, as kept in the show
//! file. Parameters are addressed by signal id and field (§12.4), e.g.
//! `strips/vox-1/fader_db` or `sends/vox-1/main/gain_db`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::chain::{Category, Proc, ProcKind};
use super::format::{Downmix, Format, Laws, MonoSum, PanLaw};

/// Largest send gain (§5: −∞ … +10 dB).
pub const MAX_GAIN_DB: f64 = 10.0;
/// Largest fader (strips, buses, VCAs), and the most a fader and its VCAs add up to.
pub const MAX_FADER_DB: f64 = 15.0;
/// Trim range, ± dB.
pub const TRIM_RANGE_DB: f64 = 42.0;
/// Largest mic preamp gain (D6), dB.
pub const PREAMP_MAX_DB: f64 = 70.0;
/// Default parameter ramp (§2).
pub const DEFAULT_RAMP_MS: f64 = 10.0;
/// Longest parameter ramp accepted.
pub const MAX_RAMP_MS: f64 = 10_000.0;
/// Largest number of published outputs.
pub const MAX_OUTPUTS: usize = 128;

/// A gain in dB, or −∞ (`"-inf"` in JSON).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Db(pub f64);

impl Db {
    pub const MINUS_INF: Db = Db(f64::NEG_INFINITY);

    pub fn gain(self) -> f64 {
        if self.0 == f64::NEG_INFINITY {
            0.0
        } else {
            10f64.powf(self.0 / 20.0)
        }
    }
}

impl Serialize for Db {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.0 == f64::NEG_INFINITY {
            s.serialize_str("-inf")
        } else {
            s.serialize_f64(self.0)
        }
    }
}

impl<'de> Deserialize<'de> for Db {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Number(f64),
            Text(String),
        }
        match Raw::deserialize(d)? {
            Raw::Number(v) if v.is_finite() => Ok(Db(v)),
            Raw::Text(t) if t == "-inf" => Ok(Db::MINUS_INF),
            _ => Err(serde::de::Error::custom(
                "a gain is a number of dB or \"-inf\"",
            )),
        }
    }
}

/// Channel `channel` (from 1) of input `input` (from 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchPoint {
    pub input: usize,
    pub channel: usize,
}

/// A talkback mic (§10.2), configured or a browser's.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TalkbackPoint {
    pub talkback: String,
}

/// Channel `channel` (from 1) of a signal of the mix (D1, 1.6.0): a bus (its
/// bus out) or a strip (its direct out) at `tap`, default post-fader. Read in
/// the same block, no extra delay; a route that closes a loop is refused.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalPoint {
    pub signal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tap: Option<Tap>,
    pub channel: usize,
}

impl SignalPoint {
    /// The tap read: its own, or post-fader.
    pub fn tap(&self) -> Tap {
        self.tap.clone().unwrap_or(Tap::PostFader)
    }
}

/// Channel `channel` (from 1) of what feeds virtual output `output` (its key,
/// else its slot number as text; D1, 1.6.0): its source channel for channel (a
/// signal at its tap or an input), not the flow's re-mapped format. Without a
/// source the channel is silent; a monitor cannot feed a strip.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputPoint {
    pub output: String,
    pub channel: usize,
}

/// One strip channel's source: an input channel, a talkback mic, a signal of
/// the mix or a virtual output (D1).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Patch {
    Input(PatchPoint),
    Talkback(TalkbackPoint),
    Signal(SignalPoint),
    Output(OutputPoint),
}

impl From<PatchPoint> for Patch {
    fn from(p: PatchPoint) -> Self {
        Patch::Input(p)
    }
}

impl Patch {
    pub fn input(&self) -> Option<PatchPoint> {
        match self {
            Patch::Input(p) => Some(*p),
            _ => None,
        }
    }
}

/// An input strip: patch → trim and polarity → fader and mute → pan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Strip {
    pub id: String,
    pub name: String,
    pub format: Format,
    /// Per strip channel, the input channel or talkback mic it reads (`null`:
    /// unpatched).
    pub patch: Vec<Option<Patch>>,
    pub trim_db: f64,
    /// Per strip channel, `true` inverts the polarity.
    pub polarity: Vec<bool>,
    pub fader_db: Db,
    pub mute: bool,
    /// Mono: pan position; stereo: balance. −1 … +1. Wider formats: unused.
    pub pan: f64,
    /// Stereo width, 0 (mono) … 1 (unchanged) … 2. Other formats: unused.
    pub width: f64,
    /// Processing between the trim and the fader (§6).
    #[serde(default)]
    pub chain: Vec<Proc>,
    /// Measure loudness (§7) at the post-fader point.
    #[serde(default)]
    pub loudness: bool,
    /// Where the console's meter reads (C7, 1.7.0); `None`: after the fader,
    /// before the mute (A3). Left out of the JSON while unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meter_tap: Option<Tap>,
    /// The strip's colour on the console, `#rrggbb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    /// Snapshot recalls leave this signal alone (§12.5).
    #[serde(default)]
    pub recall_safe: bool,
    /// Solo-in-place never mutes this signal (§10.1).
    #[serde(default)]
    pub solo_safe: bool,
    /// Mute groups never mute this signal (§9 isolate).
    #[serde(default)]
    pub mute_safe: bool,
    /// The tally index (§10.3) this strip follows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tally_index: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub afv: Option<Afv>,
    /// The strip's surround panner (A6–A8): how its post-pan sends into a 5.1,
    /// 7.1, 5.1.4 or 7.1.4 bus are panned (a send's own `pan` comes first).
    /// Empty: none, every channel 1:1 (the up- or down-mix). Mono and stereo: one
    /// position for the whole strip; wider: one per channel, `null` keeps that
    /// channel 1:1. Left out of the JSON while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub surround: Vec<Option<SurroundPos>>,
    /// Per strip channel, its offsets from the strip's values (A13): the
    /// members of an unfolded strip. Empty: none. Left out of the JSON while
    /// empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<Member>,
    /// The members are moved one by one (A13); linked (the default), a change
    /// moves them all and keeps their offsets.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unlinked: bool,
    /// The mic preamp of its source (D6, 1.7.0): stored only, written when
    /// not the default.
    #[serde(default, skip_serializing_if = "Preamp::is_default")]
    pub preamp: Preamp,
    /// The B input set (B5, 1.7.0): per strip channel its source, as `patch`
    /// (the A set). Empty: none. Left out of the JSON while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patch_b: Vec<Option<Patch>>,
    /// The input set the strip reads (B5): `a` (`patch`, the default) or `b`
    /// (`patch_b`). Both are in the plan; a switch crossfades.
    #[serde(default, skip_serializing_if = "InputSet::is_a")]
    pub input_set: InputSet,
}

/// A strip's input set (B5, 1.7.0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InputSet {
    #[default]
    A,
    B,
}

impl InputSet {
    pub fn is_a(&self) -> bool {
        *self == InputSet::A
    }
}

/// A mic preamp's settings (D6, 1.7.0): stored and shown only. The mixer
/// neither applies them nor sends them anywhere (later they are mapped to
/// stageboxes, OSC / IS-12). The strip's own gain stays `trim_db`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preamp {
    /// 0 to [`PREAMP_MAX_DB`] in 1 dB steps.
    #[serde(default)]
    pub gain_db: f64,
    /// +48 V phantom power.
    #[serde(default)]
    pub phantom: bool,
}

impl Preamp {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// One position of a strip's surround panner (A6–A8), as the surround panner
/// node of 1.5 (D5): 0° front centre, negative left, ±180° behind; the height
/// (0° in the bed, 90° in the top layer; height buses only), the spread over all
/// speakers, the centre divergence into L and R, the LFE send.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurroundPos {
    pub azimuth_deg: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub elevation_deg: f64,
    #[serde(default)]
    pub spread_pct: f64,
    #[serde(default)]
    pub divergence_pct: f64,
    #[serde(default = "lfe_off")]
    pub lfe_db: f64,
    /// Into the LFE only (B2, 1.7.0): no main speaker, the LFE at `lfe_db`
    /// (at 0 dB while that is off).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lfe_only: bool,
}

impl SurroundPos {
    pub fn validate(&self) -> Result<(), String> {
        SendPan {
            azimuth_deg: self.azimuth_deg,
            spread_pct: self.spread_pct,
            divergence_pct: self.divergence_pct,
            lfe_db: self.lfe_db,
        }
        .validate()?;
        let e = self.elevation_deg;
        if e.is_finite() && (0.0..=super::chain::MAX_ELEVATION_DEG).contains(&e) {
            Ok(())
        } else {
            Err(format!(
                "pan elevation_deg must be 0 to {}, not {e}",
                super::chain::MAX_ELEVATION_DEG
            ))
        }
    }
}

/// One channel of an unfolded strip (A13): what it adds to the strip's fader
/// (−∞ silences it) and trim, and a mute of its own. The fader and trim it
/// gets are held to the strip's ranges.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Member {
    #[serde(default = "zero_db", skip_serializing_if = "is_zero_db")]
    pub fader_db: Db,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub trim_db: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mute: bool,
}

impl Default for Member {
    fn default() -> Self {
        Self {
            fader_db: Db(0.0),
            trim_db: 0.0,
            mute: false,
        }
    }
}

/// Largest member offset (A13), ± dB; the fader and trim it gives are held to
/// their ranges.
pub const MAX_MEMBER_OFFSET_DB: f64 = 100.0;

fn zero_db() -> Db {
    Db(0.0)
}

fn is_zero_db(d: &Db) -> bool {
    d.0 == 0.0
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// Audio-follows-video (§10.3): with `enabled`, the strip is open while its tally
/// index is on air (LH) and at `depth_db` otherwise, after its fader.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Afv {
    pub enabled: bool,
    pub depth_db: Db,
    pub fade_in_ms: f64,
    pub fade_out_ms: f64,
}

/// Longest AFV fade.
pub const MAX_AFV_FADE_MS: f64 = 10_000.0;

fn yes() -> bool {
    true
}

/// What a bus is for (D1, 1.7.0): a label for the operator and a desk.
/// Routing is the same for every type (any bus can feed any other, without a
/// loop). Only what was there before stays: a `subgroup` takes its sends
/// post-fader at 0 dB (C12), a mix-minus follows its `minus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BusType {
    #[default]
    Main,
    Subgroup,
    Aux,
    Matrix,
    Minus,
}

/// A summing bus: the sum of its sends → processing → fader and mute.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bus {
    pub id: String,
    pub name: String,
    pub format: Format,
    pub fader_db: Db,
    pub mute: bool,
    #[serde(default)]
    pub chain: Vec<Proc>,
    #[serde(default)]
    pub loudness: bool,
    /// Where the console's meter reads (C7, 1.7.0); `None`: the bus's output.
    /// Left out of the JSON while unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meter_tap: Option<Tap>,
    /// Delay compensation (§4.4): sends with less latency are delayed to the
    /// largest. Off for minimum-latency paths (talkback, IFB).
    #[serde(default = "yes")]
    pub compensate: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    #[serde(default)]
    pub recall_safe: bool,
    #[serde(default)]
    pub solo_safe: bool,
    #[serde(default)]
    pub mute_safe: bool,
    /// A mix-minus (§5, N-1): the bus also takes every send into `of`, as it is,
    /// except those from `without`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minus: Option<Minus>,
    /// A subgroup (C12): every send into it is taken post-fader (a strip's
    /// post-pan) at 0 dB, whatever the send says; its fader is the group level.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub subgroup: bool,
    /// Its type (D1, 1.7.0), see [`Bus::bus_type`]. `None` only until the mix
    /// is staged (a show of 1.6 or before, a new bus): then it follows
    /// `subgroup` and `minus`.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<BusType>,
    /// The down-mix of everything arriving here from a wider format (D2);
    /// `None`: the mix's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downmix: Option<Downmix>,
    /// Its own named down-mix (C8, 1.6.0); wins over `downmix`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downmix_set: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Minus {
    pub of: String,
    #[serde(default)]
    pub without: Vec<String>,
}

impl Strip {
    /// Channel `ch`'s offsets (A13): its member's, or none.
    pub fn member(&self, ch: usize) -> Member {
        self.members.get(ch).copied().unwrap_or_default()
    }

    /// The strip's trim on channel `ch` with its member's offset (A13), held to
    /// ±[`TRIM_RANGE_DB`].
    pub fn trim_of(&self, ch: usize) -> f64 {
        (self.trim_db + self.member(ch).trim_db).clamp(-TRIM_RANGE_DB, TRIM_RANGE_DB)
    }

    /// Fit the surround panner and the members to the strip's format after a
    /// format change: the members are resized, the panner kept where it still
    /// fits (mono and stereo, or as many channels), else removed.
    pub fn fit_to_format(&mut self) {
        let n = self.format.channels();
        if !self.members.is_empty() {
            self.members.resize(n, Member::default());
        }
        if n == 1 {
            self.members.clear();
            self.unlinked = false;
        }
        if self.surround.len() != surround_entries(self.format) {
            self.surround.clear();
        }
        if !self.patch_b.is_empty() {
            self.patch_b.resize(n, None);
        }
    }

    /// A strip with the defaults of §5: unpatched, 0 dB, unmuted, centred.
    pub fn new(id: &str, format: Format) -> Self {
        let n = format.channels();
        Self {
            id: id.to_string(),
            name: id.to_string(),
            format,
            patch: vec![None; n],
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
            preamp: Default::default(),
            patch_b: Vec::new(),
            input_set: InputSet::A,
        }
    }

    /// The patch of the input set the strip reads (B5).
    pub fn active_patch(&self) -> &[Option<Patch>] {
        match self.input_set {
            InputSet::B => &self.patch_b,
            InputSet::A => &self.patch,
        }
    }

    /// Every channel source of both input sets (B5): both are in the plan, so
    /// both count for the signal order and loops.
    pub fn patches(&self) -> impl Iterator<Item = &Option<Patch>> {
        self.patch.iter().chain(&self.patch_b)
    }
}

/// How many positions a strip of `format` has in its surround panner (A8): one
/// for mono and stereo (the whole strip), else one per channel.
pub fn surround_entries(format: Format) -> usize {
    match format {
        Format::Mono | Format::Stereo => 1,
        f => f.channels(),
    }
}

/// Whether a bus of `format` takes a surround panner (5.1, 7.1, 5.1.4, 7.1.4).
pub fn is_surround(format: Format) -> bool {
    matches!(
        format,
        Format::Surround51 | Format::Surround71 | Format::Surround514 | Format::Surround714
    )
}

impl Bus {
    /// A bus with the defaults of §5: 0 dB, unmuted, delay-compensated.
    pub fn new(id: &str, format: Format) -> Self {
        Self {
            id: id.to_string(),
            name: id.to_string(),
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

    /// Its type (D1): main until the mix is staged when none is set.
    pub fn bus_type(&self) -> BusType {
        self.kind.unwrap_or_default()
    }
}

/// Where a send or key taps its source (§5). Pre/post-EQ and pre/post-dynamics
/// are the input of the first and the output of the last node of that kind in the
/// chain (the chain's input when it has none). Buses have no `input` or
/// `post-pan`. `{"after": "<node id>"}` taps after any node.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Tap {
    Input,
    PreEq,
    PostEq,
    PreDynamics,
    PostDynamics,
    PreFader,
    PostFader,
    PostPan,
    After(String),
}

const TAP_NAMES: [(&str, Tap); 8] = [
    ("input", Tap::Input),
    ("pre-eq", Tap::PreEq),
    ("post-eq", Tap::PostEq),
    ("pre-dynamics", Tap::PreDynamics),
    ("post-dynamics", Tap::PostDynamics),
    ("pre-fader", Tap::PreFader),
    ("post-fader", Tap::PostFader),
    ("post-pan", Tap::PostPan),
];

impl Serialize for Tap {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Tap::After(id) => {
                use serde::ser::SerializeMap;
                let mut m = s.serialize_map(Some(1))?;
                m.serialize_entry("after", id)?;
                m.end()
            }
            named => {
                let name = TAP_NAMES
                    .iter()
                    .find(|(_, t)| t == named)
                    .map(|(n, _)| *n)
                    .unwrap_or_default();
                s.serialize_str(name)
            }
        }
    }
}

impl<'de> Deserialize<'de> for Tap {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Name(String),
            After { after: String },
        }
        match Raw::deserialize(d)? {
            Raw::Name(n) => TAP_NAMES
                .iter()
                .find(|(name, _)| *name == n)
                .map(|(_, t)| t.clone())
                .ok_or_else(|| serde::de::Error::custom(format!("unknown tap {n}"))),
            Raw::After { after } => Ok(Tap::After(after)),
        }
    }
}

/// A matrix point: signal `from` into bus `to`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Send {
    pub from: String,
    pub to: String,
    pub tap: Tap,
    pub gain_db: Db,
    pub mute: bool,
    /// Polarity inversion of the send.
    pub phase: bool,
    /// Read the source one block late: the explicit block delay that lets a
    /// routing loop close through this send (§4.4).
    #[serde(default)]
    pub block_delay: bool,
    /// The send's own surround panner (B6): a mono or stereo source into a
    /// bus of 5.1 or more is panned here instead of by the strip's panner (a
    /// post-pan send then reads the strip before its panner). Ignored for other
    /// sources and buses. Left out of the JSON while unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pan: Option<SendPan>,
}

/// A send's surround position (B6), as the surround panner node's (D5): 0°
/// front centre, negative left, ±180° behind; spread over all speakers, centre
/// divergence into L and R, the LFE send.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SendPan {
    pub azimuth_deg: f64,
    #[serde(default)]
    pub spread_pct: f64,
    #[serde(default)]
    pub divergence_pct: f64,
    #[serde(default = "lfe_off")]
    pub lfe_db: f64,
}

fn lfe_off() -> f64 {
    super::chain::LFE_OFF_DB
}

impl SendPan {
    pub fn validate(&self) -> Result<(), String> {
        let ok = |what: &str, v: f64, lo: f64, hi: f64| {
            if v.is_finite() && (lo..=hi).contains(&v) {
                Ok(())
            } else {
                Err(format!("pan {what} must be {lo} to {hi}, not {v}"))
            }
        };
        ok("azimuth_deg", self.azimuth_deg, -180.0, 180.0)?;
        ok("spread_pct", self.spread_pct, 0.0, 100.0)?;
        ok("divergence_pct", self.divergence_pct, 0.0, 100.0)?;
        ok("lfe_db", self.lfe_db, super::chain::LFE_OFF_DB, 10.0)
    }
}

/// A signal published as an MXL flow and an NMOS sender (§4.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    pub signal: String,
    /// Layout of the flow; `null`: the signal's format.
    #[serde(default)]
    pub format: Option<Format>,
    /// Samples per MXL commit; `null`: `MIXER_OUTPUT_COMMIT_SAMPLES`.
    #[serde(default)]
    pub commit_samples: Option<u32>,
    /// Where the output is taken (B4: a strip's direct out, a bus out); left
    /// out: post-fader. Left out of the JSON while unset (a 1.4 show loads).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tap: Option<Tap>,
}

impl Output {
    /// The tap the output reads: its own, or post-fader.
    pub fn tap(&self) -> Tap {
        self.tap.clone().unwrap_or(Tap::PostFader)
    }
}

/// An output a chain publishes (C4, C5).
#[derive(Debug, Clone, PartialEq)]
pub struct ChainOutput {
    /// The output key: `<signal>` for the direct out `out`, else `<signal>/<node>`.
    pub key: String,
    pub signal: String,
    pub node: String,
    /// An insert's send (else a direct out).
    pub insert: bool,
    pub format: Option<Format>,
    pub commit_samples: Option<u32>,
}

/// What feeds a virtual output (C7). In JSON exactly one of `signal`,
/// `monitor` or `input`, with `tap` only beside `signal` and `format` only
/// beside `input`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, try_from = "RawSource")]
pub enum OutputSource {
    /// A strip (its direct out) or a bus at `tap` (default: post-fader).
    Signal {
        signal: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tap: Option<Tap>,
    },
    /// A monitor of the control room: its `clean` feed (default) or its
    /// `speaker` feed.
    Monitor {
        monitor: String,
        #[serde(default, skip_serializing_if = "MonitorFeed::is_clean")]
        feed: MonitorFeed,
    },
    /// An input straight through, no strip. `format`: what the input carries
    /// (default: the output's format, channel for channel); another format is
    /// up- or down-mixed like a send.
    Input {
        input: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        format: Option<Format>,
    },
}

/// What a virtual output takes from a monitor (C6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MonitorFeed {
    /// The monitor's selected source in its format and down-mix: no solo,
    /// listen-back, talkback dim, check, level, dim, mute, bass management or
    /// delay.
    #[default]
    Clean,
    /// Exactly what the speakers get.
    Speaker,
}

impl MonitorFeed {
    pub fn is_clean(&self) -> bool {
        *self == Self::Clean
    }
}

/// Every field a source may have, checked by [`OutputSource`]'s `TryFrom`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSource {
    signal: Option<String>,
    tap: Option<Tap>,
    monitor: Option<String>,
    feed: Option<MonitorFeed>,
    input: Option<usize>,
    format: Option<Format>,
}

impl TryFrom<RawSource> for OutputSource {
    type Error = String;

    fn try_from(r: RawSource) -> Result<Self, String> {
        let no_feed = r.feed.is_none();
        match (r.signal, r.monitor, r.input) {
            (Some(signal), None, None) if r.format.is_none() && no_feed => {
                Ok(Self::Signal { signal, tap: r.tap })
            }
            (None, Some(monitor), None) if r.tap.is_none() && r.format.is_none() => {
                Ok(Self::Monitor {
                    monitor,
                    feed: r.feed.unwrap_or_default(),
                })
            }
            (None, None, Some(input)) if r.tap.is_none() && no_feed => Ok(Self::Input {
                input,
                format: r.format,
            }),
            _ => Err("a source has exactly one of signal (with tap), monitor (with feed) or input (with format)".into()),
        }
    }
}

/// The source of virtual output `output`: its configured `key`, else its slot
/// number (from 1) as text. An output without a route is silent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VirtualRoute {
    pub output: String,
    pub source: OutputSource,
}

/// Mix-wide laws and the loudness target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MixSettings {
    #[serde(default)]
    pub pan_law_db: PanLaw,
    #[serde(default)]
    pub mono_sum_db: MonoSum,
    /// EBU R 128 target (§7).
    #[serde(default = "default_target")]
    pub loudness_target_lufs: f64,
    /// Integrated loudness within ± this of the target is in tolerance.
    #[serde(default = "default_tolerance")]
    pub loudness_tolerance_lu: f64,
    /// The down-mix wherever a wider format meets a narrower one (D1): sends,
    /// monitors, solo, published layouts. A bus or monitor can override it.
    /// Left out of the JSON while it is the default, so an unchanged mix still
    /// loads in 1.3 (a rollback).
    #[serde(default, skip_serializing_if = "Downmix::is_default")]
    pub downmix: Downmix,
    /// Named down-mix settings (C8, 1.6.0), each a matrix for every pair of
    /// formats from the `downmix.json` reference.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub downmixes: Vec<super::downmix::DownmixSet>,
    /// The mix-wide one of them; `null`: the parametric `downmix` (a show of
    /// 1.5 and earlier). A new show starts with the reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downmix_set: Option<String>,
}

fn default_target() -> f64 {
    -23.0
}

fn default_tolerance() -> f64 {
    1.0
}

impl Default for MixSettings {
    fn default() -> Self {
        Self {
            pan_law_db: PanLaw::default(),
            mono_sum_db: MonoSum::default(),
            loudness_target_lufs: default_target(),
            loudness_tolerance_lu: default_tolerance(),
            downmix: Downmix::default(),
            downmixes: Vec::new(),
            downmix_set: None,
        }
    }
}

impl MixSettings {
    pub fn laws(&self) -> Laws {
        Laws {
            pan: self.pan_law_db,
            mono_sum: self.mono_sum_db,
            downmix: self.downmix,
            set: self.downmix_set(self.downmix_set.as_deref()),
        }
    }

    /// The named down-mix `id` (C8).
    pub fn downmix_set(
        &self,
        id: Option<&str>,
    ) -> Option<std::sync::Arc<super::downmix::DownmixSet>> {
        let id = id?;
        self.downmixes
            .iter()
            .find(|d| d.id == id)
            .map(|d| std::sync::Arc::new(d.clone()))
    }

    /// The laws into a target (bus or monitor) with its own named down-mix or
    /// parametric override, if any (D2, C8).
    pub fn laws_with(&self, base: &Laws, set: Option<&str>, downmix: Option<Downmix>) -> Laws {
        match self.downmix_set(set) {
            Some(s) => base.with_set(Some(s)),
            None => base.with_downmix(downmix),
        }
    }
}

/// The model version of a saved mix (1.6.0): 0 (left out) for a mix of 1.5 or
/// older, which [`super::upgrade`] brings to this one; a new mix has the
/// current one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Schema(pub u32);

impl Schema {
    /// The model of 1.6.0.
    pub const CURRENT: Schema = Schema(16);

    fn old() -> Self {
        Schema(0)
    }
}

impl Default for Schema {
    fn default() -> Self {
        Self::CURRENT
    }
}

/// The whole mix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Mix {
    /// The model version (1.6.0): absent in shows of 1.5 and older.
    #[serde(default = "Schema::old")]
    pub schema: Schema,
    #[serde(default)]
    pub settings: MixSettings,
    #[serde(default)]
    pub strips: Vec<Strip>,
    #[serde(default)]
    pub buses: Vec<Bus>,
    #[serde(default)]
    pub sends: Vec<Send>,
    #[serde(default)]
    pub outputs: Vec<Output>,
    /// What feeds the virtual outputs (C7); left out while empty (a rollback).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub virtual_outputs: Vec<VirtualRoute>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layouts: Vec<super::show::Layout>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snapshots: Vec<super::show::Snapshot>,
    #[serde(default)]
    pub control_room: super::room::ControlRoom,
    /// VCA (DCA) groups (§9).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vcas: Vec<super::vca::Vca>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mute_groups: Vec<super::vca::MuteGroup>,
    /// Voice activity detector settings (§8.1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vad: Vec<super::auto::VadSettings>,
    /// Gain-sharing auto-mixers (§8.3).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub automixes: Vec<super::auto::Automix>,
    /// Ducking by speech (§8.4).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ducks: Vec<super::auto::Duck>,
    /// Speech-aware loudness (§8.2).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub autolevels: Vec<super::auto::AutoLevel>,
    /// Logic graphs (§11).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub logic: Vec<super::logic::Graph>,
    /// Logic macros: sub-graphs used as blocks (§11.3).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub logic_macros: Vec<super::logic::Macro>,
}

/// What a signal id names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Strip,
    Bus,
}

impl Mix {
    pub fn kind(&self, id: &str) -> Option<Kind> {
        if self.strips.iter().any(|s| s.id == id) {
            Some(Kind::Strip)
        } else if self.buses.iter().any(|b| b.id == id) {
            Some(Kind::Bus)
        } else {
            None
        }
    }

    pub fn strip(&self, id: &str) -> Option<&Strip> {
        self.strips.iter().find(|s| s.id == id)
    }

    pub fn bus(&self, id: &str) -> Option<&Bus> {
        self.buses.iter().find(|b| b.id == id)
    }

    pub fn send(&self, from: &str, to: &str) -> Option<&Send> {
        self.sends.iter().find(|s| s.from == from && s.to == to)
    }

    pub fn output(&self, signal: &str) -> Option<&Output> {
        self.outputs.iter().find(|o| o.signal == signal)
    }

    /// The id of signal `id` as the mix holds it.
    fn signal_id(&self, id: &str) -> Option<&str> {
        self.strips
            .iter()
            .map(|s| s.id.as_str())
            .chain(self.buses.iter().map(|b| b.id.as_str()))
            .find(|x| *x == id)
    }

    /// A signal's name and format.
    pub fn signal(&self, id: &str) -> Option<(&str, Format)> {
        self.strip(id)
            .map(|s| (s.name.as_str(), s.format))
            .or_else(|| self.bus(id).map(|b| (b.name.as_str(), b.format)))
    }

    /// The width of `id` at `tap`: a mono strip is stereo after its panner.
    pub fn tap_format(&self, id: &str, tap: &Tap) -> Option<Format> {
        let (_, format) = self.signal(id)?;
        Some(match (self.kind(id)?, tap, format) {
            (Kind::Strip, Tap::PostPan, Format::Mono) => Format::Stereo,
            _ => format,
        })
    }

    /// What a send's own panner (B6) pans: the source's span tap (a strip's
    /// post-pan read before its stereo panner) and its format, mono or stereo,
    /// with the bus's surround bed (5.1 or 7.1); `None` when the send has no
    /// panner or it does not apply (a wider source, a bus narrower than 5.1).
    pub fn send_pan(&self, send: &Send) -> Option<(SendPan, Tap, Format, Format)> {
        let pan = send.pan?;
        let bed = match self.bus(&send.to)?.format {
            Format::Surround51 | Format::Surround514 => Format::Surround51,
            Format::Surround71 | Format::Surround714 => Format::Surround71,
            _ => return None,
        };
        let tap = match (self.strip(&send.from), &send.tap) {
            (Some(_), Tap::PostPan) => Tap::PostFader,
            _ => send.tap.clone(),
        };
        let from = self.tap_format(&send.from, &tap)?;
        matches!(from, Format::Mono | Format::Stereo).then_some((pan, tap, from, bed))
    }

    /// What the strip's surround panner (A6–A8) does to `send`: the tap it
    /// reads (post-fader: the strip before its L/R panner), the strip's format
    /// there and the matrix (row-major, the bus's channels × the strip's) into
    /// the bus. `None` when it does not apply: a send that is not post-pan, has
    /// a pan of its own that applies (B6: the strip is mono or stereo) or a
    /// block delay, a bus that is not 5.1, 7.1,
    /// 5.1.4 or 7.1.4, a strip without a surround panner. A channel without a
    /// position (and every LFE) maps 1:1 as without a panner.
    pub fn strip_surround(&self, send: &Send) -> Option<(Tap, Format, Vec<f32>)> {
        let s = self.strip(&send.from)?;
        let bus = self.bus(&send.to)?;
        if s.surround.is_empty()
            || send.tap != Tap::PostPan
            || self.send_pan(send).is_some()
            || send.block_delay
            || !is_surround(bus.format)
            || s.surround.len() != surround_entries(s.format)
        {
            return None;
        }
        let pan = |p: &SurroundPos, inputs| {
            if p.lfe_only {
                return super::spatial::lfe_only(bus.format, inputs, p.lfe_db);
            }
            super::spatial::surround_pan(
                bus.format,
                inputs,
                p.azimuth_deg,
                p.spread_pct,
                p.divergence_pct,
                p.lfe_db,
                p.elevation_deg,
            )
        };
        let m = match (s.format, s.surround[0]) {
            (Format::Mono | Format::Stereo, Some(p)) => pan(&p, s.format.channels()),
            (Format::Mono | Format::Stereo, None) => return None,
            (f, _) => {
                let cols = f.channels();
                let rows = bus.format.channels();
                let mut m = super::format::width_matrix(f, bus.format, &self.laws_into(&bus.id));
                for (c, p) in s.surround.iter().enumerate() {
                    let Some(p) = p.filter(|_| f.labels()[c] != "LFE") else {
                        continue;
                    };
                    for (r, g) in pan(&p, 1).into_iter().enumerate().take(rows) {
                        m[r * cols + c] = g;
                    }
                }
                m
            }
        };
        Some((Tap::PostFader, s.format, m))
    }

    /// The laws for what arrives at bus `to` (its down-mix override, D2).
    pub fn laws_into(&self, to: &str) -> Laws {
        let b = self.bus(to);
        self.settings.laws_with(
            &self.settings.laws(),
            b.and_then(|b| b.downmix_set.as_deref()),
            b.and_then(|b| b.downmix),
        )
    }

    /// A new show: empty, with the `downmix.json` reference as its down-mix (C8).
    pub fn fresh() -> Self {
        let mut m = Self::default();
        let set = super::downmix::DownmixSet::reference();
        m.settings.downmix_set = Some(set.id.clone());
        m.settings.downmixes.push(set);
        m
    }

    /// The nodes of `id`'s chain that cannot run on its format (C10): they pass
    /// the signal through. `(node id, why)`.
    pub fn chain_warnings(&self, id: &str) -> Vec<(String, String)> {
        let Some((_, format)) = self.signal(id) else {
            return Vec::new();
        };
        let strip = self.kind(id) == Some(Kind::Strip);
        self.chain(id)
            .unwrap_or_default()
            .iter()
            .filter_map(|p| {
                p.kind
                    .supports(format, strip)
                    .err()
                    .map(|e| (p.id.clone(), e))
            })
            .collect()
    }

    /// A signal's default tap for a new send: a strip's post-pan, a bus's post-fader.
    pub fn default_tap(&self, id: &str) -> Tap {
        match self.kind(id) {
            Some(Kind::Strip) => Tap::PostPan,
            _ => Tap::PostFader,
        }
    }

    /// A free id `<prefix>-<n>`.
    pub fn next_id(&self, prefix: &str) -> String {
        (1..)
            .map(|n| format!("{prefix}-{n}"))
            .find(|id| self.kind(id).is_none() && self.vca(id).is_none())
            .expect("unbounded")
    }

    /// Check everything the compiler and the API rely on. `inputs` is the number
    /// of inputs, `block` the block size.
    pub fn validate(&self, inputs: usize, block: u32) -> Result<(), String> {
        self.validate_except_logic(inputs, block)?;
        super::logic::validate(self)
    }

    /// [`Mix::validate`] without the logic graphs and macros, which the
    /// control side checks only when they or what they name change (D171).
    pub fn validate_except_logic(&self, inputs: usize, block: u32) -> Result<(), String> {
        let mut ids = BTreeSet::new();
        for id in self
            .strips
            .iter()
            .map(|s| &s.id)
            .chain(self.buses.iter().map(|b| &b.id))
        {
            check_id(id)?;
            if !ids.insert(id.as_str()) {
                return Err(format!("signal id {id} is used twice"));
            }
        }
        for (id, colour) in self
            .strips
            .iter()
            .map(|s| (&s.id, &s.colour))
            .chain(self.buses.iter().map(|b| (&b.id, &b.colour)))
            .chain(self.vcas.iter().map(|v| (&v.id, &v.colour)))
        {
            if let Some(c) = colour {
                let hex = c.strip_prefix('#').unwrap_or("");
                if hex.len() != 6 || !hex.chars().all(|x| x.is_ascii_hexdigit()) {
                    return Err(format!("{id}: colour {c:?} is not #rrggbb"));
                }
            }
        }
        super::show::validate(self)?;
        super::room::validate(self, inputs)?;
        super::vca::validate(self)?;
        super::auto::validate(self)?;
        for s in &self.strips {
            check_name(&s.name)?;
            if let Some(a) = &s.afv {
                if a.depth_db.0 > 0.0 {
                    return Err(format!("strip {}: afv depth_db must be -inf to 0", s.id));
                }
                for (what, ms) in [("fade_in_ms", a.fade_in_ms), ("fade_out_ms", a.fade_out_ms)] {
                    if !(0.0..=MAX_AFV_FADE_MS).contains(&ms) {
                        return Err(format!(
                            "strip {}: afv {what} must be 0 to {MAX_AFV_FADE_MS}",
                            s.id
                        ));
                    }
                }
            }
            let n = s.format.channels();
            if s.patch.len() != n || s.polarity.len() != n {
                return Err(format!(
                    "strip {}: patch and polarity need {n} entries for {}",
                    s.id,
                    serde_json::to_string(&s.format).unwrap_or_default()
                ));
            }
            if !s.patch_b.is_empty() && s.patch_b.len() != n {
                return Err(format!(
                    "strip {}: patch_b needs {n} entries (or none)",
                    s.id
                ));
            }
            if s.input_set == InputSet::B && s.patch_b.is_empty() {
                return Err(format!(
                    "strip {}: input_set b needs a B input set (patch_b)",
                    s.id
                ));
            }
            for p in s.patches().flatten() {
                let p = match p {
                    Patch::Input(p) => p,
                    Patch::Signal(p) => {
                        self.check_signal_point(&s.id, p)?;
                        continue;
                    }
                    Patch::Output(p) => {
                        self.check_output_point(&s.id, p)?;
                        continue;
                    }
                    Patch::Talkback(t) => {
                        let known = t.talkback.starts_with(super::talkback::BROWSER_PREFIX)
                            || self
                                .control_room
                                .talkback
                                .mics
                                .iter()
                                .any(|m| m.id == t.talkback);
                        if !known {
                            return Err(format!(
                                "strip {}: talkback mic {} does not exist",
                                s.id, t.talkback
                            ));
                        }
                        continue;
                    }
                };
                if p.input == 0 || p.input > inputs {
                    return Err(format!(
                        "strip {}: input {} does not exist (1 to {inputs})",
                        s.id, p.input
                    ));
                }
                if p.channel == 0 || p.channel > crate::engine::MAX_CHANNELS {
                    return Err(format!(
                        "strip {}: channel {} is not 1 to {}",
                        s.id,
                        p.channel,
                        crate::engine::MAX_CHANNELS
                    ));
                }
            }
            let g = s.preamp.gain_db;
            if !(0.0..=PREAMP_MAX_DB).contains(&g) || g.fract() != 0.0 {
                return Err(format!(
                    "strip {}: preamp gain_db must be a whole dB from 0 to {PREAMP_MAX_DB}",
                    s.id
                ));
            }
            if !(-TRIM_RANGE_DB..=TRIM_RANGE_DB).contains(&s.trim_db) {
                return Err(format!(
                    "strip {}: trim_db must be -{TRIM_RANGE_DB} to {TRIM_RANGE_DB}",
                    s.id
                ));
            }
            check_fader(&format!("strip {}: fader_db", s.id), s.fader_db)?;
            if !(-1.0..=1.0).contains(&s.pan) {
                return Err(format!("strip {}: pan must be -1 to 1", s.id));
            }
            if !(0.0..=2.0).contains(&s.width) {
                return Err(format!("strip {}: width must be 0 to 2", s.id));
            }
            if !s.surround.is_empty() {
                let want = surround_entries(s.format);
                if s.surround.len() != want {
                    return Err(format!(
                        "strip {}: surround needs {want} position{} for {}",
                        s.id,
                        if want == 1 { "" } else { "s" },
                        serde_json::to_string(&s.format).unwrap_or_default()
                    ));
                }
                if want == 1 && s.surround[0].is_none() {
                    return Err(format!(
                        "strip {}: a mono or stereo strip's surround position cannot be null",
                        s.id
                    ));
                }
                for p in s.surround.iter().flatten() {
                    p.validate()
                        .map_err(|e| format!("strip {}: surround {e}", s.id))?;
                }
            }
            if !s.members.is_empty() && (s.members.len() != n || n < 2) {
                return Err(format!(
                    "strip {}: members need {n} entries (one per channel) and 2 or more channels",
                    s.id
                ));
            }
            for (ch, m) in s.members.iter().enumerate() {
                let fader_ok = m.fader_db.0 == f64::NEG_INFINITY
                    || (-MAX_MEMBER_OFFSET_DB..=MAX_MEMBER_OFFSET_DB).contains(&m.fader_db.0);
                if !fader_ok || !(-MAX_MEMBER_OFFSET_DB..=MAX_MEMBER_OFFSET_DB).contains(&m.trim_db)
                {
                    return Err(format!(
                        "strip {}: member {} offsets must be -{MAX_MEMBER_OFFSET_DB} to {MAX_MEMBER_OFFSET_DB} dB (fader_db also -inf)",
                        s.id,
                        ch + 1
                    ));
                }
            }
        }
        self.settings.downmix.validate()?;
        let mut sets = BTreeSet::new();
        for d in &self.settings.downmixes {
            d.validate()?;
            if !sets.insert(d.id.as_str()) {
                return Err(format!("downmix {} exists twice", d.id));
            }
        }
        let known = |what: &str, id: &Option<String>| match id {
            Some(id) if !sets.contains(id.as_str()) => {
                Err(format!("{what}: downmix {id} does not exist"))
            }
            _ => Ok(()),
        };
        known("settings", &self.settings.downmix_set)?;
        for b in &self.buses {
            known(&format!("bus {}", b.id), &b.downmix_set)?;
        }
        for m in &self.control_room.monitors {
            known(&format!("monitor {}", m.id), &m.downmix_set)?;
        }
        for (id, chain) in self.chains() {
            for p in chain {
                if let ProcKind::DirectOut { downmix_set, .. } = &p.kind {
                    known(&format!("{id}: direct out {}", p.id), downmix_set)?;
                }
            }
        }
        for b in &self.buses {
            check_name(&b.name)?;
            check_fader(&format!("bus {}: fader_db", b.id), b.fader_db)?;
            if let Some(d) = &b.downmix {
                d.validate().map_err(|e| format!("bus {}: {e}", b.id))?;
            }
            if let Some(m) = &b.minus {
                if self.kind(&m.of) != Some(Kind::Bus) || m.of == b.id {
                    return Err(format!(
                        "bus {}: minus of {} is not another bus",
                        b.id, m.of
                    ));
                }
                if let Some(w) = m.without.iter().find(|w| self.kind(w).is_none()) {
                    return Err(format!("bus {}: minus without {w}: no such signal", b.id));
                }
            }
        }
        let mut pairs = BTreeSet::new();
        for send in &self.sends {
            if self.kind(&send.from).is_none() {
                return Err(format!("send source {} does not exist", send.from));
            }
            if self.kind(&send.to) != Some(Kind::Bus) {
                return Err(format!("send destination {} is not a bus", send.to));
            }
            if send.from == send.to {
                return Err(format!("bus {} cannot send to itself", send.to));
            }
            self.check_tap(&send.from, &send.tap)
                .map_err(|e| format!("send {} → {}: {e}", send.from, send.to))?;
            check_gain(
                &format!("send {} → {}: gain_db", send.from, send.to),
                send.gain_db,
            )?;
            if !pairs.insert((send.from.as_str(), send.to.as_str())) {
                return Err(format!("send {} → {} exists twice", send.from, send.to));
            }
            if let Some(pan) = &send.pan {
                pan.validate()
                    .map_err(|e| format!("send {} → {}: {e}", send.from, send.to))?;
            }
        }
        for (id, chain) in self.chains() {
            super::chain::validate(chain).map_err(|e| format!("{id}: {e}"))?;
            for p in chain {
                // An empty key (a ducker whose key was deleted) hears nothing.
                let Some(key) = p.kind.key().filter(|k| !k.signal.is_empty()) else {
                    continue;
                };
                if key.signal == id {
                    return Err(format!(
                        "{id}: node {} cannot be keyed by its own signal",
                        p.id
                    ));
                }
                if self.kind(&key.signal).is_none() {
                    return Err(format!(
                        "{id}: the key {} of node {} does not exist",
                        key.signal, p.id
                    ));
                }
                self.check_tap(&key.signal, &key.tap)
                    .map_err(|e| format!("{id}: node {} key: {e}", p.id))?;
            }
        }
        self.signal_order()?;
        let mut published = BTreeSet::new();
        let blocks = self.chain_outputs();
        if self.outputs.len() + blocks.len() > MAX_OUTPUTS {
            return Err(format!("at most {MAX_OUTPUTS} outputs"));
        }
        for o in &blocks {
            if !published.insert(o.key.clone()) {
                return Err(format!("output {} exists twice", o.key));
            }
            if let Some(c) = o.commit_samples {
                if c % block != 0 {
                    return Err(format!(
                        "{} / {}: commit_samples must be a multiple of the block size {block}",
                        o.signal, o.node
                    ));
                }
            }
        }
        for (id, chain) in self.chains() {
            for p in chain {
                if let ProcKind::Insert {
                    return_input: Some(i),
                    ..
                } = p.kind
                {
                    if i > inputs {
                        return Err(format!(
                            "{id}: insert {}: input {i} does not exist (1 to {inputs})",
                            p.id
                        ));
                    }
                }
            }
        }
        for b in &self.buses {
            if b.chain
                .iter()
                .any(|p| matches!(p.kind, ProcKind::DirectOut { .. }))
            {
                return Err(format!("bus {}: a direct out is on a strip", b.id));
            }
        }
        for o in &self.outputs {
            // A bus, or a strip (its post-fader direct out).
            if self.kind(&o.signal).is_none() {
                return Err(format!("output signal {} does not exist", o.signal));
            }
            if !published.insert(o.signal.clone()) {
                return Err(format!("signal {} is published twice", o.signal));
            }
            if let Some(tap) = &o.tap {
                self.check_tap(&o.signal, tap)
                    .map_err(|e| format!("output {}: {e}", o.signal))?;
            }
            if let Some(c) = o.commit_samples {
                if c == 0 || c % block != 0 || c > 48_000 {
                    return Err(format!(
                        "output {}: commit_samples must be a multiple of the block size {block} up to 48000",
                        o.signal
                    ));
                }
            }
        }
        self.validate_virtual_outputs(inputs)?;
        self.validate_meter_taps()
    }

    /// Where `id`'s meter reads (C7, 1.7.0), if not the default.
    pub fn meter_tap(&self, id: &str) -> Option<&Tap> {
        self.strip(id)
            .and_then(|s| s.meter_tap.as_ref())
            .or_else(|| self.bus(id).and_then(|b| b.meter_tap.as_ref()))
    }

    /// A meter tap is one of the signal's taps in the signal's own width (not a
    /// mono strip's post-pan).
    fn validate_meter_taps(&self) -> Result<(), String> {
        for (id, _) in self.chains() {
            let Some(tap) = self.meter_tap(id) else {
                continue;
            };
            let at = |e: String| format!("{id}: meter_tap: {e}");
            self.check_tap(id, tap).map_err(at)?;
            if self.tap_format(id, tap) != self.signal(id).map(|s| s.1) {
                return Err(at("the meter reads the signal in its own width".into()));
            }
        }
        Ok(())
    }

    /// Meter taps whose point is gone (a deleted node, a format change) read
    /// the default point again (C7). Returns whether one changed.
    pub fn fit_meter_taps(&mut self) -> bool {
        let gone: Vec<String> = self
            .chains()
            .filter(|(id, _)| {
                self.meter_tap(id).is_some_and(|t| {
                    self.check_tap(id, t).is_err()
                        || self.tap_format(id, t) != self.signal(id).map(|s| s.1)
                })
            })
            .map(|(id, _)| id.to_string())
            .collect();
        for s in &mut self.strips {
            if gone.contains(&s.id) {
                s.meter_tap = None;
            }
        }
        for b in &mut self.buses {
            if gone.contains(&b.id) {
                b.meter_tap = None;
            }
        }
        !gone.is_empty()
    }

    /// Every output a chain publishes (C4, C5): the direct outs of the strips
    /// and the insert sends, in chain order.
    pub fn chain_outputs(&self) -> Vec<ChainOutput> {
        self.chains()
            .flat_map(|(id, chain)| {
                chain.iter().filter_map(move |p| {
                    let commit_samples = match &p.kind {
                        ProcKind::DirectOut { commit_samples, .. }
                        | ProcKind::Insert { commit_samples, .. } => *commit_samples,
                        _ => return None,
                    };
                    let format = match &p.kind {
                        ProcKind::DirectOut { format, .. } => *format,
                        _ => None,
                    };
                    Some(ChainOutput {
                        key: super::chain::output_key(id, &p.id, &p.kind),
                        signal: id.to_string(),
                        node: p.id.clone(),
                        insert: matches!(p.kind, ProcKind::Insert { .. }),
                        format,
                        commit_samples,
                    })
                })
            })
            .collect()
    }

    /// Whether output `key` exists: a published signal (`outputs`) or a chain's
    /// direct out or insert send.
    pub fn is_published(&self, key: &str) -> bool {
        self.output(key).is_some() || self.chain_outputs().iter().any(|o| o.key == key)
    }

    /// Unpublish output `key`: drop it from `outputs`, or remove the direct out
    /// (or insert) that publishes it. Whether there was one.
    pub fn unpublish(&mut self, key: &str) -> bool {
        if self.output(key).is_some() {
            self.outputs.retain(|o| o.signal != key);
            return true;
        }
        let Some(o) = self.chain_outputs().into_iter().find(|o| o.key == key) else {
            return false;
        };
        for s in &mut self.strips {
            if s.id == o.signal {
                super::chain::remove(&mut s.chain, &o.node);
            }
        }
        for b in &mut self.buses {
            if b.id == o.signal {
                super::chain::remove(&mut b.chain, &o.node);
            }
        }
        true
    }

    /// C5 (1.6.0): a strip's published output (its pre-1.6 direct out, in
    /// `outputs`) becomes a direct-out block `out` at the same point of its
    /// flow, so it sounds and is published as before (same key, flow and sender
    /// ids). Post-fader adds a fader node in front of it. The input and post-pan
    /// taps lie outside the chain: those stay in `outputs`. Returns whether
    /// anything changed.
    pub fn lift_direct_outs(&mut self) -> bool {
        let mut changed = false;
        let outputs = std::mem::take(&mut self.outputs);
        for o in outputs {
            let Some(s) = self.strips.iter_mut().find(|s| s.id == o.signal) else {
                self.outputs.push(o);
                continue;
            };
            let tap = o.tap();
            let full = s.chain.len() >= super::chain::MAX_NODES - 1;
            // The strip has its direct out `out`: this is the entry a save writes
            // beside it for 1.5.1 (D296).
            if s.chain
                .iter()
                .any(|p| p.id == super::chain::MAIN_DIRECT_OUT)
            {
                changed = true;
                continue;
            }
            let at = match &tap {
                _ if full => None,
                Tap::Input | Tap::PostPan => None,
                Tap::After(node) => s.chain.iter().position(|p| &p.id == node).map(|i| i + 1),
                Tap::PreEq => Some(Mix::category_span(&s.chain, Category::Eq).0),
                Tap::PostEq => Some(Mix::category_span(&s.chain, Category::Eq).1),
                Tap::PreDynamics => Some(Mix::category_span(&s.chain, Category::Dynamics).0),
                Tap::PostDynamics => Some(Mix::category_span(&s.chain, Category::Dynamics).1),
                Tap::PreFader => Some(
                    s.chain
                        .iter()
                        .position(|p| p.kind == ProcKind::Fader {})
                        .unwrap_or(s.chain.len()),
                ),
                Tap::PostFader => Some(s.chain.len()),
            };
            let Some(mut at) = at else {
                self.outputs.push(o);
                continue;
            };
            // Before 1.6 the pre-fader point came after the auto gain: an auto
            // node keeps it there (it does nothing on a strip without one).
            if tap == Tap::PreFader && !s.chain.iter().any(|p| p.kind == ProcKind::Auto {}) {
                let kind = ProcKind::Auto {};
                s.chain.insert(
                    at,
                    Proc {
                        id: super::chain::next_id(&s.chain, &kind),
                        bypass: false,
                        branch: None,
                        kind,
                    },
                );
                at += 1;
            }
            if tap == Tap::PostFader && !s.chain.iter().any(|p| p.kind == ProcKind::Fader {}) {
                let kind = ProcKind::Fader {};
                s.chain.push(Proc {
                    id: super::chain::next_id(&s.chain, &kind),
                    bypass: false,
                    branch: None,
                    kind,
                });
                at = s.chain.len();
            }
            s.chain.insert(
                at,
                Proc {
                    id: super::chain::MAIN_DIRECT_OUT.into(),
                    bypass: false,
                    branch: None,
                    kind: ProcKind::DirectOut {
                        format: o.format,
                        commit_samples: o.commit_samples,
                        downmix_set: None,
                        pre_trim: false,
                    },
                },
            );
            changed = true;
        }
        changed
    }

    /// The virtual outputs' sources (C7): one per output, each naming what
    /// exists. Outputs this host does not have (another `MIXER_OUTPUTS`) are kept
    /// and stay silent.
    fn validate_virtual_outputs(&self, inputs: usize) -> Result<(), String> {
        let mut outputs = BTreeSet::new();
        for r in &self.virtual_outputs {
            if r.output.is_empty() || r.output.len() > 32 {
                return Err(format!("virtual output {:?}: 1 to 32 characters", r.output));
            }
            if !outputs.insert(r.output.as_str()) {
                return Err(format!("virtual output {} has two sources", r.output));
            }
            let at = |e: String| format!("virtual output {}: {e}", r.output);
            match &r.source {
                OutputSource::Signal { signal, tap } => {
                    if self.kind(signal).is_none() {
                        return Err(at(format!("signal {signal} does not exist")));
                    }
                    if let Some(t) = tap {
                        self.check_tap(signal, t).map_err(at)?;
                    }
                }
                OutputSource::Monitor { monitor, .. } => {
                    if !self.control_room.monitors.iter().any(|m| &m.id == monitor) {
                        return Err(at(format!("monitor {monitor} does not exist")));
                    }
                }
                OutputSource::Input { input, .. } => {
                    if *input == 0 || *input > inputs {
                        return Err(at(format!("input {input} does not exist")));
                    }
                }
            }
        }
        Ok(())
    }

    /// C2: input `input` (from 1) was renamed from `old` to `new`: every strip
    /// that reads only that input and is still named `old` is named `new`.
    pub fn inherit_input_label(&mut self, input: usize, old: &str, new: &str) {
        for s in &mut self.strips {
            let inputs: BTreeSet<usize> = s
                .patch
                .iter()
                .flatten()
                .filter_map(|p| p.input().map(|p| p.input))
                .collect();
            if s.name == old && inputs.len() == 1 && inputs.contains(&input) {
                s.name = new.to_string();
            }
        }
    }

    /// The source of virtual output `output` (its key, else its slot number as
    /// text), if it has one.
    pub fn virtual_source(&self, output: &str) -> Option<&OutputSource> {
        self.virtual_outputs
            .iter()
            .find(|r| r.output == output)
            .map(|r| &r.source)
    }

    /// Set (or with `None` clear) the source of virtual output `output`; the
    /// caller validates the mix after (the logic's route action, D4, too).
    pub fn set_virtual_source(&mut self, output: &str, source: Option<OutputSource>) {
        self.virtual_outputs.retain(|r| r.output != output);
        if let Some(source) = source {
            self.virtual_outputs.push(VirtualRoute {
                output: output.to_string(),
                source,
            });
        }
    }

    /// Every signal's chain.
    pub fn chains(&self) -> impl Iterator<Item = (&str, &[Proc])> {
        self.strips
            .iter()
            .map(|s| (s.id.as_str(), s.chain.as_slice()))
            .chain(
                self.buses
                    .iter()
                    .map(|b| (b.id.as_str(), b.chain.as_slice())),
            )
    }

    pub fn chain(&self, id: &str) -> Option<&[Proc]> {
        self.chains().find(|(s, _)| *s == id).map(|(_, c)| c)
    }

    /// Every tap `id` has (those [`Mix::check_tap`] takes): the named taps in
    /// signal order, then after each node of its chain. Empty for an unknown id.
    pub fn taps(&self, id: &str) -> Vec<Tap> {
        let after = self
            .chain(id)
            .unwrap_or_default()
            .iter()
            .filter(|p| p.branch.is_none())
            .map(|p| Tap::After(p.id.clone()));
        TAP_NAMES
            .iter()
            .map(|(_, t)| t.clone())
            .chain(after)
            .filter(|t| self.check_tap(id, t).is_ok())
            .collect()
    }

    /// Whether `id` has `tap`.
    /// A strip channel read from a signal (D1): it exists, is not the strip
    /// itself, has the tap and the channel.
    fn check_signal_point(&self, strip: &str, p: &SignalPoint) -> Result<(), String> {
        let at = |e: String| format!("strip {strip}: input {}: {e}", p.signal);
        if p.signal == strip {
            return Err(at("a strip cannot read itself".into()));
        }
        if self.kind(&p.signal).is_none() {
            return Err(at("no such signal".into()));
        }
        let tap = p.tap();
        self.check_tap(&p.signal, &tap).map_err(at)?;
        let n = self.tap_format(&p.signal, &tap).map_or(0, |f| f.channels());
        if p.channel == 0 || p.channel > n {
            return Err(at(format!("channel {} is not 1 to {n}", p.channel)));
        }
        Ok(())
    }

    /// A strip channel read from a virtual output (D1): a key or slot, and what
    /// feeds it can feed a strip.
    fn check_output_point(&self, strip: &str, p: &OutputPoint) -> Result<(), String> {
        let at = |e: String| format!("strip {strip}: virtual output {}: {e}", p.output);
        if p.output.is_empty() || p.output.len() > 32 {
            return Err(at("1 to 32 characters".into()));
        }
        if p.channel == 0 || p.channel > crate::engine::MAX_CHANNELS {
            return Err(at(format!(
                "channel {} is not 1 to {}",
                p.channel,
                crate::engine::MAX_CHANNELS
            )));
        }
        match self.virtual_source(&p.output) {
            Some(OutputSource::Monitor { monitor, .. }) => Err(at(format!(
                "it is fed by monitor {monitor}, and a monitor cannot feed a strip (monitors come after every signal)"
            ))),
            Some(OutputSource::Signal { signal, .. }) if signal == strip => Err(at(format!(
                "it is fed by strip {strip} itself: this would close a feedback loop"
            ))),
            _ => Ok(()),
        }
    }

    /// What a strip channel reads from the mix (D1): the signal and tap of a
    /// [`Patch::Signal`], or of the source of a [`Patch::Output`]; `None` for
    /// inputs, talkback and virtual outputs fed otherwise.
    pub fn patch_signal(&self, p: &Patch) -> Option<(String, Tap)> {
        match p {
            Patch::Signal(p) => Some((p.signal.clone(), p.tap())),
            Patch::Output(p) => match self.virtual_source(&p.output)? {
                OutputSource::Signal { signal, tap } => {
                    Some((signal.clone(), tap.clone().unwrap_or(Tap::PostFader)))
                }
                _ => None,
            },
            _ => None,
        }
    }

    pub fn check_tap(&self, id: &str, tap: &Tap) -> Result<(), String> {
        match (self.kind(id), tap) {
            (None, _) => Err(format!("signal {id} does not exist")),
            (Some(Kind::Bus), Tap::Input | Tap::PostPan) => {
                Err(format!("bus {id} has no input or post-pan tap"))
            }
            (Some(_), Tap::After(node)) => {
                match self
                    .chain(id)
                    .and_then(|c| c.iter().find(|p| &p.id == node))
                {
                    Some(p) if p.branch.is_some() => Err(format!(
                        "{id}: node {node} is on a direct out's path, not in the flow"
                    )),
                    Some(_) => Ok(()),
                    None => Err(format!("{id} has no node {node}")),
                }
            }
            _ => Ok(()),
        }
    }

    /// The chain positions of a named tap: the index of the first node of
    /// `category` and one past the last (both 0 without such a node).
    /// Nodes on a direct out's path (C4) do not count.
    pub fn category_span(chain: &[Proc], category: Category) -> (usize, usize) {
        let of = |p: &Proc| p.branch.is_none() && p.kind.category() == category;
        let first = chain.iter().position(of);
        let last = chain.iter().rposition(of);
        match (first, last) {
            (Some(f), Some(l)) => (f, l + 1),
            _ => (0, 0),
        }
    }

    /// Signals in processing order: a signal comes after every signal it reads
    /// (sends without a block delay, keys). A loop is an error (§4.4).
    /// The sends a mix-minus bus mirrors: (the bus, the send into its `of`).
    fn mirrored(&self) -> impl Iterator<Item = (&str, &Send)> {
        self.buses.iter().flat_map(move |b| {
            b.minus
                .iter()
                .flat_map(move |m| {
                    self.sends.iter().filter(move |s| {
                        s.to == m.of
                            && s.from != b.id
                            && !m.without.contains(&s.from)
                            && !self.sends.iter().any(|o| o.from == s.from && o.to == b.id)
                    })
                })
                .map(move |s| (b.id.as_str(), s))
        })
    }

    /// Every send the plan has: the sends, and those mix-minus buses mirror (a
    /// bus's own send from a source wins over the mirrored one).
    pub fn all_sends(&self) -> Vec<Send> {
        let mut all: Vec<Send> = self.sends.iter().map(|s| self.locked(s.clone())).collect();
        all.extend(self.mirrored().map(|(bus, s)| {
            self.locked(Send {
                to: bus.to_string(),
                ..self.locked(s.clone())
            })
        }));
        all
    }

    /// Give every bus its type (D1): one without (an older show, a new bus)
    /// gets it from `subgroup` and `minus`; `subgroup` (C12) follows the type.
    pub fn settle_bus_types(&mut self) {
        for b in &mut self.buses {
            let t = b.kind.unwrap_or(if b.subgroup {
                BusType::Subgroup
            } else if b.minus.is_some() {
                BusType::Minus
            } else {
                BusType::Main
            });
            b.kind = Some(t);
            b.subgroup = t == BusType::Subgroup;
        }
    }

    /// Whether `id` is a subgroup bus (C12).
    pub fn is_subgroup(&self, id: &str) -> bool {
        self.bus(id).is_some_and(|b| b.subgroup)
    }

    /// Store every send into a subgroup as the plan takes it (C12, D186).
    pub fn lock_subgroup_sends(&mut self) {
        if !self.buses.iter().any(|b| b.subgroup) {
            return;
        }
        let locked: Vec<Send> = self.sends.iter().map(|s| self.locked(s.clone())).collect();
        self.sends = locked;
    }

    /// A send as the plan takes it: into a subgroup, from the source's output
    /// tap (a strip's post-pan, a bus's post-fader) at 0 dB (C12).
    pub fn locked(&self, mut send: Send) -> Send {
        if self.is_subgroup(&send.to) {
            send.tap = self.default_tap(&send.from);
            send.gain_db = Db(0.0);
        }
        send
    }

    pub fn signal_order(&self) -> Result<Vec<&str>, String> {
        let mut feeds: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for s in self.sends.iter().filter(|s| !s.block_delay) {
            feeds
                .entry(s.to.as_str())
                .or_default()
                .push(s.from.as_str());
        }
        for (bus, s) in self.mirrored() {
            if !s.block_delay {
                feeds.entry(bus).or_default().push(s.from.as_str());
            }
        }
        // A strip reading a signal (D1) comes after it.
        for st in &self.strips {
            for p in st.patches().flatten() {
                if let Some(id) = self.patch_signal(p).and_then(|(x, _)| self.signal_id(&x)) {
                    feeds.entry(st.id.as_str()).or_default().push(id);
                }
            }
        }
        for (id, chain) in self.chains() {
            for key in chain
                .iter()
                .filter_map(|p| p.kind.key())
                .filter(|k| !k.signal.is_empty())
            {
                feeds.entry(id).or_default().push(key.signal.as_str());
            }
        }
        let mut order = Vec::new();
        let mut state: BTreeMap<&str, u8> = BTreeMap::new(); // 1 visiting, 2 done
        fn visit<'a>(
            id: &'a str,
            feeds: &BTreeMap<&'a str, Vec<&'a str>>,
            state: &mut BTreeMap<&'a str, u8>,
            order: &mut Vec<&'a str>,
            path: &mut Vec<&'a str>,
        ) -> Result<(), String> {
            match state.get(id) {
                Some(2) => return Ok(()),
                Some(_) => {
                    let start = path.iter().position(|p| *p == id).unwrap_or(0);
                    let mut cycle: Vec<&str> = path[start..].to_vec();
                    cycle.push(id);
                    cycle.reverse();
                    return Err(format!(
                        "refused: this would close a feedback loop: {} (a loop is allowed only through a send with a block delay)",
                        cycle.join(" → ")
                    ));
                }
                None => {}
            }
            state.insert(id, 1);
            path.push(id);
            for from in feeds.get(id).into_iter().flatten() {
                visit(from, feeds, state, order, path)?;
            }
            path.pop();
            state.insert(id, 2);
            order.push(id);
            Ok(())
        }
        let ids: Vec<&str> = self
            .strips
            .iter()
            .map(|s| s.id.as_str())
            .chain(self.buses.iter().map(|b| b.id.as_str()))
            .collect();
        for id in ids {
            visit(id, &feeds, &mut state, &mut order, &mut Vec::new())?;
        }
        Ok(order)
    }

    /// Whether a published output of `signal` (or a virtual output fed as
    /// `source`) carries input `input` (from 1): routing that input to the
    /// output's own MXL flow would close a loop through MXL (D1). Returns the
    /// path from the input to the output, if any. Every send counts, also one
    /// with a block delay (through MXL the loop still feeds itself).
    pub fn carries_input(&self, source: &OutputSource, input: usize) -> Option<Vec<String>> {
        let reads = |p: &Patch| match p {
            Patch::Input(p) => p.input == input,
            Patch::Talkback(t) => self
                .control_room
                .talkback
                .mics
                .iter()
                .any(|m| m.id == t.talkback && m.input == input),
            Patch::Output(o) => matches!(
                self.virtual_source(&o.output),
                Some(OutputSource::Input { input: i, .. }) if *i == input
            ),
            Patch::Signal(_) => false,
        };
        let mut feeds: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for s in &self.sends {
            feeds
                .entry(s.to.as_str())
                .or_default()
                .push(s.from.as_str());
        }
        for (bus, s) in self.mirrored() {
            feeds.entry(bus).or_default().push(s.from.as_str());
        }
        for st in &self.strips {
            for p in st.patches().flatten() {
                if let Some(id) = self.patch_signal(p).and_then(|(x, _)| self.signal_id(&x)) {
                    feeds.entry(st.id.as_str()).or_default().push(id);
                }
            }
        }
        // Depth first from the output's signal back to a strip that reads the input.
        fn back<'a>(
            id: &'a str,
            mix: &'a Mix,
            feeds: &BTreeMap<&'a str, Vec<&'a str>>,
            reads: &dyn Fn(&Patch) -> bool,
            seen: &mut BTreeSet<&'a str>,
        ) -> Option<Vec<String>> {
            if !seen.insert(id) {
                return None;
            }
            if mix
                .strip(id)
                .is_some_and(|s| s.patches().flatten().any(reads))
            {
                return Some(vec![id.to_string()]);
            }
            for from in feeds.get(id).into_iter().flatten() {
                if let Some(mut path) = back(from, mix, feeds, reads, seen) {
                    path.push(id.to_string());
                    return Some(path);
                }
            }
            None
        }
        let signal = match source {
            OutputSource::Input { input: i, .. } => {
                return (*i == input).then(Vec::new);
            }
            OutputSource::Signal { signal, .. } => signal.clone(),
            OutputSource::Monitor { monitor, .. } => {
                match self
                    .control_room
                    .monitors
                    .iter()
                    .find(|m| &m.id == monitor)?
                    .source
                    .as_ref()?
                {
                    super::room::Source::Input(i) => return (*i == input).then(Vec::new),
                    super::room::Source::Signal(s) => s.clone(),
                }
            }
        };
        let id = self.signal_id(&signal)?;
        back(id, self, &feeds, &reads, &mut BTreeSet::new())
    }

    /// Remove a signal with its sends and its output, and every reference to
    /// it: mix-minus, talkback destinations and returns, monitor sources, VCAs,
    /// mute groups, the auto setup and layouts; logic blocks that name it stay
    /// with an empty target (they never act, C9).
    pub fn remove_signal(&mut self, id: &str) {
        let destinations: Vec<String> = self
            .control_room
            .talkback
            .destinations
            .iter()
            .filter(|d| d.bus == id)
            .map(|d| d.id.clone())
            .collect();
        self.strips.retain(|s| s.id != id);
        self.buses.retain(|b| b.id != id);
        self.sends.retain(|s| s.from != id && s.to != id);
        self.outputs.retain(|o| o.signal != id);
        // Strip channels that read it are unpatched (D1).
        for s in &mut self.strips {
            for p in s.patch.iter_mut().chain(&mut s.patch_b) {
                if matches!(p, Some(Patch::Signal(x)) if x.signal == id) {
                    *p = None;
                }
            }
        }
        self.virtual_outputs
            .retain(|r| !matches!(&r.source, OutputSource::Signal { signal, .. } if signal == id));
        self.control_room
            .talkback
            .destinations
            .retain(|d| d.bus != id);
        for b in &mut self.buses {
            if b.minus.as_ref().is_some_and(|m| m.of == id) {
                b.minus = None;
            }
            if let Some(m) = &mut b.minus {
                m.without.retain(|w| w != id);
            }
        }
        for v in &mut self.vcas {
            v.members.retain(|m| m != id);
        }
        for g in &mut self.mute_groups {
            g.members.retain(|m| m != id);
        }
        // What listened to it listens to nothing (C9).
        let gone = |s: &Option<super::room::Source>| matches!(s, Some(super::room::Source::Signal(x)) if x == id);
        for m in &mut self.control_room.monitors {
            if gone(&m.source) {
                m.source = None;
            }
        }
        self.control_room
            .sources
            .retain(|s| !matches!(s, super::room::Source::Signal(x) if x == id));
        for d in &mut self.control_room.talkback.destinations {
            if gone(&d.return_feed) {
                d.return_feed = None;
            }
        }
        // A key on it is cleared: a compressor keys itself again, a ducker hears
        // nothing (an empty key).
        let chains = self
            .strips
            .iter_mut()
            .map(|s| &mut s.chain)
            .chain(self.buses.iter_mut().map(|b| &mut b.chain));
        for p in chains.flatten() {
            match &mut p.kind {
                super::chain::ProcKind::Compressor { key, .. }
                    if key.as_ref().is_some_and(|k| k.signal == id) =>
                {
                    *key = None;
                }
                super::chain::ProcKind::Ducker { key, .. } if key.signal == id => {
                    key.signal.clear();
                }
                _ => {}
            }
        }
        self.remove_from_auto(id);
        self.remove_from_logic(id, &destinations);
        self.remove_from_layouts(id);
    }

    /// Take `id` (a signal or VCA) out of every layout page: its place stays,
    /// empty, so the others do not move (D5).
    pub fn remove_from_layouts(&mut self, id: &str) {
        for p in self.layouts.iter_mut().flat_map(|l| l.pages.iter_mut()) {
            for s in &mut p.signals {
                if s.as_deref() == Some(id) {
                    *s = None;
                }
            }
        }
    }
}

pub(crate) fn check_id(id: &str) -> Result<(), String> {
    let ok = !id.is_empty()
        && id.len() <= 32
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !id.starts_with('-');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "signal id {id:?} must be 1 to 32 characters a-z, 0-9 and '-', not starting with '-'"
        ))
    }
}

fn check_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() || name.chars().count() > 64 {
        Err("a name must have 1 to 64 characters".into())
    } else {
        Ok(())
    }
}

pub(crate) fn check_fader(what: &str, db: Db) -> Result<(), String> {
    if db.0 <= MAX_FADER_DB {
        Ok(())
    } else {
        Err(format!("{what} must be -inf to +{MAX_FADER_DB} dB"))
    }
}

fn check_gain(what: &str, db: Db) -> Result<(), String> {
    if db.0 <= MAX_GAIN_DB {
        Ok(())
    } else {
        Err(format!("{what} must be -inf to +{MAX_GAIN_DB} dB"))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn strip(id: &str, format: Format) -> Strip {
        let n = format.channels();
        Strip {
            id: id.into(),
            name: id.into(),
            format,
            patch: vec![None; n],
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
            preamp: Default::default(),
            patch_b: Vec::new(),
            input_set: Default::default(),
        }
    }

    pub fn bus(id: &str, format: Format) -> Bus {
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

    pub fn send(from: &str, to: &str) -> Send {
        Send {
            from: from.into(),
            to: to.into(),
            tap: Tap::PostFader,
            gain_db: Db(0.0),
            mute: false,
            phase: false,
            block_delay: false,
            pan: None,
        }
    }

    #[test]
    fn default_down_mix_is_left_out_for_a_rollback() {
        // An unchanged mix has no `downmix` in its settings: 1.3 (deny_unknown_fields) loads it.
        let mix = Mix::default();
        let v = serde_json::to_value(&mix).unwrap();
        assert!(v["settings"].get("downmix").is_none(), "{v}");
        let back: Mix = serde_json::from_value(v).unwrap();
        assert_eq!(back, mix);
        // A changed one is written and read back.
        let mut changed = Mix::default();
        changed.settings.downmix.centre_db = Db(-6.0);
        let v = serde_json::to_value(&changed).unwrap();
        assert_eq!(v["settings"]["downmix"]["centre_db"], -6.0);
        let back: Mix = serde_json::from_value(v).unwrap();
        assert_eq!(back, changed);
    }

    #[test]
    fn db_json() {
        assert_eq!(serde_json::to_string(&Db::MINUS_INF).unwrap(), "\"-inf\"");
        assert_eq!(serde_json::from_str::<Db>("-6.5").unwrap(), Db(-6.5));
        assert_eq!(
            serde_json::from_str::<Db>("\"-inf\"").unwrap(),
            Db::MINUS_INF
        );
        assert!(serde_json::from_str::<Db>("\"x\"").is_err());
        assert_eq!(Db::MINUS_INF.gain(), 0.0);
        assert!((Db(-6.0206).gain() - 0.5).abs() < 1e-4);
    }

    #[test]
    fn validation() {
        let mut mix = Mix::default();
        mix.strips.push(strip("vox", Format::Mono));
        mix.buses.push(bus("main", Format::Stereo));
        mix.sends.push(send("vox", "main"));
        assert_eq!(mix.validate(4, 96), Ok(()));

        let mut bad = mix.clone();
        bad.strips[0].patch[0] = Some(
            PatchPoint {
                input: 5,
                channel: 1,
            }
            .into(),
        );
        assert!(bad.validate(4, 96).unwrap_err().contains("input 5"));
        let mut bad = mix.clone();
        bad.strips[0].fader_db = Db(15.5);
        assert!(bad.validate(4, 96).is_err());
        let mut bad = mix.clone();
        bad.buses[0].id = "vox".into();
        assert!(bad.validate(4, 96).unwrap_err().contains("twice"));
        let mut bad = mix.clone();
        bad.sends.push(send("main", "vox"));
        assert!(bad.validate(4, 96).unwrap_err().contains("not a bus"));
        let mut bad = mix.clone();
        bad.strips[0].id = "Vox".into();
        assert!(bad.validate(4, 96).is_err());
        let mut bad = mix.clone();
        bad.outputs.push(Output {
            signal: "main".into(),
            format: None,
            commit_samples: Some(100),
            tap: None,
        });
        assert!(bad.validate(4, 96).unwrap_err().contains("multiple"));
        let mut bad = mix.clone();
        bad.outputs.push(Output {
            signal: "nope".into(),
            format: None,
            commit_samples: None,
            tap: None,
        });
        assert!(bad.validate(4, 96).unwrap_err().contains("does not exist"));
        // A strip is published as its post-fader direct out.
        let mut direct = mix.clone();
        direct.outputs.push(Output {
            signal: "vox".into(),
            format: None,
            commit_samples: None,
            tap: None,
        });
        assert_eq!(direct.validate(4, 96), Ok(()));
    }

    /// D1: outputs as strip inputs, and every loop through them is refused.
    #[test]
    fn a_strip_reading_an_output_must_not_close_a_loop() {
        let signal = |signal: &str, channel| {
            Some(Patch::Signal(SignalPoint {
                signal: signal.into(),
                tap: None,
                channel,
            }))
        };
        let mut mix = Mix::default();
        mix.buses.push(bus("main", Format::Stereo));
        mix.buses.push(Bus {
            subgroup: true,
            kind: None,
            ..bus("sub", Format::Stereo)
        });
        let mut a = Strip {
            patch: vec![None, None],
            polarity: vec![false; 2],
            ..strip("a", Format::Stereo)
        };
        let mut b = a.clone();
        b.id = "b".into();
        a.patch = vec![signal("main", 1), signal("main", 2)];
        mix.strips.push(a);
        mix.strips.push(b);
        assert_eq!(mix.validate(4, 96), Ok(()));
        // a reads main and sends to it: refused, the message names the loop.
        mix.sends.push(send("a", "main"));
        let err = mix.validate(4, 96).unwrap_err();
        assert!(
            err.contains("feedback loop") && err.contains("a → main → a"),
            "{err}"
        );
        mix.sends.clear();
        // Through a subgroup and another strip.
        mix.sends.push(send("main", "sub"));
        mix.sends.push(send("sub", "b"));
        assert!(mix.validate(4, 96).is_err(), "b is no bus");
        mix.sends.pop();
        mix.strips[1].patch = vec![signal("sub", 1), signal("sub", 2)];
        mix.sends.push(send("b", "main"));
        let err = mix.validate(4, 96).unwrap_err();
        assert!(err.contains("feedback loop"), "{err}");
        mix.sends.clear();
        // Through a strip's direct out at a tap, and through a key.
        mix.strips[1].patch = vec![signal("a", 1), None];
        mix.strips[1].patch[0] = Some(Patch::Signal(SignalPoint {
            signal: "a".into(),
            tap: Some(Tap::PreFader),
            channel: 1,
        }));
        mix.sends.push(send("b", "main"));
        let err = mix.validate(4, 96).unwrap_err();
        assert!(
            err.contains("feedback loop") && err.contains("a → b"),
            "{err}"
        );
        mix.sends.clear();
        // Itself, a missing signal, a channel it does not have, a bad tap.
        for (p, why) in [
            (signal("b", 1), "cannot read itself"),
            (signal("nope", 1), "no such signal"),
            (signal("main", 3), "channel 3 is not 1 to 2"),
            (
                Some(Patch::Signal(SignalPoint {
                    signal: "main".into(),
                    tap: Some(Tap::PostPan),
                    channel: 1,
                })),
                "post-pan",
            ),
        ] {
            mix.strips[1].patch[0] = p;
            let err = mix.validate(4, 96).unwrap_err();
            assert!(err.contains(why), "{err}");
        }
        mix.strips[1].patch = vec![None, None];
        // A virtual output: resolved to its source, loops refused too (also a
        // source set later, as a logic route or the API would).
        mix.strips[1].patch = vec![
            Some(Patch::Output(OutputPoint {
                output: "pgm".into(),
                channel: 1,
            })),
            None,
        ];
        assert_eq!(mix.validate(4, 96), Ok(()), "no source: silent");
        mix.sends.push(send("b", "main"));
        mix.set_virtual_source(
            "pgm",
            Some(OutputSource::Signal {
                signal: "main".into(),
                tap: None,
            }),
        );
        let err = mix.validate(4, 96).unwrap_err();
        assert!(
            err.contains("feedback loop") && err.contains("b → main"),
            "{err}"
        );
        mix.set_virtual_source(
            "pgm",
            Some(OutputSource::Input {
                input: 1,
                format: None,
            }),
        );
        assert_eq!(mix.validate(4, 96), Ok(()), "an input feeds it: no loop");
        mix.set_virtual_source(
            "pgm",
            Some(OutputSource::Monitor {
                monitor: "cr".into(),
                feed: MonitorFeed::Clean,
            }),
        );
        assert!(mix
            .validate(4, 96)
            .unwrap_err()
            .contains("monitor cannot feed a strip"));
        mix.set_virtual_source("pgm", None);
        // Removing a signal unpatches what read it.
        mix.strips[1].patch[1] = signal("main", 2);
        mix.remove_signal("main");
        assert_eq!(mix.strips[1].patch[1], None);
        assert!(mix.strips[0].patch.iter().all(Option::is_none));
    }

    #[test]
    fn an_input_routed_to_an_own_output_that_carries_it_is_a_loop() {
        let mut mix = Mix::default();
        mix.buses.push(bus("main", Format::Stereo));
        mix.buses.push(bus("aux", Format::Stereo));
        mix.strips.push(strip("vox", Format::Mono));
        mix.strips[0].patch[0] = Some(
            PatchPoint {
                input: 2,
                channel: 1,
            }
            .into(),
        );
        mix.sends.push(send("vox", "aux"));
        mix.sends.push(Send {
            block_delay: true,
            ..send("aux", "main")
        });
        let main = OutputSource::Signal {
            signal: "main".into(),
            tap: None,
        };
        assert_eq!(
            mix.carries_input(&main, 2),
            Some(vec!["vox".into(), "aux".into(), "main".into()])
        );
        assert_eq!(mix.carries_input(&main, 1), None);
        let input = OutputSource::Input {
            input: 1,
            format: None,
        };
        assert_eq!(mix.carries_input(&input, 1), Some(vec![]));
        assert_eq!(mix.carries_input(&input, 2), None);
    }

    #[test]
    fn patch_points_round_trip_in_json() {
        for text in [
            r#"{"input":1,"channel":2}"#,
            r#"{"talkback":"desk"}"#,
            r#"{"signal":"main","channel":1}"#,
            r#"{"signal":"vox","tap":{"after":"eq"},"channel":1}"#,
            r#"{"output":"pgm","channel":2}"#,
        ] {
            let p: Patch = serde_json::from_str(text).unwrap();
            assert_eq!(serde_json::to_string(&p).unwrap(), text);
        }
        assert!(serde_json::from_str::<Patch>(r#"{"signal":"x","input":1,"channel":1}"#).is_err());
    }

    #[test]
    fn feedback_without_delay_is_rejected() {
        let mut mix = Mix::default();
        for id in ["a", "b", "c"] {
            mix.buses.push(bus(id, Format::Stereo));
        }
        mix.sends.push(send("a", "b"));
        mix.sends.push(send("b", "c"));
        assert_eq!(mix.signal_order().unwrap(), ["a", "b", "c"]);
        mix.sends.push(send("c", "a"));
        let err = mix.validate(1, 96).unwrap_err();
        assert!(
            err.contains("feedback loop") && err.contains("a → b → c → a"),
            "{err}"
        );
        // An explicit block delay on one send of the loop makes it valid.
        mix.sends.last_mut().unwrap().block_delay = true;
        assert_eq!(mix.validate(1, 96), Ok(()));
    }

    #[test]
    fn taps_and_keys() {
        let mut mix = Mix::default();
        mix.strips.push(strip("vox", Format::Mono));
        mix.strips.push(strip("music", Format::Stereo));
        mix.buses.push(bus("main", Format::Stereo));
        mix.strips[0].chain = serde_json::from_str(
            r#"[{"id": "eq", "type": "eq", "bands": [{"type": "bell", "freq_hz": 1000, "q": 1, "gain_db": 3}]}]"#,
        )
        .unwrap();
        let mut s = send("vox", "main");
        s.tap = Tap::After("eq".into());
        mix.sends.push(s.clone());
        assert_eq!(mix.validate(2, 96), Ok(()));
        let mut bad = mix.clone();
        bad.sends[0].tap = Tap::After("nope".into());
        assert!(bad.validate(2, 96).unwrap_err().contains("no node nope"));
        let mut bad = mix.clone();
        bad.sends.push(Send {
            from: "main".into(),
            to: "main".into(),
            ..s
        });
        assert!(bad.validate(2, 96).is_err());
        // Music ducked under vox: vox comes first in the order.
        mix.strips[1].chain = serde_json::from_str(
            r#"[{"id": "duck", "type": "ducker", "key": {"signal": "vox", "tap": "post-fader"}, "threshold_db": -40, "depth_db": 10, "attack_ms": 5, "hold_ms": 100, "release_ms": 300}]"#,
        )
        .unwrap();
        mix.strips.swap(0, 1);
        assert_eq!(mix.validate(2, 96), Ok(()));
        let order = mix.signal_order().unwrap();
        assert!(order.iter().position(|s| *s == "vox") < order.iter().position(|s| *s == "music"));
        let mut bad = mix.clone();
        bad.strips[0].chain[0] = serde_json::from_str(
            r#"{"id": "duck", "type": "ducker", "key": {"signal": "music", "tap": "post-fader"}, "threshold_db": -40, "depth_db": 10, "attack_ms": 5, "hold_ms": 100, "release_ms": 300}"#,
        )
        .unwrap();
        assert!(bad.validate(2, 96).unwrap_err().contains("own signal"));
        assert_eq!(
            serde_json::to_value(Tap::After("eq".into())).unwrap(),
            serde_json::json!({"after": "eq"})
        );
        assert_eq!(
            serde_json::from_str::<Tap>("\"pre-eq\"").unwrap(),
            Tap::PreEq
        );
    }

    #[test]
    fn tap_formats_and_ids() {
        let mut mix = Mix::default();
        mix.strips.push(strip("strip-1", Format::Mono));
        mix.buses.push(bus("bus-1", Format::Surround51));
        assert_eq!(
            mix.tap_format("strip-1", &Tap::PostFader),
            Some(Format::Mono)
        );
        assert_eq!(
            mix.tap_format("strip-1", &Tap::PostPan),
            Some(Format::Stereo)
        );
        assert_eq!(
            mix.tap_format("bus-1", &Tap::PostFader),
            Some(Format::Surround51)
        );
        assert_eq!(mix.next_id("strip"), "strip-2");
        assert_eq!(mix.next_id("bus"), "bus-2");
        // The taps a source offers: a bus has no input or post-pan.
        let names = |id: &str| -> Vec<String> {
            mix.taps(id)
                .iter()
                .map(|t| serde_json::to_value(t).unwrap().to_string())
                .collect()
        };
        assert_eq!(names("strip-1").len(), 8);
        assert!(!names("bus-1")
            .iter()
            .any(|t| t.contains("input") || t.contains("post-pan")));
        assert_eq!(names("bus-1").len(), 6);
        assert!(names("nope").is_empty());
        mix.sends.push(send("strip-1", "bus-1"));
        mix.remove_signal("bus-1");
        assert!(mix.sends.is_empty() && mix.buses.is_empty());
    }

    /// C9: deleting a signal takes it out of everything that names it.
    #[test]
    fn deleting_a_signal_removes_its_references() {
        use serde_json::json;
        let mut mix = Mix::default();
        mix.strips.push(strip("vox", Format::Mono));
        mix.strips.push(strip("gtr", Format::Mono));
        mix.buses.push(bus("main", Format::Stereo));
        mix.sends.push(send("vox", "main"));
        mix.sends.push(send("gtr", "main"));
        mix.vcas.push(
            serde_json::from_value(json!({"id": "v", "name": "V", "members": ["vox", "gtr"]}))
                .unwrap(),
        );
        mix.mute_groups.push(
            serde_json::from_value(json!({"id": "g", "name": "G", "members": ["vox"]})).unwrap(),
        );
        mix.layouts.push(
            serde_json::from_value(
                json!({"name": "L", "pages": [{"name": "P", "signals": ["vox", "main"]}]}),
            )
            .unwrap(),
        );
        mix.control_room.monitors.push(
            serde_json::from_value(
                json!({"id": "pfl", "name": "PFL", "format": "stereo", "source": {"signal": "vox"}}),
            )
            .unwrap(),
        );
        mix.control_room.sources = vec![
            serde_json::from_value(json!({"signal": "vox"})).unwrap(),
            serde_json::from_value(json!({"signal": "main"})).unwrap(),
        ];
        let t = &mut mix.control_room.talkback;
        t.mics.push(
            serde_json::from_value(json!({"id": "tb", "name": "TB", "input": 1, "channel": 1}))
                .unwrap(),
        );
        t.destinations.push(
            serde_json::from_value(
                json!({"id": "ifb", "name": "IFB", "bus": "main", "return": {"signal": "vox"}}),
            )
            .unwrap(),
        );
        // Keys on vox: gtr's compressor and ducker.
        let node = |v| serde_json::from_value::<crate::mix::chain::Proc>(v).unwrap();
        mix.strips[1].chain.push(node(json!({
            "id": "comp", "type": "compressor", "threshold_db": -20.0, "ratio": 4.0,
            "knee_db": 0.0, "attack_ms": 5.0, "release_ms": 100.0, "makeup_db": 0.0,
            "detector": "peak", "key": {"signal": "vox", "tap": "post-fader"}})));
        mix.strips[1].chain.push(node(json!({
            "id": "duck", "type": "ducker", "key": {"signal": "vox", "tap": "post-fader"},
            "threshold_db": -40.0, "depth_db": 10.0, "attack_ms": 5.0, "hold_ms": 100.0,
            "release_ms": 200.0})));
        assert_eq!(mix.validate(1, 48), Ok(()));
        mix.remove_signal("vox");
        assert_eq!(mix.validate(1, 48), Ok(()));
        assert_eq!(mix.sends.len(), 1);
        assert_eq!(mix.vcas[0].members, ["gtr"]);
        assert!(mix.mute_groups[0].members.is_empty());
        // Its place in the bank stays, empty (D5).
        assert_eq!(mix.layouts[0].pages[0].signals, [None, Some("main".into())]);
        assert_eq!(mix.control_room.monitors[0].source, None);
        assert_eq!(mix.control_room.sources.len(), 1, "main stays");
        assert_eq!(mix.control_room.talkback.destinations[0].return_feed, None);
        assert_eq!(
            mix.strips[0].chain[0].kind.key(),
            None,
            "the compressor keys itself"
        );
        assert_eq!(
            mix.strips[0].chain[1].kind.key().unwrap().signal,
            "",
            "the ducker hears nothing"
        );
        // Deleting main takes its talkback destination.
        mix.remove_signal("main");
        assert!(mix.control_room.talkback.destinations.is_empty());
        assert_eq!(mix.validate(1, 48), Ok(()));
    }

    /// C12: sends into a subgroup are taken post-pan at 0 dB.
    #[test]
    fn subgroup_sends_are_locked() {
        let mut mix = Mix::default();
        mix.strips.push(strip("vox", Format::Mono));
        mix.buses.push(bus("sub", Format::Stereo));
        mix.buses.push(bus("main", Format::Stereo));
        mix.sends.push(Send {
            tap: Tap::PreFader,
            gain_db: Db(-12.0),
            ..send("vox", "sub")
        });
        mix.sends.push(Send {
            gain_db: Db(-3.0),
            ..send("sub", "main")
        });
        assert_eq!(mix.all_sends(), mix.sends);
        mix.buses[0].subgroup = true;
        let all = mix.all_sends();
        assert_eq!((&all[0].tap, all[0].gain_db), (&Tap::PostPan, Db(0.0)));
        assert_eq!(all[1], mix.sends[1], "sends out of a subgroup are free");
        // Stored as heard, and kept so when the flag is cleared.
        mix.lock_subgroup_sends();
        assert_eq!(mix.sends, all);
        mix.buses[0].subgroup = false;
        mix.lock_subgroup_sends();
        assert_eq!(mix.all_sends(), all);
        let json = serde_json::to_value(&mix.buses[1]).unwrap();
        assert!(json.get("subgroup").is_none(), "not written while off");
    }

    /// D1 (1.7.0): a 1.6 show's subgroup and mix-minus get their type; the
    /// type is written and read back; `subgroup` follows it.
    #[test]
    fn bus_types_settle_from_older_shows() {
        let old = serde_json::json!([
            {"id": "a", "name": "A", "format": "stereo", "fader_db": 0.0, "mute": false},
            {"id": "s", "name": "S", "format": "stereo", "fader_db": 0.0, "mute": false, "subgroup": true},
            {"id": "m", "name": "M", "format": "stereo", "fader_db": 0.0, "mute": false, "minus": {"of": "a"}},
            {"id": "x", "name": "X", "format": "mono", "fader_db": 0.0, "mute": false, "type": "matrix"}
        ]);
        let mut mix = Mix {
            buses: serde_json::from_value(old).unwrap(),
            ..Mix::default()
        };
        assert_eq!(mix.buses[0].bus_type(), BusType::Main, "none yet: main");
        mix.settle_bus_types();
        let types: Vec<BusType> = mix.buses.iter().map(|b| b.bus_type()).collect();
        assert_eq!(
            types,
            [
                BusType::Main,
                BusType::Subgroup,
                BusType::Minus,
                BusType::Matrix
            ]
        );
        // Written with its type; a subgroup also with the flag (1.6 reads that).
        let json = serde_json::to_value(&mix.buses).unwrap();
        assert_eq!(json[0]["type"], "main");
        assert_eq!(
            (&json[1]["type"], &json[1]["subgroup"]),
            (&serde_json::json!("subgroup"), &serde_json::json!(true))
        );
        let back: Vec<Bus> = serde_json::from_value(json).unwrap();
        assert_eq!(back, mix.buses);
        // The type wins over the flag; aux, matrix and minus are labels.
        mix.buses[1].kind = Some(BusType::Aux);
        mix.buses[2].kind = Some(BusType::Main);
        mix.settle_bus_types();
        assert!(!mix.buses[1].subgroup);
        assert!(mix.buses[2].minus.is_some(), "the mix-minus stays");
        assert_eq!(mix.buses[2].bus_type(), BusType::Main);
        let bad = serde_json::json!({"id": "b", "name": "B", "format": "mono", "fader_db": 0.0, "mute": false, "type": "sum"});
        assert!(serde_json::from_value::<Bus>(bad).is_err());
    }

    /// A 1.4.x show's mix loads; written back it has no 1.5 fields (no `pan`,
    /// no output `tap`), so 1.4 can still read it. A 1.5 mix with a leveler,
    /// a send pan and an output tap goes through JSON unchanged.
    #[test]
    fn shows_of_1_4_and_1_5_round_trip() {
        let old = r#"{
            "strips": [{"id": "vox", "name": "Vox", "format": "mono", "patch": [{"input": 1, "channel": 1}],
                "trim_db": 0, "polarity": [false], "fader_db": 0, "mute": false, "pan": 0, "width": 1,
                "chain": [{"id": "comp", "type": "compressor", "threshold_db": -20, "ratio": 3, "knee_db": 6,
                    "attack_ms": 10, "release_ms": 150, "makeup_db": 0, "detector": "rms"}]}],
            "buses": [{"id": "main", "name": "Main", "format": "5.1", "fader_db": 0, "mute": false, "chain": []}],
            "sends": [{"from": "vox", "to": "main", "tap": "post-pan", "gain_db": 0, "mute": false, "phase": false}],
            "outputs": [{"signal": "main", "format": null, "commit_samples": null}]
        }"#;
        let mix: Mix = serde_json::from_str(old).unwrap();
        assert_eq!(mix.validate(2, 96), Ok(()));
        let back = serde_json::to_value(&mix).unwrap();
        assert!(back["sends"][0].get("pan").is_none());
        assert!(back["outputs"][0].get("tap").is_none());
        assert_eq!(serde_json::from_value::<Mix>(back).unwrap(), mix);

        let mut new = mix.clone();
        new.buses[0].chain = serde_json::from_str(
            r#"[{"id": "lev", "type": "leveler", "target_lufs": -23, "max_gain_db": 9, "max_cut_db": 9, "speed_db_per_s": 1, "gate_lufs": -50}]"#,
        )
        .unwrap();
        match &new.buses[0].chain[0].kind {
            super::super::chain::ProcKind::Leveler {
                limiter,
                ceiling_db,
                ..
            } => assert!(*limiter && *ceiling_db == -1.0),
            _ => unreachable!(),
        }
        new.sends[0].pan = Some(SendPan {
            azimuth_deg: -110.0,
            spread_pct: 20.0,
            divergence_pct: 0.0,
            lfe_db: super::super::chain::LFE_OFF_DB,
        });
        new.outputs[0].tap = Some(Tap::PreFader);
        assert_eq!(new.validate(2, 96), Ok(()));
        let json = serde_json::to_string(&new).unwrap();
        assert_eq!(serde_json::from_str::<Mix>(&json).unwrap(), new);
    }
}
