//! Schema migration and one-time import of pre-workspace state.
//!
//! Rules:
//!
//! 1. Never overwrite the old data — back it up first.
//! 2. Step version by version, one pure function per step.
//! 3. Keep every user-authored value; unrecognized ones are preserved verbatim.
//! 4. Do not write the new format if migration fails.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::storage::Workspace;
use crate::storage::repository::{SCHEMA_VERSION, WorkspaceData, backup_file};

/// Where the pre-workspace state lived: `<project>/.shshelf/store.json`.
///
/// `SHSHELF_LEGACY_STORE` overrides it. Tests set the variable to a path that
/// does not exist so a developer's own workspace never leaks into the suite.
pub fn legacy_store_path() -> PathBuf {
    if let Some(p) = std::env::var_os("SHSHELF_LEGACY_STORE") {
        return PathBuf::from(p);
    }
    crate::safety::Guard::detect_project_root().join(".shshelf/store.json")
}

/// Return the legacy store's path if it exists.
pub fn detect_legacy_store() -> Option<PathBuf> {
    let p = legacy_store_path();
    p.is_file().then_some(p)
}

/// Return the path to the workspace-local legacy store written by v0.2.0
/// (`store/store.json`), if it exists. This is the live data for anyone who
/// already ran v0.2.0, and it must be imported before falling back to the older
/// pre-workspace `.shshelf/store.json`.
pub fn detect_workspace_store(workspace: &Workspace) -> Option<PathBuf> {
    let p = workspace.store_dir().join("store.json");
    p.is_file().then_some(p)
}

/// The v1 on-disk format, kept only so it can be read.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct LegacyStore {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub entries: BTreeMap<String, crate::model::Meta>,
    #[serde(default)]
    pub watch_paths: Vec<PathBuf>,
    #[serde(default)]
    pub profiles: Vec<crate::model::Profile>,
    #[serde(default)]
    pub active_profile: Option<String>,
    #[serde(default)]
    pub trash: Vec<LegacyTrashItem>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct LegacyTrashItem {
    pub id: String,
    pub original: PathBuf,
    #[serde(default)]
    pub at: i64,
    #[serde(default)]
    pub size: u64,
}

/// Read a v1 store from disk.
pub fn read_legacy(path: &Path) -> anyhow::Result<LegacyStore> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| anyhow::anyhow!("读取旧数据 {} 失败: {e}", path.display()))?;
    serde_json::from_str(&text)
        .map_err(|e| anyhow::anyhow!("解析旧数据 {} 失败: {e}", path.display()))
}

/// Back up the legacy store before importing it.
pub fn backup_before_migration(workspace: &Workspace, path: &Path) -> anyhow::Result<PathBuf> {
    backup_file(workspace, path, "legacy")
}

/// Back up an existing workspace file before upgrading its schema.
pub fn backup_before_migration_file(workspace: &Workspace, path: &Path) -> anyhow::Result<PathBuf> {
    backup_file(workspace, path, "pre-migrate")
}

/// Import a v1 store into the workspace shape.
///
/// Metadata is keyed by the *legacy* entry id and kept in `legacy_meta`, so an
/// asset only has to carry that id in `legacy_ids` for its notes and tags to be
/// found again. This is what keeps user data alive across the ID scheme change.
pub fn import_legacy(
    legacy: &LegacyStore,
    _workspace: &Workspace,
) -> anyhow::Result<WorkspaceData> {
    let mut data = WorkspaceData::new();

    for (id, meta) in &legacy.entries {
        data.legacy_meta.insert(id.clone(), meta.clone());
    }

    data.profiles = legacy
        .profiles
        .iter()
        .map(|p| crate::core::asset::Profile {
            name: p.name.clone(),
            description: p.description.clone(),
            vars: p
                .vars
                .iter()
                .map(|v| crate::core::asset::ProfileVar {
                    key: v.key.clone(),
                    value: v.value.clone(),
                    enabled: v.enabled,
                    description: String::new(),
                    secret: false,
                })
                .collect(),
        })
        .collect();
    data.active_profile = legacy.active_profile.clone();

    data.trash = legacy
        .trash
        .iter()
        .map(|t| crate::storage::repository::TrashItem {
            id: t.id.clone(),
            original: t.original.clone(),
            at: t.at,
            size: t.size,
            asset_id: None,
        })
        .collect();

    data.schema_version = SCHEMA_VERSION;
    Ok(data)
}

/// Upgrade `data` to `target_version`, one step at a time.
pub fn migrate(mut data: WorkspaceData, target_version: u32) -> anyhow::Result<WorkspaceData> {
    if data.schema_version > target_version {
        anyhow::bail!(
            "不支持降级：数据版本 {} 高于目标版本 {}",
            data.schema_version,
            target_version
        );
    }
    while data.schema_version < target_version {
        data = match data.schema_version {
            0 | 1 => v1_to_v2(data),
            v => anyhow::bail!("没有从版本 {v} 到 {} 的迁移路径", v + 1),
        };
    }
    Ok(data)
}

/// v1 → v2: the workspace file may predate fields added later. Serde defaults
/// already fill them, so this step only has to normalise values that would be
/// wrong if left alone and stamp the version.
fn v1_to_v2(mut data: WorkspaceData) -> WorkspaceData {
    for asset in data.assets.values_mut() {
        // An empty profile id on a discovered variable means "default set".
        if let crate::core::asset::AssetData::Environment(e) = &mut asset.data {
            if e.profile_id.is_empty() {
                e.profile_id = String::new();
            }
        }
    }
    // Trash entries written before asset ids existed must not claim one.
    for item in &mut data.trash {
        if item.asset_id.is_some() && item.asset_id.as_ref().unwrap().key.is_empty() {
            item.asset_id = None;
        }
    }
    data.schema_version = 2;
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{EnvVar, Meta, Profile as OldProfile};
    use crate::storage::repository::WorkspaceData;

    pub(super) fn legacy_json() -> &'static str {
        r#"{
          "version": 1,
          "entries": {
            "script:/w/scripts/db-dump.sh": {
              "note": "备份数据库",
              "tags": ["backup"],
              "command": "",
              "env": [{"key": "DB", "value": "main", "enabled": true}],
              "favorite": true,
              "last_run": {"at": 100, "duration_ms": 42, "exit_code": 0, "args": "--full"},
              "param_history": ["--full"]
            },
            "rc:/home/u/.zshrc:alias:ll": { "note": "列出文件" }
          },
          "watch_paths": ["/home/u/go/bin"],
          "profiles": [
            {"name": "dev", "description": "", "vars": [{"key": "A", "value": "1", "enabled": true}]}
          ],
          "active_profile": "dev",
          "trash": [{"id": "1-aa", "original": "/w/scripts/gone.sh", "at": 5, "size": 10}]
        }"#
    }

    #[test]
    fn legacy_metadata_is_preserved_verbatim() {
        let legacy: LegacyStore = serde_json::from_str(legacy_json()).unwrap();
        assert_eq!(legacy.entries.len(), 2);

        let ws = crate::storage::Workspace::at("/tmp/shshelf-migrate-unused");
        let data = import_legacy(&legacy, &ws).unwrap();

        let meta = data
            .legacy_meta
            .get("script:/w/scripts/db-dump.sh")
            .unwrap();
        assert_eq!(meta.note, "备份数据库");
        assert_eq!(meta.tags, vec!["backup"]);
        assert!(meta.favorite);
        assert_eq!(meta.last_run.as_ref().unwrap().exit_code, Some(0));
        assert!(data.legacy_meta.contains_key("rc:/home/u/.zshrc:alias:ll"));
    }

    #[test]
    fn legacy_profiles_and_trash_are_imported() {
        let legacy: LegacyStore = serde_json::from_str(legacy_json()).unwrap();
        let ws = crate::storage::Workspace::at("/tmp/shshelf-migrate-unused");
        let data = import_legacy(&legacy, &ws).unwrap();

        assert_eq!(data.active_profile.as_deref(), Some("dev"));
        let p = data.profile("dev").unwrap();
        assert_eq!(p.vars.len(), 1);
        assert_eq!(p.vars[0].key, "A");
        assert_eq!(data.trash.len(), 1);
        assert_eq!(data.trash[0].display_name(), "gone.sh");
        assert_eq!(data.schema_version, SCHEMA_VERSION);
    }

    #[test]
    fn migrate_from_zero_and_one_converges() {
        for v in [0u32, 1] {
            let mut data = WorkspaceData::new();
            data.schema_version = v;
            let out = migrate(data, 2).unwrap();
            assert_eq!(out.schema_version, 2, "from {v}");
        }
    }

    #[test]
    fn migrate_refuses_downgrade() {
        let mut data = WorkspaceData::new();
        data.schema_version = 3;
        let err = migrate(data, 2).unwrap_err();
        assert!(err.to_string().contains("降级"), "{err}");
    }

    #[test]
    fn old_meta_shape_is_still_readable() {
        // A Meta written by v0.1.0 has no `last_run.cwd`, no `profile`, no `log`.
        let meta: Meta = serde_json::from_str(
            r#"{"note":"n","tags":[],"command":"","env":[],"favorite":false,
                "last_run":{"at":1,"duration_ms":2,"exit_code":null},
                "param_history":["x"]}"#,
        )
        .unwrap();
        assert_eq!(meta.note, "n");
        assert_eq!(meta.last_run.unwrap().args, "");

        let var: EnvVar = serde_json::from_str(r#"{"key":"A","value":"1"}"#).unwrap();
        assert!(var.enabled);

        let p: OldProfile = serde_json::from_str(r#"{"name":"dev","vars":[]}"#).unwrap();
        assert!(p.description.is_empty());
    }

    #[test]
    fn legacy_store_with_only_version_loads() {
        let legacy: LegacyStore = serde_json::from_str(r#"{"version":1}"#).unwrap();
        let ws = crate::storage::Workspace::at("/tmp/shshelf-migrate-unused");
        let data = import_legacy(&legacy, &ws).unwrap();
        assert!(data.assets.is_empty());
        assert!(data.profiles.is_empty());
    }
}

#[cfg(test)]
mod import_tests {
    use super::*;
    use crate::storage::repository::{AssetRepository, JsonRepository};

    struct TempWorkspace(crate::storage::Workspace);

    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.0.root());
        }
    }

    /// A workspace with a legacy store placed under a fake project root is not
    /// possible without a real Cargo.toml, so this exercises the pieces the
    /// loader calls in order: read → backup → import → save → reload.
    #[test]
    fn legacy_import_roundtrips_through_the_repository() {
        let root = std::env::temp_dir().join("shshelf-import-roundtrip");
        let _ = std::fs::remove_dir_all(&root);
        let ws = crate::storage::Workspace::at(&root);
        ws.init().unwrap();
        let _ws = TempWorkspace(ws.clone());

        // Write a legacy store inside the workspace's backups area so the test
        // stays self-contained.
        let legacy_path = root.join("legacy-store.json");
        std::fs::write(&legacy_path, super::tests::legacy_json()).unwrap();

        let legacy = read_legacy(&legacy_path).unwrap();
        let backup = backup_before_migration(&ws, &legacy_path).unwrap();
        assert!(backup.exists(), "backup must be written before import");

        let imported = import_legacy(&legacy, &ws).unwrap();
        let repo = JsonRepository::new();
        repo.save(&ws, &imported).unwrap();

        let loaded = repo.load(&ws).unwrap();
        assert_eq!(loaded.schema_version, SCHEMA_VERSION);
        assert_eq!(loaded.legacy_meta.len(), 2);
        assert_eq!(
            loaded
                .legacy_meta
                .get("script:/w/scripts/db-dump.sh")
                .unwrap()
                .note,
            "备份数据库"
        );
        assert_eq!(loaded.active_profile.as_deref(), Some("dev"));
        assert_eq!(loaded.trash.len(), 1);
    }

    /// v0.2.0 wrote its live data to the workspace-local `store/store.json`.
    /// A first load of the repository must import that before falling back to
    /// the older pre-workspace `.shshelf/store.json`.
    #[test]
    fn workspace_store_json_is_imported() {
        let root = std::env::temp_dir().join("shshelf-ws-store-import");
        let _ = std::fs::remove_dir_all(&root);
        let ws = crate::storage::Workspace::at(&root);
        ws.init().unwrap();
        let _ws = TempWorkspace(ws.clone());

        let store_path = ws.store_dir().join("store.json");
        std::fs::write(&store_path, super::tests::legacy_json()).unwrap();

        let repo = JsonRepository::new();
        let data = repo.load(&ws).unwrap();

        assert_eq!(data.schema_version, SCHEMA_VERSION);
        assert_eq!(data.legacy_meta.len(), 2);
        assert_eq!(data.active_profile.as_deref(), Some("dev"));
        assert_eq!(data.trash.len(), 1);
        assert!(ws.assets_file().exists(), "assets.json is written");
        // The legacy store file is left untouched.
        assert_eq!(
            std::fs::read_to_string(&store_path).unwrap(),
            super::tests::legacy_json()
        );
    }

    #[test]
    fn v1_assets_without_category_and_legacy_health_without_deps_deserialize() {
        // Health JSON written before PR #3 added `deps`: must default cleanly.
        let old_health = r#"{"not_executable":false,"missing_interpreter":null,"missing_deps":[]}"#;
        let parsed: crate::model::Health = serde_json::from_str(old_health).unwrap();
        assert!(parsed.deps.is_empty());

        // v1 assets.json without `category` field: repository auto-backups and migrates to v2.
        let root = std::env::temp_dir().join("shshelf-v1-nocat-migrate");
        let _ = std::fs::remove_dir_all(&root);
        let ws = crate::storage::Workspace::at(&root);
        ws.init().unwrap();
        let _ws = TempWorkspace(ws.clone());

        let v1_assets = r#"{
          "schema_version": 1,
          "assets": {
            "alias:sh:gs": {
              "id": "alias:sh:gs",
              "name": "gs",
              "data": {
                "type": "alias",
                "data": { "alias_name": "gs", "command": "git status" }
              }
            }
          }
        }"#;
        ws.guard()
            .write_atomic_private(&ws.assets_file(), v1_assets.as_bytes())
            .unwrap();

        let data = JsonRepository::new().load(&ws).unwrap();
        assert_eq!(data.schema_version, SCHEMA_VERSION);
        let a = data
            .asset(&crate::core::asset::AssetId::alias("sh", "gs"))
            .unwrap();
        assert_eq!(a.category, "");
        assert!(
            !crate::storage::backup::list_backups(&ws)
                .unwrap()
                .is_empty()
        );
    }
}
