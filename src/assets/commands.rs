//! Indexed system command assets (`$PATH` discovery, deduplication, version
//! probing, and availability checks).
//!
//! Data boundary: commands are strictly indexed (`managed = false`). shshelf
//! never copies or deletes system binaries.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::core::asset::{Asset, AssetData, AssetId, AssetStatus, CommandData};
use crate::model::{Exists, path_dirs, scan_path};
use crate::storage::repository::WorkspaceData;

/// Discover executable commands on `$PATH`, deduplicated by canonical path.
pub fn discover_commands(include_system: bool) -> Vec<Asset> {
    let dirs = path_dirs(include_system);
    discover_commands_in(&dirs)
}

/// Discover executable commands from explicit directories (used by tests to
/// stay independent of the host's `$PATH`).
pub fn discover_commands_in(dirs: &[PathBuf]) -> Vec<Asset> {
    let entries = scan_path(dirs);
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut out = Vec::new();

    for entry in entries {
        let canonical = std::fs::canonicalize(&entry.path).unwrap_or_else(|_| entry.path.clone());
        if !seen.insert(canonical.clone()) {
            continue;
        }
        let source = entry.path.parent().map(|p| p.display().to_string());
        let mut asset = Asset::new(
            AssetId::command(&canonical),
            entry.name.clone(),
            AssetData::Command(CommandData {
                executable_path: canonical,
                version: None,
                source,
            }),
        );
        asset.managed = false;
        asset.status = if entry.executable {
            AssetStatus::Ready
        } else {
            AssetStatus::Unavailable
        };
        out.push(asset);
    }

    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// Sync discovered commands into `WorkspaceData`, preserving existing user
/// metadata (description, category, tags, favorite, last_run, version).
/// Returns `(added, updated)`.
pub fn sync_commands(data: &mut WorkspaceData, discovered: Vec<Asset>) -> (usize, usize) {
    let mut added = 0;
    let mut updated = 0;

    for mut cmd in discovered {
        if let Some(prev) = data.asset(&cmd.id).cloned() {
            cmd.description = prev.description;
            cmd.category = prev.category;
            cmd.tags = prev.tags;
            cmd.favorite = prev.favorite;
            cmd.command = prev.command;
            cmd.env = prev.env;
            cmd.last_run = prev.last_run;
            cmd.param_history = prev.param_history;
            cmd.legacy_ids = prev.legacy_ids;
            cmd.created_at = prev.created_at;
            cmd.extra = prev.extra;
            if let (AssetData::Command(new_d), AssetData::Command(old_d)) =
                (&mut cmd.data, &prev.data)
            {
                if new_d.version.is_none() {
                    new_d.version = old_d.version.clone();
                }
            }
            if data.upsert_asset(cmd).is_ok() {
                updated += 1;
            }
        } else if data.create_asset(cmd).is_ok() {
            added += 1;
        }
    }

    (added, updated)
}

/// Check whether a command asset's executable is currently available using an
/// injected `Exists` predicate.
pub fn check_availability(asset: &mut Asset, exists: &dyn Exists) -> AssetStatus {
    let status = match &asset.data {
        AssetData::Command(d) => {
            let path_ok = d.executable_path.is_file()
                && std::fs::metadata(&d.executable_path)
                    .map(|m| crate::model::is_executable(&m))
                    .unwrap_or(false);
            if path_ok || exists.exists(&asset.name) {
                AssetStatus::Ready
            } else {
                AssetStatus::Unavailable
            }
        }
        _ => AssetStatus::Unknown,
    };
    asset.status = status;
    status
}

/// Best-effort version query by running `<executable> --version`. Returns the
/// first non-empty line of stdout (or stderr), trimmed. Never fails fatally.
pub fn probe_version(executable: &Path) -> Option<String> {
    let out = Command::new(executable).arg("--version").output().ok()?;
    let raw = if !out.stdout.is_empty() {
        String::from_utf8_lossy(&out.stdout)
    } else {
        String::from_utf8_lossy(&out.stderr)
    };
    parse_version_output(&raw)
}

/// Extract a concise single-line version string from command output.
pub fn parse_version_output(raw: &str) -> Option<String> {
    raw.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| {
            let mut s = line.to_string();
            if s.len() > 120 {
                s.truncate(120);
            }
            s
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    struct TempDirs {
        base: PathBuf,
        dir_a: PathBuf,
        dir_b: PathBuf,
    }

    impl TempDirs {
        fn new(name: &str) -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let base =
                std::env::temp_dir().join(format!("shshelf-cmd-{name}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            let dir_a = base.join("a");
            let dir_b = base.join("b");
            std::fs::create_dir_all(&dir_a).unwrap();
            std::fs::create_dir_all(&dir_b).unwrap();
            Self { base, dir_a, dir_b }
        }
    }

    impl Drop for TempDirs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.base);
        }
    }

    #[cfg(unix)]
    fn make_exec(path: &Path) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(path, "#!/bin/sh\necho v1\n").unwrap();
        let mut perm = std::fs::metadata(path).unwrap().permissions();
        perm.set_mode(0o755);
        std::fs::set_permissions(path, perm).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn discover_deduplicates_symlinks_and_preserves_metadata_on_sync() {
        let tmp = TempDirs::new("dedup");
        let bin = tmp.dir_a.join("mytool");
        make_exec(&bin);
        let link = tmp.dir_b.join("mytool-alias");
        std::os::unix::fs::symlink(&bin, &link).unwrap();

        let discovered = discover_commands_in(&[tmp.dir_a.clone(), tmp.dir_b.clone()]);
        assert_eq!(discovered.len(), 1);
        assert!(!discovered[0].managed);

        let mut data = WorkspaceData::new();
        let (added, updated) = sync_commands(&mut data, discovered.clone());
        assert_eq!((added, updated), (1, 0));

        let id = discovered[0].id.clone();
        data.set_asset_description(&id, "常用工具").unwrap();
        data.set_asset_favorite(&id, true).unwrap();

        let (added2, updated2) = sync_commands(&mut data, discovered);
        assert_eq!((added2, updated2), (0, 1));
        let kept = data.asset(&id).unwrap();
        assert_eq!(kept.description, "常用工具");
        assert!(kept.favorite);
    }

    #[test]
    fn availability_uses_injected_exists_and_version_parser_extracts_first_line() {
        let mut asset = Asset::new(
            AssetId::command("/nonexistent/bin/fake"),
            "fake",
            AssetData::Command(CommandData {
                executable_path: "/nonexistent/bin/fake".into(),
                ..Default::default()
            }),
        );
        let missing = |_: &str| false;
        assert_eq!(
            check_availability(&mut asset, &missing),
            AssetStatus::Unavailable
        );
        let present = |name: &str| name == "fake";
        assert_eq!(check_availability(&mut asset, &present), AssetStatus::Ready);

        assert_eq!(
            parse_version_output("\n  git version 2.47.0 \nextra line\n"),
            Some("git version 2.47.0".into())
        );
        assert_eq!(parse_version_output("   \n\n"), None);
    }
}
