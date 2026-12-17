//! Adapter from the scanned [`crate::model::Entry`] to the unified [`Asset`].
//!
//! During the migration the scanner still produces `Entry`; this module is the
//! single place that knows how to translate one into the other, so the rest of
//! the new code can depend on `Asset` only. When discovery is rewritten the
//! adapter goes away without touching managers.

use crate::core::asset::{
    AliasData, Asset, AssetData, AssetId, AssetStatus, CommandData, EnvironmentData, RunRecord,
    ScriptData,
};
use crate::model::{Entry, Kind, Meta, Source};

/// Build an [`Asset`] from a scanned entry and its saved metadata.
///
/// The ID keeps the legacy `script:` / `path:` / `rc:` scheme so existing
/// metadata keys still resolve; it is also recorded
/// in `legacy_ids` so a later re-keying migration can find it.
pub fn asset_from_entry(entry: &Entry, meta: &Meta) -> Asset {
    let id = asset_id(entry);
    let data = match entry.kind {
        Kind::Variable => AssetData::Environment(EnvironmentData {
            key: entry.name.clone(),
            value: entry.path.display().to_string(),
            profile_id: String::new(),
            // A variable discovered in an rc file is enabled in that shell by
            // definition; a disabled one is a shshelf-managed override.
            enabled: true,
            description: meta.note.clone(),
            secret: false,
        }),
        Kind::Alias => AssetData::Alias(AliasData {
            alias_name: entry.name.clone(),
            command: entry.path.display().to_string(),
            shell: shell_of(entry),
            enabled: true,
        }),
        Kind::Script | Kind::Symlink | Kind::Directory => AssetData::Script(ScriptData {
            file_path: entry.path.clone(),
            interpreter: crate::model::parse_shebang(&entry.path).map(|s| s.binary),
            working_directory: None,
            parameters: Vec::new(),
        }),
        // A binary on PATH is indexed as a command, not managed as a script.
        Kind::Binary => AssetData::Command(CommandData {
            executable_path: entry.path.clone(),
            version: None,
            source: entry.path_dir.as_ref().map(|p| p.display().to_string()),
        }),
    };

    let mut asset = Asset::new(id.clone(), entry.name.clone(), data);
    asset.description = if meta.note.is_empty() {
        entry.auto_note.clone().unwrap_or_default()
    } else {
        meta.note.clone()
    };
    asset.tags = meta.tags.clone();
    asset.favorite = meta.favorite;
    asset.status = status_of(entry);
    asset.managed = matches!(entry.source, Source::ScriptDir(_));
    asset.created_at = entry.modified.unwrap_or(0);
    asset.updated_at = meta
        .last_run
        .as_ref()
        .map(|r| r.at)
        .unwrap_or_else(|| entry.modified.unwrap_or(0));
    asset.last_run = meta.last_run.as_ref().map(|r| RunRecord {
        at: r.at,
        duration_ms: r.duration_ms,
        exit_code: r.exit_code,
        args: r.args.clone(),
        cwd: None,
        profile: None,
        log: None,
    });
    asset.param_history = meta.param_history.clone();
    asset.command = meta.command.clone();
    asset.env = meta
        .env
        .iter()
        .map(|v| crate::core::asset::EnvVar {
            key: v.key.clone(),
            value: v.value.clone(),
            enabled: v.enabled,
        })
        .collect();
    asset.legacy_ids = vec![entry.id.clone()];
    asset
}

/// Recover the runtime [`Meta`] view from a stored [`Asset`].
///
/// The entry is needed to tell a user note apart from the auto note: the asset
/// stores `description = note` when the user wrote one, otherwise the auto note
/// (the script's `# comment`). Comparing against `entry.auto_note` lets us turn
/// that back into an empty `Meta.note` so an auto note is never mistaken for a
/// user-written one.
pub fn meta_from_asset(entry: &Entry, asset: &Asset) -> Meta {
    let note = match entry.auto_note.as_deref() {
        Some(auto) if asset.description == auto => String::new(),
        _ => asset.description.clone(),
    };
    Meta {
        note,
        tags: asset.tags.clone(),
        command: asset.command.clone(),
        env: asset
            .env
            .iter()
            .map(|v| crate::model::EnvVar {
                key: v.key.clone(),
                value: v.value.clone(),
                enabled: v.enabled,
            })
            .collect(),
        favorite: asset.favorite,
        last_run: asset.last_run.as_ref().map(|r| crate::model::RunRecord {
            at: r.at,
            duration_ms: r.duration_ms,
            exit_code: r.exit_code,
            args: r.args.clone(),
        }),
        param_history: asset.param_history.clone(),
    }
}

/// The unified ID for an entry. The scheme is driven by the entry's kind so the
/// ID prefix and the payload always agree.
///
/// Discovery entries keep their old string in `legacy_ids`, which is what
/// metadata written before the migration is keyed by.
pub fn asset_id(entry: &Entry) -> AssetId {
    match entry.kind {
        Kind::Variable => {
            // An rc variable has no profile; keep it in the default set so the
            // ID stays parseable as `env:<profile>:<key>`.
            let key = entry
                .id
                .strip_prefix("rc:")
                .unwrap_or(&entry.name)
                .to_string();
            AssetId::environment("", &key)
        }
        Kind::Alias => AssetId::alias(&shell_of(entry), &entry.name),
        Kind::Binary => AssetId::command(&entry.path),
        Kind::Script | Kind::Symlink | Kind::Directory => AssetId::script(&entry.path),
    }
}

/// Guess the shell a definition came from by its rc file name.
///
/// `origin` is the rc file for parsed definitions; fall back to the `Source`
/// path when it is absent so the adapter works on entries built either way.
fn shell_of(entry: &Entry) -> String {
    let path = entry.origin.clone().or_else(|| match &entry.source {
        Source::Rc(p) => Some(p.clone()),
        _ => None,
    });
    let name = path
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default();
    if name.contains("zsh") {
        "zsh".to_string()
    } else if name.contains("fish") {
        "fish".to_string()
    } else {
        "bash".to_string()
    }
}

/// Map the scanned health data onto the unified status.
fn status_of(entry: &Entry) -> AssetStatus {
    if matches!(entry.kind, Kind::Variable | Kind::Alias) {
        return AssetStatus::Unknown;
    }
    if entry.health.is_ok() {
        AssetStatus::Ready
    } else {
        AssetStatus::Warning
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Health, Source};
    use std::path::PathBuf;

    fn entry(kind: Kind, name: &str, path: &str, source: Source) -> Entry {
        Entry {
            id: format!("script:{path}"),
            name: name.into(),
            kind,
            path: PathBuf::from(path),
            origin: None,
            executable: true,
            in_path: false,
            size: 0,
            modified: Some(100),
            path_dir: None,
            source,
            auto_note: None,
            line_no: None,
            raw_def: None,
            health: Health::default(),
        }
    }

    #[test]
    fn script_entry_becomes_script_asset() {
        let e = entry(
            Kind::Script,
            "db-dump.sh",
            "/w/scripts/db-dump.sh",
            Source::ScriptDir(PathBuf::from("/w/scripts")),
        );
        let meta = Meta {
            note: "备份数据库".into(),
            tags: vec!["backup".into()],
            favorite: true,
            ..Default::default()
        };
        let a = asset_from_entry(&e, &meta);
        assert_eq!(a.asset_type(), crate::core::asset::AssetType::Script);
        assert_eq!(a.description, "备份数据库");
        assert_eq!(a.tags, vec!["backup"]);
        assert!(a.favorite);
        assert!(a.managed, "scripts/ entries are managed");
        assert_eq!(a.status, AssetStatus::Ready);
        assert_eq!(a.legacy_ids, vec![e.id.clone()]);
        assert_eq!(a.id.to_string(), "script:/w/scripts/db-dump.sh");
    }

    #[test]
    fn unhealthy_script_is_warning() {
        let mut e = entry(
            Kind::Script,
            "x.sh",
            "/w/scripts/x.sh",
            Source::ScriptDir(PathBuf::from("/w/scripts")),
        );
        e.health.not_executable = true;
        let a = asset_from_entry(&e, &Meta::default());
        assert_eq!(a.status, AssetStatus::Warning);
    }

    #[test]
    fn path_binary_becomes_command() {
        let e = entry(Kind::Binary, "git", "/usr/bin/git", Source::Path);
        let a = asset_from_entry(&e, &Meta::default());
        assert_eq!(a.asset_type(), crate::core::asset::AssetType::Command);
        assert!(!a.managed);
        assert_eq!(a.id.to_string(), "command:/usr/bin/git");
    }

    #[test]
    fn rc_alias_gets_shell_from_file_name() {
        let mut e = entry(
            Kind::Alias,
            "ll",
            "ls -l",
            Source::Rc(PathBuf::from("/home/u/.zshrc")),
        );
        e.id = "rc:/home/u/.zshrc:alias:ll".into();
        let a = asset_from_entry(&e, &Meta::default());
        assert_eq!(a.asset_type(), crate::core::asset::AssetType::Alias);
        assert_eq!(a.id.to_string(), "alias:zsh:ll");
    }

    #[test]
    fn rc_variable_becomes_environment() {
        let mut e = entry(
            Kind::Variable,
            "EDITOR",
            "vim",
            Source::Rc(PathBuf::from("/home/u/.bashrc")),
        );
        e.id = "rc:/home/u/.bashrc:env:EDITOR".into();
        let a = asset_from_entry(&e, &Meta::default());
        assert_eq!(a.asset_type(), crate::core::asset::AssetType::Environment);
        assert!(a.id.to_string().starts_with("env:"));
    }

    #[test]
    fn empty_note_falls_back_to_auto_note() {
        let mut e = entry(
            Kind::Script,
            "a.sh",
            "/w/scripts/a.sh",
            Source::ScriptDir(PathBuf::from("/w/scripts")),
        );
        e.auto_note = Some("自动说明".into());
        let a = asset_from_entry(&e, &Meta::default());
        assert_eq!(a.description, "自动说明");
    }

    #[test]
    fn meta_from_asset_distinguishes_note_from_auto_note() {
        let mut e = entry(
            Kind::Script,
            "a.sh",
            "/w/scripts/a.sh",
            Source::ScriptDir(PathBuf::from("/w/scripts")),
        );
        e.auto_note = Some("自动说明".into());

        // No user note: the asset stores the auto note, and reading it back
        // must not mistake it for a user-written note.
        let auto = asset_from_entry(&e, &Meta::default());
        assert_eq!(meta_from_asset(&e, &auto).note, "");

        // A user note survives the round-trip.
        let written = asset_from_entry(
            &e,
            &Meta {
                note: "手写".into(),
                ..Default::default()
            },
        );
        assert_eq!(meta_from_asset(&e, &written).note, "手写");
    }
}
