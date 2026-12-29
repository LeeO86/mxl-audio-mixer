//! MXL domains (G2): the domains visible below the scan path (mirrors
//! included) and the mixer's own output domain.

use std::path::{Path, PathBuf};

use uuid::Uuid;

/// A domain with a readable `domain_def.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Domain {
    pub id: Uuid,
    pub label: String,
    pub path: PathBuf,
}

fn read_def(dir: &Path) -> Option<Domain> {
    match read_existing(dir) {
        Existing::Valid(d) => Some(d),
        _ => None,
    }
}

/// `domain_def.json` read once: missing, readable, or there but unusable (why).
enum Existing {
    Missing,
    Valid(Domain),
    Invalid(String),
}

fn read_existing(dir: &Path) -> Existing {
    let path = dir.join("domain_def.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Existing::Missing,
        Err(e) => return Existing::Invalid(format!("cannot read {}: {e}", path.display())),
    };
    let parsed = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|def| {
            Some(Domain {
                id: def["id"].as_str()?.trim().parse().ok()?,
                label: def["label"].as_str().unwrap_or_default().to_string(),
                path: dir.to_path_buf(),
            })
        });
    parsed.map_or_else(
        || {
            Existing::Invalid(format!(
                "{} is not a valid domain definition",
                path.display()
            ))
        },
        Existing::Valid,
    )
}

/// The id of the domain in `dir`, when there is one.
pub fn id_of(dir: &Path) -> Option<Uuid> {
    read_def(dir).map(|d| d.id)
}

/// Every child of `scan_path` with a `domain_def.json`, plus `own`. A domain id
/// seen twice keeps its first directory (sorted by path).
pub fn scan(scan_path: &Path, own: &Path) -> Vec<Domain> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(scan_path)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect()
        })
        .unwrap_or_default();
    if !dirs.iter().any(|d| d == own) {
        dirs.push(own.to_path_buf());
    }
    dirs.sort();
    let mut found: Vec<Domain> = Vec::new();
    for dir in dirs {
        if let Some(domain) = read_def(&dir) {
            if !found.iter().any(|d| d.id == domain.id) {
                found.push(domain);
            }
        }
    }
    found
}

/// The directories directly below `root` whose domain id is `id`, sorted by path.
pub fn with_id(root: &Path, id: Uuid) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| read_def(p).is_some_and(|d| d.id == id))
                .collect()
        })
        .unwrap_or_default();
    dirs.sort();
    dirs
}

/// The own output domain after [`ensure_output_domain`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputDomain {
    /// The id in force: the configured one, or the one an existing
    /// `domain_def.json` already has.
    pub id: Uuid,
    /// This call wrote `domain_def.json`.
    pub created: bool,
    /// `domain_def.json` had another id than the configured one: the domain is
    /// not this instance's to remove (`MXL_CLEANUP_ON_EXIT` leaves it).
    pub foreign: bool,
}

/// Create the own output domain once (G2). An existing `domain_def.json` is never
/// overwritten: with another id, that id is kept and a warning logged.
/// `options.json` is written only when missing. Both appear atomically and only
/// once, also when several processes create the same domain at the same time
/// (the test tone writers do).
pub fn ensure_output_domain(
    dir: &Path,
    id: Uuid,
    label: &str,
    history_ns: u64,
) -> Result<OutputDomain, String> {
    if dir.parent().is_none() {
        return Err(format!("{} cannot be an output domain", dir.display()));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let def = dir.join("domain_def.json");
    // One read decides: a definition that appears between two checks (another
    // writer creating the domain) must not look invalid.
    let existing = match read_existing(dir) {
        Existing::Valid(existing) => existing,
        Existing::Invalid(why) => return Err(why),
        Existing::Missing => {
            let body = serde_json::json!({
                "id": id.to_string(),
                "label": label,
                "description": format!("{label} MXL audio mixer output domain"),
                "tags": {}
            });
            if write_new(&def, &serde_json::to_vec_pretty(&body).unwrap_or_default())? {
                return finish(
                    dir,
                    history_ns,
                    OutputDomain {
                        id,
                        created: true,
                        foreign: false,
                    },
                );
            }
            // Another process wrote it first.
            match read_existing(dir) {
                Existing::Valid(existing) => existing,
                Existing::Invalid(why) => return Err(why),
                Existing::Missing => return Err(format!("{} disappeared", def.display())),
            }
        }
    };
    let foreign = existing.id != id;
    if foreign {
        tracing::error!(
            "{} already has id {}, not {id}; keeping {} and not overwriting it",
            def.display(),
            existing.id,
            existing.id
        );
    }
    finish(
        dir,
        history_ns,
        OutputDomain {
            id: existing.id,
            created: false,
            foreign,
        },
    )
}

fn finish(dir: &Path, history_ns: u64, domain: OutputDomain) -> Result<OutputDomain, String> {
    let options = dir.join("options.json");
    if !options.exists() {
        let body = serde_json::json!({"urn:x-mxl:option:history_duration/v1.0": history_ns});
        write_new(&options, body.to_string().as_bytes())?;
    }
    Ok(domain)
}

/// Write `path` only if it does not exist: a private temporary file, then a hard
/// link (which never replaces a file). `false` when another writer was first.
fn write_new(path: &Path, bytes: &[u8]) -> Result<bool, String> {
    use std::io::Write;
    // A random name, created exclusively: two writers (two pods, each pid 1)
    // never share a temporary file.
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = path.with_file_name(format!(".{name}.{}.tmp", Uuid::new_v4().simple()));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .and_then(|mut f| f.write_all(bytes));
    let linked = written.and_then(|()| std::fs::hard_link(&tmp, path));
    let _ = std::fs::remove_file(&tmp);
    match linked {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(format!("write {}: {e}", path.display())),
    }
}

/// `dir` is a direct child of `scan_path` (G2, I5): the only kind of directory
/// the mixer creates as its domain or removes.
pub fn is_child_of(dir: &Path, scan_path: &Path) -> bool {
    dir.is_absolute()
        && matches!(
            dir.components().next_back(),
            Some(std::path::Component::Normal(_))
        )
        && dir.parent() == Some(scan_path)
}

/// `MXL_DOMAIN_SCAN_PATH` must be an existing directory: the platform mounts it
/// (hostPath); without it the domain would land in the container's own files.
pub fn check_scan_path(scan_path: &Path) -> Result<(), String> {
    match std::fs::metadata(scan_path) {
        Ok(m) if m.is_dir() => Ok(()),
        Ok(_) => Err(format!(
            "MXL_DOMAIN_SCAN_PATH {} is not a directory",
            scan_path.display()
        )),
        Err(e) => Err(format!("MXL_DOMAIN_SCAN_PATH {}: {e}", scan_path.display())),
    }
}

/// Whether a process writes a flow of the domain: libmxl's writers hold a shared
/// lock on the flow's data file, readers none. Own writers must be closed first.
pub fn has_active_writer(dir: &Path) -> bool {
    use std::os::fd::AsRawFd;
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "mxl-flow"))
            .filter_map(|p| std::fs::File::open(p.join("data")).ok())
            // SAFETY: plain system call on an open descriptor; closing it unlocks.
            .any(|f| unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0)
    })
}

/// Remove a flow of the domain `id` in `dir` that nobody writes. `false`: it is not
/// there, a process holds its lock, or the directory is another domain by now.
pub fn remove_dead_flow(dir: &Path, id: Uuid, flow: Uuid) -> bool {
    use std::os::fd::AsRawFd;
    let path = dir.join(format!("{flow}.mxl-flow"));
    let Ok(data) = std::fs::File::open(path.join("data")) else {
        return false;
    };
    id_of(dir) == Some(id)
        // SAFETY: plain system call on an open descriptor; closing it unlocks.
        && unsafe { libc::flock(data.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0
        && std::fs::remove_dir_all(&path).is_ok()
}

/// Remove the own output domain (G8 with `MXL_CLEANUP_ON_EXIT`). Refuses
/// anything but a direct child of the scan path, a directory that has another
/// domain id by now, and one with another domain inside.
pub fn remove_output_domain(dir: &Path, scan_path: &Path, id: Uuid) -> Result<(), String> {
    if !is_child_of(dir, scan_path) {
        return Err(format!(
            "refusing to remove {}: not a directory directly below {}",
            dir.display(),
            scan_path.display()
        ));
    }
    match read_existing(dir) {
        Existing::Valid(d) if d.id != id => {
            return Err(format!(
                "refusing to remove {}: its domain id is {}, not {id}",
                dir.display(),
                d.id
            ))
        }
        Existing::Invalid(why) => return Err(format!("refusing to remove it: {why}")),
        _ => {}
    }
    let inner = std::fs::read_dir(dir).ok().and_then(|entries| {
        entries
            .flatten()
            .map(|e| e.path())
            .find(|p| p.join("domain_def.json").exists())
    });
    if let Some(inner) = inner {
        return Err(format!(
            "refusing to remove {}: {} is a domain",
            dir.display(),
            inner.display()
        ));
    }
    match std::fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("remove {}: {e}", dir.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_domain_is_created_once_and_never_overwritten() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("mixer-1");
        let id = Uuid::new_v4();
        assert_eq!(
            ensure_output_domain(&dir, id, "Mixer", 200_000_000).unwrap(),
            OutputDomain {
                id,
                created: true,
                foreign: false
            }
        );
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .filter(|n| n.to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        let def: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("domain_def.json")).unwrap())
                .unwrap();
        for key in ["id", "label", "description", "tags"] {
            assert!(def.get(key).is_some(), "{key}");
        }
        let again = ensure_output_domain(&dir, id, "Mixer", 1).unwrap();
        assert!(!again.created && !again.foreign);
        assert!(std::fs::read_to_string(dir.join("options.json"))
            .unwrap()
            .contains("200000000"));
        // Another configured id: the existing one is kept, the file untouched.
        let before = std::fs::read_to_string(dir.join("domain_def.json")).unwrap();
        assert_eq!(
            ensure_output_domain(&dir, Uuid::new_v4(), "Other", 1).unwrap(),
            OutputDomain {
                id,
                created: false,
                foreign: true
            }
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("domain_def.json")).unwrap(),
            before
        );
        // An unreadable definition is an error, not overwritten.
        let bad = root.path().join("mixer-bad");
        std::fs::create_dir_all(&bad).unwrap();
        std::fs::write(bad.join("domain_def.json"), "{").unwrap();
        let e = ensure_output_domain(&bad, id, "Mixer", 1).unwrap_err();
        assert!(e.contains("not a valid domain definition"), "{e}");
        assert_eq!(
            std::fs::read_to_string(bad.join("domain_def.json")).unwrap(),
            "{"
        );
    }

    #[test]
    fn scan_includes_mirrors_and_own() {
        let root = tempfile::tempdir().unwrap();
        let mirror = root.path().join("mirror-studio");
        std::fs::create_dir_all(&mirror).unwrap();
        let mid = Uuid::new_v4();
        std::fs::write(
            mirror.join("domain_def.json"),
            format!(r#"{{"id":"{mid}","label":"m","description":"d","tags":{{}}}}"#),
        )
        .unwrap();
        std::fs::create_dir_all(root.path().join("junk")).unwrap();
        let own = root.path().join("mixer-x");
        let oid = Uuid::new_v4();
        ensure_output_domain(&own, oid, "Mixer", 1).unwrap();
        let found = scan(root.path(), &own);
        assert_eq!(found.len(), 2);
        assert!(found.iter().any(|d| d.id == mid) && found.iter().any(|d| d.id == oid));
        remove_output_domain(&own, root.path(), oid).unwrap();
        assert!(!own.exists());
        assert!(remove_output_domain(root.path(), root.path(), oid).is_err());
        // Only a direct child of the scan path is ever removed.
        let nested = root.path().join("a").join("b");
        std::fs::create_dir_all(&nested).unwrap();
        assert!(remove_output_domain(&nested, root.path(), oid).is_err());
        assert!(remove_output_domain(root.path().parent().unwrap(), root.path(), oid).is_err());
        assert!(remove_output_domain(Path::new("relative"), Path::new(""), oid).is_err());
        assert!(nested.exists());
    }

    #[test]
    fn only_the_own_domain_is_removed_and_a_domain_id_can_be_there_twice() {
        let root = tempfile::tempdir().unwrap();
        let (id, other) = (Uuid::new_v4(), Uuid::new_v4());
        let (a, b) = (root.path().join("a"), root.path().join("b"));
        for (dir, id) in [(&a, id), (&b, id), (&root.path().join("c"), other)] {
            ensure_output_domain(dir, id, "x", 1).unwrap();
        }
        assert_eq!(with_id(root.path(), id), [a.clone(), b.clone()]);
        // Another id by now, or a domain inside: it stays.
        assert!(remove_output_domain(&a, root.path(), other).is_err());
        ensure_output_domain(&a.join("inner"), other, "x", 1).unwrap();
        assert!(remove_output_domain(&a, root.path(), id).is_err());
        assert!(a.join("inner/domain_def.json").exists());
        remove_output_domain(&b, root.path(), id).unwrap();
        assert!(!b.exists());
    }

    #[test]
    fn an_active_writer_is_seen_by_its_lock() {
        use std::os::fd::AsRawFd;
        let root = tempfile::tempdir().unwrap();
        assert!(!has_active_writer(&root.path().join("missing")));
        let flow = root.path().join("a.mxl-flow");
        std::fs::create_dir(&flow).unwrap();
        let data = std::fs::File::create(flow.join("data")).unwrap();
        assert!(!has_active_writer(root.path()));
        // SAFETY: plain system call on an open descriptor.
        assert_eq!(unsafe { libc::flock(data.as_raw_fd(), libc::LOCK_SH) }, 0);
        assert!(has_active_writer(root.path()));
        drop(data);
        assert!(!has_active_writer(root.path()));
    }

    #[test]
    fn only_a_dead_flow_of_the_own_domain_is_removed() {
        use std::os::fd::AsRawFd;
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("mixer-1");
        let (id, flow) = (Uuid::new_v4(), Uuid::new_v4());
        ensure_output_domain(&dir, id, "Mixer", 1).unwrap();
        assert!(!remove_dead_flow(&dir, id, flow));
        let path = dir.join(format!("{flow}.mxl-flow"));
        std::fs::create_dir(&path).unwrap();
        let data = std::fs::File::create(path.join("data")).unwrap();
        assert!(!remove_dead_flow(&dir, Uuid::new_v4(), flow));
        // SAFETY: plain system call on an open descriptor.
        assert_eq!(unsafe { libc::flock(data.as_raw_fd(), libc::LOCK_SH) }, 0);
        assert!(
            !remove_dead_flow(&dir, id, flow),
            "another process writes it"
        );
        drop(data);
        assert!(remove_dead_flow(&dir, id, flow) && !path.exists());
    }

    #[test]
    fn writers_creating_one_domain_at_once_all_succeed() {
        // The integration tests start several tone writers on one new domain;
        // one used to read the other's half-written domain_def.json and exit.
        for _ in 0..20 {
            let root = tempfile::tempdir().unwrap();
            let dir = root.path().join("tones");
            let id = Uuid::new_v4();
            let results: Vec<_> = std::thread::scope(|s| {
                let handles: Vec<_> = (0..8)
                    .map(|_| s.spawn(|| ensure_output_domain(&dir, id, "tones", 1)))
                    .collect();
                handles.into_iter().map(|h| h.join().unwrap()).collect()
            });
            assert!(results
                .iter()
                .all(|r| r.as_ref().is_ok_and(|d| d.id == id && !d.foreign)));
            assert_eq!(
                results
                    .iter()
                    .filter(|r| r.as_ref().unwrap().created)
                    .count(),
                1
            );
            assert_eq!(read_def(&dir).unwrap().id, id);
            assert!(dir.join("options.json").exists());
        }
    }

    #[test]
    fn read_and_write_errors_are_reported() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return; // root reads and writes regardless of the mode bits
        }
        let root = tempfile::tempdir().unwrap();
        // An unreadable domain_def.json: the real error, not "not valid".
        let dir = root.path().join("locked");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("domain_def.json"), "{}").unwrap();
        std::fs::set_permissions(
            dir.join("domain_def.json"),
            std::fs::Permissions::from_mode(0o000),
        )
        .unwrap();
        let e = ensure_output_domain(&dir, Uuid::new_v4(), "Mixer", 1).unwrap_err();
        assert!(e.contains("cannot read") && e.contains("ermission"), "{e}");
        // options.json cannot be written (a read-only directory).
        let dir = root.path().join("half");
        std::fs::create_dir_all(&dir).unwrap();
        let domain = OutputDomain {
            id: Uuid::new_v4(),
            created: true,
            foreign: false,
        };
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let e = finish(&dir, 1, domain).unwrap_err();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(e.contains("options.json"), "{e}");
    }

    #[test]
    fn the_scan_path_must_be_a_directory() {
        let root = tempfile::tempdir().unwrap();
        assert!(check_scan_path(root.path()).is_ok());
        assert!(check_scan_path(&root.path().join("missing")).is_err());
        let file = root.path().join("file");
        std::fs::write(&file, "").unwrap();
        assert!(check_scan_path(&file)
            .unwrap_err()
            .contains("not a directory"));
    }

    #[test]
    fn a_domain_is_a_direct_child_of_the_scan_path() {
        let scan = Path::new("/Volumes/mxl");
        assert!(is_child_of(Path::new("/Volumes/mxl/mix1"), scan));
        assert!(is_child_of(
            Path::new("/Volumes/mxl/mix1/"),
            Path::new("/Volumes/mxl/")
        ));
        for bad in [
            "/Volumes/mxl",
            "/Volumes",
            "/",
            "/Volumes/mxl/a/b",
            "/Volumes/mxl/..",
            "/Volumes/mxl/a/..",
            "/Volumes/other/mix1",
            "mix1",
            "Volumes/mxl/mix1",
        ] {
            assert!(!is_child_of(Path::new(bad), scan), "{bad}");
        }
    }
}
