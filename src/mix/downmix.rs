//! Named down-mix settings (C8, 1.6.0): a gain matrix for every pair of
//! formats, as rows of the narrower format's channels and columns of the wider
//! one's. The matrix of a pair starts from the reference rules of the owner's
//! `downmix.json` (`assets/downmix.json`) and may be edited cell by cell; the
//! edited matrices are stored, the others computed.
//!
//! The rules give each source channel a list of alternatives, each a set of
//! target channels with their gains: the first alternative whose channels the
//! target format all has is taken (a channel without one is dropped). The
//! mixer's 5.1 surrounds Ls / Rs are the rules' Lrs / Rrs, mono M is C.
//!
//! A set applies where a wider format meets one that lacks some of its
//! channels (not from mono, nor stereo into mono: the pan law and the
//! stereo-to-mono sum stay); a mix without sets keeps the parametric down-mix
//! of 1.4 ([`super::format::Downmix`]), so a show of 1.5 sounds as before.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use super::format::Format;
use super::model::Db;

/// The reference, verbatim.
pub const REFERENCE_JSON: &str = include_str!("../../assets/downmix.json");

/// Which rules of `downmix.json` a set starts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Rules {
    /// `Downmix`.
    #[default]
    Reference,
    /// `Downmix` with `Downmix_Surround_To_Side` (the 5.1 surrounds to the sides).
    SurroundToSide,
    /// `Downmix` with `Downmix_Surround_To_SideAndRear` (to sides and rears).
    SurroundToSideAndRear,
}

impl Rules {
    pub const ALL: [Rules; 3] = [
        Rules::Reference,
        Rules::SurroundToSide,
        Rules::SurroundToSideAndRear,
    ];

    fn section(self) -> Option<&'static str> {
        match self {
            Rules::Reference => None,
            Rules::SurroundToSide => Some("Downmix_Surround_To_Side"),
            Rules::SurroundToSideAndRear => Some("Downmix_Surround_To_SideAndRear"),
        }
    }
}

/// One edited matrix of a set: `gains_db[row][column]`, rows the channels of
/// `to`, columns those of `from`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Matrix {
    pub from: Format,
    pub to: Format,
    pub gains_db: Vec<Vec<Db>>,
}

/// A named down-mix setting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DownmixSet {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub rules: Rules,
    /// Scale a down-mix so that no output channel sums to more than unity.
    #[serde(default)]
    pub normalise: bool,
    /// The edited matrices; every other pair follows `rules`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matrices: Vec<Matrix>,
}

/// Highest gain of a matrix cell.
pub const MAX_CELL_DB: f64 = 10.0;

impl DownmixSet {
    /// The set a new show starts with: the reference.
    pub fn reference() -> Self {
        Self {
            id: "reference".into(),
            name: "Reference".into(),
            rules: Rules::Reference,
            normalise: false,
            matrices: Vec::new(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let at = |e: String| format!("downmix {}: {e}", self.id);
        super::model::check_id(&self.id).map_err(at)?;
        if self.name.trim().is_empty() || self.name.len() > 64 {
            return Err(at("name: 1 to 64 characters".into()));
        }
        let mut pairs = std::collections::BTreeSet::new();
        for m in &self.matrices {
            let pair = (
                m.from.channels(),
                m.to.channels(),
                format!("{:?}{:?}", m.from, m.to),
            );
            if !pairs.insert(pair) {
                return Err(at(format!("two matrices for {:?} to {:?}", m.from, m.to)));
            }
            if !applies(m.from, m.to) {
                return Err(at(format!("{:?} to {:?} is no down-mix", m.from, m.to)));
            }
            if m.gains_db.len() != m.to.channels()
                || m.gains_db.iter().any(|r| r.len() != m.from.channels())
            {
                return Err(at(format!(
                    "the {:?} to {:?} matrix has {} rows of {} gains",
                    m.from,
                    m.to,
                    m.to.channels(),
                    m.from.channels()
                )));
            }
            for g in m.gains_db.iter().flatten() {
                if *g != Db::MINUS_INF && !(-60.0..=MAX_CELL_DB).contains(&g.0) {
                    return Err(at(format!("gains are -inf or -60 to {MAX_CELL_DB} dB")));
                }
            }
        }
        Ok(())
    }

    /// The matrix from `src` to `dst` (row-major, `dst` rows), linear gains:
    /// the edited one or the rules'.
    pub fn matrix(&self, src: Format, dst: Format) -> Vec<f64> {
        let mut m = match self.matrices.iter().find(|m| m.from == src && m.to == dst) {
            Some(m) => m.gains_db.iter().flatten().map(|g| gain(*g)).collect(),
            None => rules_matrix(self.rules, src, dst),
        };
        if self.normalise {
            let columns = src.channels();
            let most = m
                .chunks(columns)
                .map(|row| row.iter().map(|g| g.abs()).sum::<f64>())
                .fold(0f64, f64::max);
            if most > 1.0 {
                m.iter_mut().for_each(|g| *g /= most);
            }
        }
        m
    }
}

/// Whether a set maps `src` into `dst`: `dst` lacks a channel of `src`, and
/// neither the pan law (from mono) nor the stereo-to-mono sum does it.
pub fn applies(src: Format, dst: Format) -> bool {
    !matches!(
        (src, dst),
        (Format::Mono, _) | (Format::Stereo, Format::Mono)
    ) && src.labels().iter().any(|l| !dst.labels().contains(l))
}

/// −3 dB is 1/√2 exactly, as the parametric down-mix's (and BS.775's 0.7071).
fn gain(db: Db) -> f64 {
    if db.0 == -3.0 {
        std::f64::consts::FRAC_1_SQRT_2
    } else {
        db.gain()
    }
}

/// The rules' name of one of our channels.
fn rule_label(label: &str) -> &str {
    match label {
        "Ls" => "Lrs",
        "Rs" => "Rrs",
        "M" => "C",
        other => other,
    }
}

type Alternatives = Vec<BTreeMap<String, f64>>;

fn parsed() -> &'static BTreeMap<String, BTreeMap<String, Alternatives>> {
    static RULES: OnceLock<BTreeMap<String, BTreeMap<String, Alternatives>>> = OnceLock::new();
    RULES
        .get_or_init(|| serde_json::from_str(REFERENCE_JSON).expect("assets/downmix.json is valid"))
}

/// The alternatives of `label` under `rules`.
fn alternatives(rules: Rules, label: &str) -> &'static [BTreeMap<String, f64>] {
    let all = parsed();
    rules
        .section()
        .and_then(|s| all.get(s)?.get(label))
        .or_else(|| all.get("Downmix")?.get(label))
        .map_or(&[], Vec::as_slice)
}

/// The matrix of `rules` from `src` to `dst` (linear, row-major).
pub fn rules_matrix(rules: Rules, src: Format, dst: Format) -> Vec<f64> {
    let columns = src.channels();
    let index = |name: &str| dst.labels().iter().position(|l| rule_label(l) == name);
    let mut m = vec![0.0; dst.channels() * columns];
    for (s, label) in src.labels().iter().enumerate() {
        let take = alternatives(rules, rule_label(label))
            .iter()
            .find(|alt| alt.keys().all(|k| index(k).is_some()));
        for (k, db) in take.into_iter().flatten() {
            let d = index(k).expect("checked");
            m[d * columns + s] += gain(Db(*db));
        }
    }
    m
}

/// The set's matrix of a pair in dB, as the UI and the API show it.
pub fn matrix_db(set: &DownmixSet, src: Format, dst: Format) -> Vec<Vec<Db>> {
    let columns = src.channels();
    let m = DownmixSet {
        normalise: false,
        ..set.clone()
    }
    .matrix(src, dst);
    m.chunks(columns)
        .map(|row| {
            row.iter()
                .map(|g| {
                    if *g <= 0.0 {
                        Db::MINUS_INF
                    } else {
                        Db(20.0 * g.log10())
                    }
                })
                .collect()
        })
        .collect()
}

/// Every format, narrowest first.
const FORMATS: [Format; 7] = [
    Format::Mono,
    Format::Stereo,
    Format::Lcr,
    Format::Surround51,
    Format::Surround71,
    Format::Surround514,
    Format::Surround714,
];

/// A linear gain as a stored cell: off, or −60 to +10 dB.
fn cell(g: f64) -> Db {
    if g <= 0.0 {
        Db::MINUS_INF
    } else {
        let db = (20.0 * g.log10()).clamp(-60.0, MAX_CELL_DB);
        // Exactly −3 dB reads back as 1/√2 ([`gain`]): a gain of 10^(−3/20)
        // (the −3 dB stereo-to-mono sum) is kept one step below it.
        Db(if db == -3.0 {
            f64::from_bits(db.to_bits() + 1)
        } else {
            db
        })
    }
}

/// Every pair a set maps, each with `matrix(src, dst)` (linear) stored as an
/// edited matrix.
fn baked(matrix: impl Fn(Format, Format) -> Vec<f64>) -> Vec<Matrix> {
    let mut out = Vec::new();
    for src in FORMATS {
        for dst in FORMATS.into_iter().filter(|d| applies(src, *d)) {
            let m = matrix(src, dst);
            out.push(Matrix {
                from: src,
                to: dst,
                gains_db: m
                    .chunks(src.channels())
                    .map(|row| row.iter().map(|g| cell(*g)).collect())
                    .collect(),
            });
        }
    }
    out
}

/// The name of a parametric down-mix made a preset.
fn parametric_name(d: &super::format::Downmix) -> String {
    if d.is_default() {
        return "BS.775".into();
    }
    let level = |db: Db| {
        if db == Db::MINUS_INF {
            "off".to_string()
        } else {
            format!("{} dB", db.0)
        }
    };
    format!(
        "Centre {}, surrounds {}, LFE {}{}",
        level(d.centre_db),
        level(d.surround_db),
        level(d.lfe_db),
        if d.normalise { ", normalised" } else { "" }
    )
}

/// C8 (1.7.0): every down-mix is a named preset, the mix's default one of
/// them, and a bus, monitor or direct out picks another or none (the
/// default). What older shows hold is turned into presets that sound the
/// same:
///
/// - a mix without a default (its parametric BS.775 levels, a show of 1.5)
///   gets those levels as a preset, made its default;
/// - a bus or monitor with its own parametric levels (and no preset) gets a
///   preset of them (one per distinct set of levels);
/// - a preset that starts from the "surrounds to sides" rules or normalises
///   gets every matrix stored, from the reference rules without
///   normalisation (the options are gone from the UI);
/// - a preset named after the `downmix.json` file is named "Reference".
///
/// The parametric levels stay in the show file (1.5.1 reads them after a
/// rollback); this version no longer uses them where a preset is set.
/// Returns whether anything changed.
pub fn to_presets(mix: &mut super::Mix) -> bool {
    use super::format::{width_matrix_f64, Downmix, Laws};
    let mut changed = false;
    for set in &mut mix.settings.downmixes {
        if set.rules != Rules::Reference || set.normalise {
            let edited = set.clone();
            set.matrices = baked(|a, b| edited.matrix(a, b));
            set.rules = Rules::Reference;
            set.normalise = false;
            changed = true;
        }
        if set.name.contains("downmix.json") {
            set.name = set.name.replace("downmix.json", "Reference");
            changed = true;
        }
    }
    let base = Laws {
        pan: mix.settings.pan_law_db,
        mono_sum: mix.settings.mono_sum_db,
        ..Laws::default()
    };
    let mut made: Vec<(Downmix, String)> = Vec::new();
    let sets = &mut mix.settings.downmixes;
    let mut preset = |d: Downmix| -> String {
        if let Some((_, id)) = made.iter().find(|(m, _)| *m == d) {
            return id.clone();
        }
        let id = std::iter::once("parametric".to_string())
            .chain((2..).map(|n| format!("parametric-{n}")))
            .find(|id| sets.iter().all(|s| &s.id != id))
            .expect("a free id");
        let laws = base.with_downmix(Some(d));
        sets.push(DownmixSet {
            id: id.clone(),
            name: parametric_name(&d),
            rules: Rules::Reference,
            normalise: false,
            matrices: baked(|a, b| width_matrix_f64(a, b, &laws)),
        });
        made.push((d, id.clone()));
        id
    };
    if mix.settings.downmix_set.is_none() {
        mix.settings.downmix_set = Some(preset(mix.settings.downmix));
        changed = true;
    }
    for b in &mut mix.buses {
        if let (Some(d), None) = (b.downmix, &b.downmix_set) {
            b.downmix_set = Some(preset(d));
            changed = true;
        }
    }
    for m in &mut mix.control_room.monitors {
        if let (Some(d), None) = (m.downmix, &m.downmix_set) {
            m.downmix_set = Some(preset(d));
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(m: &[f64], src: Format, dst: Format, from: &str, to: &str) -> f64 {
        let s = src.labels().iter().position(|l| *l == from).unwrap();
        let d = dst.labels().iter().position(|l| *l == to).unwrap();
        m[d * src.channels() + s]
    }

    fn db(g: f64) -> f64 {
        20.0 * g.log10()
    }

    #[test]
    fn the_reference_follows_downmix_json() {
        let r = Rules::Reference;
        let m = rules_matrix(r, Format::Surround51, Format::Stereo);
        let (s, d) = (Format::Surround51, Format::Stereo);
        assert_eq!(at(&m, s, d, "L", "L"), 1.0);
        assert!((at(&m, s, d, "C", "L") - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
        assert!(
            (db(at(&m, s, d, "Ls", "L")) + 6.0206).abs() < 1e-3,
            "Lrs → L −6.02"
        );
        assert_eq!(at(&m, s, d, "Ls", "R"), 0.0);
        assert!((at(&m, s, d, "LFE", "L") - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
        // 7.1.4 into 5.1: sides to L and the surround at −3, heights to the front.
        let (s, d) = (Format::Surround714, Format::Surround51);
        let m = rules_matrix(r, s, d);
        assert!((db(at(&m, s, d, "Lss", "L")) + 3.0103).abs() < 1e-3);
        assert!((db(at(&m, s, d, "Lss", "Ls")) + 3.0103).abs() < 1e-3);
        assert_eq!(at(&m, s, d, "Lrs", "Ls"), 1.0);
        assert!((db(at(&m, s, d, "Ltf", "L")) + 3.0103).abs() < 1e-3);
        assert!((db(at(&m, s, d, "Ltr", "Ls")) + 3.0103).abs() < 1e-3);
        // Mono is C: L and R at −6.02, C at 0, LFE at 0.
        let (s, d) = (Format::Surround51, Format::Mono);
        let m = rules_matrix(r, s, d);
        assert!((at(&m, s, d, "L", "M") - 0.5).abs() < 1e-9);
        assert_eq!(at(&m, s, d, "C", "M"), 1.0);
        assert_eq!(at(&m, s, d, "LFE", "M"), 1.0);
        // 5.1 into 7.1: to the rears, or to the sides.
        let (s, d) = (Format::Surround51, Format::Surround71);
        assert_eq!(at(&rules_matrix(r, s, d), s, d, "Ls", "Lrs"), 1.0);
        let side = rules_matrix(Rules::SurroundToSide, s, d);
        assert_eq!(at(&side, s, d, "Ls", "Lss"), 1.0);
        assert_eq!(at(&side, s, d, "Ls", "Lrs"), 0.0);
        let both = rules_matrix(Rules::SurroundToSideAndRear, s, d);
        assert!((at(&both, s, d, "Ls", "Lss") - 0.5).abs() < 1e-9);
        assert!((at(&both, s, d, "Ls", "Lrs") - 0.5).abs() < 1e-9);
    }

    #[test]
    fn edited_matrices_win_and_are_checked() {
        let mut set = DownmixSet::reference();
        assert_eq!(set.validate(), Ok(()));
        let mut g = matrix_db(&set, Format::Surround51, Format::Stereo);
        assert!((g[0][4].0 + 6.0206).abs() < 1e-3);
        g[0][4] = Db(-3.0);
        set.matrices.push(Matrix {
            from: Format::Surround51,
            to: Format::Stereo,
            gains_db: g.clone(),
        });
        assert_eq!(set.validate(), Ok(()));
        let m = set.matrix(Format::Surround51, Format::Stereo);
        assert!((m[4] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
        set.matrices[0].gains_db.pop();
        assert!(set.validate().is_err());
        set.matrices[0].gains_db = g;
        set.matrices[0].to = Format::Surround71;
        assert!(set.validate().is_err(), "rows of the wrong format");
        assert!(!applies(Format::Stereo, Format::Surround51));
        assert!(!applies(Format::Stereo, Format::Mono));
        assert!(applies(Format::Surround51, Format::Surround71));
    }

    /// C8 (1.7.0): what an older show holds becomes presets that sound the
    /// same, for every pair of formats; once.
    #[test]
    fn older_down_mixes_become_presets_that_sound_the_same() {
        use crate::mix::format::{width_matrix, Downmix};
        use crate::mix::model::tests::{bus, strip};
        let mut m = crate::mix::Mix::default();
        m.strips.push(strip("film", Format::Surround714));
        m.settings.downmix = Downmix {
            centre_db: Db(-6.0),
            lfe_db: Db(0.0),
            normalise: true,
            ..Downmix::default()
        };
        m.buses.push(bus("mix", Format::Stereo));
        m.buses.push(bus("own", Format::Stereo));
        m.buses.push(bus("same", Format::Stereo));
        m.buses.push(bus("side", Format::Surround71));
        m.buses[1].downmix = Some(Downmix {
            surround_db: Db(-9.0),
            ..Downmix::default()
        });
        m.buses[2].downmix = m.buses[1].downmix;
        m.settings.downmixes.push(DownmixSet {
            id: "sts".into(),
            name: "downmix.json, surrounds to sides 2".into(),
            rules: Rules::SurroundToSide,
            normalise: true,
            matrices: Vec::new(),
        });
        m.buses[3].downmix_set = Some("sts".into());
        assert_eq!(m.validate(1, 48), Ok(()));
        let all = |m: &crate::mix::Mix| -> Vec<Vec<f32>> {
            let mut out = Vec::new();
            for id in ["mix", "own", "same", "side"] {
                let laws = m.laws_into(id);
                for a in FORMATS {
                    for b in FORMATS {
                        out.push(width_matrix(a, b, &laws));
                    }
                }
            }
            out
        };
        let before = all(&m);
        assert!(to_presets(&mut m));
        assert_eq!(m.validate(1, 48), Ok(()));
        let after = all(&m);
        for (x, y) in before.iter().zip(&after) {
            for (a, b) in x.iter().zip(y) {
                assert!((a - b).abs() < 1e-6, "{x:?} {y:?}");
            }
        }
        // The mix's levels are its default preset, the two equal bus levels one
        // preset, the rules and normalisation stored as matrices.
        let ids: Vec<&str> = m.settings.downmixes.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["sts", "parametric", "parametric-2"]);
        assert_eq!(m.settings.downmix_set.as_deref(), Some("parametric"));
        assert_eq!(m.buses[1].downmix_set.as_deref(), Some("parametric-2"));
        assert_eq!(m.buses[2].downmix_set.as_deref(), Some("parametric-2"));
        let sts = &m.settings.downmixes[0];
        assert!(sts.rules == Rules::Reference && !sts.normalise);
        assert_eq!(sts.name, "Reference, surrounds to sides 2");
        assert_eq!(
            m.settings.downmixes[1].name,
            "Centre -6 dB, surrounds -3 dB, LFE 0 dB, normalised"
        );
        assert!(!to_presets(&mut m), "once");
        // A fresh show: the reference, nothing to do.
        let mut fresh = crate::mix::Mix::fresh();
        assert!(!to_presets(&mut fresh));
        assert_eq!(fresh.settings.downmixes[0].name, "Reference");
    }
}
