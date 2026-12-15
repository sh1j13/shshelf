//! The persisted workspace payload and the repository that reads and writes it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::core::asset::{Asset, AssetId, Profile, RunRecord};
use crate::storage::Workspace;
use crate::storage::migration;

/// Schema version written by this build.
pub const SCHEMA_VERSION: u32 = 2;

/// A deleted asset waiting to be restored or purged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrashItem {
    /// Unique id; also the directory name under `trash/`.
    pub id: String,
    /// Where the asset lived before it was trashed.
    pub original: PathBuf,
    /// Unix seconds.
    pub at: i64,
    pub size: u64,
    /// Asset id it belonged to, when known.
    #[serde(default)]
    pub asset_id: Option<AssetId>,
}

impl TrashItem {
    pub fn display_name(&self) -> String {
        self.original
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.original.display().to_string())
    }
}

/// Everything stored in `store/assets.json`.
///
/// Splitting history into `history.json` is deferred: `Asset::last_run` plus
/// `param_history` cover Sprint 08's needs, and moving them later is a mechanical
/// migration. Keeping one file now avoids a half-migrated schema.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkspaceData {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub assets: BTreeMap<AssetId, Asset>,
    #[serde(default)]
    pub profiles: Vec<Profile>,
    #[serde(default)]
    pub active_profile: Option<String>,
    #[serde(default)]
    pub trash: Vec<TrashItem>,
    /// Metadata imported from a v1 store, keyed by its original entry id.
    ///
    /// Assets reach it through `legacy_ids`. Kept verbatim so no user note,
    /// tag or run history is lost while the asset list is rebuilt by scanning.
    #[serde(default)]
    pub legacy_meta: BTreeMap<String, crate::model::Meta>,
    /// Top-level keys this build does not understand, preserved on save.
    #[serde(default, flatten)]
    pub unknown: BTreeMap<String, serde_json::Value>,
}

impl WorkspaceData {
    pub fn new() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            ..Default::default()
        }
    }

    pub fn asset(&self, id: &AssetId) -> Option<&Asset> {
        self.assets.get(id)
    }

    pub fn asset_mut(&mut self, id: &AssetId) -> Option<&mut Asset> {
        self.assets.get_mut(id)
    }

    /// Find an asset by any of its `legacy_ids`.
    pub fn find_by_legacy_id(&self, legacy: &str) -> Option<&Asset> {
        self.assets
            .values()
            .find(|a| a.legacy_ids.iter().any(|l| l == legacy))
    }

    pub fn profile(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.name == name)
    }

    pub fn active_profile(&self) -> Option<&Profile> {
        self.active_profile.as_deref().and_then(|n| self.profile(n))
    }

    /// Variables from the active profile, ready to export.
    pub fn active_profile_vars(&self) -> Vec<(String, String)> {
        self.active_profile()
            .map(|p| {
                p.active_vars()
                    .map(|v| (v.key.clone(), v.value.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Append a run record to one asset.
    pub fn record_run(&mut self, id: &AssetId, record: RunRecord, history_limit: usize) {
        if let Some(a) = self.assets.get_mut(id) {
            a.record_run(record, history_limit);
        }
    }
}

/// Storage abstraction so the application never touches JSON directly.
pub trait AssetRepository {
    /// Load the workspace, migrating an older schema or importing legacy state.
    fn load(&self, workspace: &Workspace) -> anyhow::Result<WorkspaceData>;
    /// Persist the workspace atomically.
    fn save(&self, workspace: &Workspace, data: &WorkspaceData) -> anyhow::Result<()>;
}

/// JSON-on-disk implementation. The only one in V1.0; SQLite is deliberately
/// deferred until the data actually outgrows a file.
#[derive(Debug, Clone, Copy, Default)]
pub struct JsonRepository;

impl JsonRepository {
    pub fn new() -> Self {
        Self
    }
}

impl AssetRepository for JsonRepository {
    fn load(&self, workspace: &Workspace) -> anyhow::Result<WorkspaceData> {
        let path = workspace.assets_file();
        if !path.exists() {
            // First run in this workspace: import pre-workspace state if there is
            // any, otherwise start empty.
            let legacy = migration::detect_legacy_store();
            let mut data = match legacy {
                Some(path) => {
                    let store = migration::read_legacy(&path)?;
                    migration::backup_before_migration(workspace, &path)?;
                    migration::import_legacy(&store, workspace)?
                }
                None => WorkspaceData::new(),
            };
            if data.schema_version != SCHEMA_VERSION {
                data = migration::migrate(data, SCHEMA_VERSION)?;
            }
            self.save(workspace, &data)?;
            return Ok(data);
        }

        let text = std::fs::read_to_string(&path)
            .map_err(|e| anyhow::anyhow!("读取 {} 失败: {e}", path.display()))?;
        let data: WorkspaceData = serde_json::from_str(&text)
            .map_err(|e| anyhow::anyhow!("解析 {} 失败: {e}", path.display()))?;

        if data.schema_version > SCHEMA_VERSION {
            anyhow::bail!(
                "{} 的数据版本 ({}) 高于本程序支持的版本 ({})，请升级 shshelf",
                path.display(),
                data.schema_version,
                SCHEMA_VERSION
            );
        }
        if data.schema_version < SCHEMA_VERSION {
            migration::backup_before_migration_file(workspace, &path)?;
            let migrated = migration::migrate(data, SCHEMA_VERSION)?;
            self.save(workspace, &migrated)?;
            return Ok(migrated);
        }
        Ok(data)
    }

    fn save(&self, workspace: &Workspace, data: &WorkspaceData) -> anyhow::Result<()> {
        let path = workspace.assets_file();
        let text = serde_json::to_string_pretty(data)?;
        workspace
            .guard()
            .write_atomic(&path, text.as_bytes())
            .map_err(|d| anyhow::anyhow!("保存失败: {d}"))?;
        Ok(())
    }
}

/// Write a timestamped backup of `path` inside the workspace's `backups/`.
pub(crate) fn backup_file(
    workspace: &Workspace,
    path: &Path,
    label: &str,
) -> anyhow::Result<PathBuf> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let dir = workspace.backups_dir().join(format!("{now}-{label}"));
    let contents =
        std::fs::read(path).map_err(|e| anyhow::anyhow!("备份 {} 失败: {e}", path.display()))?;
    let name = path
        .file_name()
        .map(|n| n.to_owned())
        .unwrap_or_else(|| "backup".into());
    let dest = dir.join(name);
    workspace
        .guard()
        .write(&dest, &contents)
        .map_err(|d| anyhow::anyhow!("备份失败: {d}"))?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::asset::{AssetData, AssetType, ScriptData};

    pub(crate) struct TempWorkspace(pub Workspace);

    impl TempWorkspace {
        pub fn new(name: &str) -> Self {
            // Keep the suite isolated from a real legacy store on the host.
            // SAFETY: tests in this binary run single-threaded enough that no
            // other test reads this variable concurrently; it is only a path.
            unsafe {
                std::env::set_var(
                    "SHSHELF_LEGACY_STORE",
                    std::env::temp_dir().join("shshelf-nonexistent-legacy-store.json"),
                )
            };
            let root = std::env::temp_dir().join(format!("shshelf-repo-{name}"));
            let _ = std::fs::remove_dir_all(&root);
            let ws = Workspace::at(root);
            ws.init().unwrap();
            Self(ws)
        }
    }

    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.0.root());
        }
    }

    fn script_asset(path: &str) -> Asset {
        Asset::new(
            AssetId::script(path),
            "a.sh",
            AssetData::Script(ScriptData {
                file_path: path.into(),
                ..Default::default()
            }),
        )
    }

    #[test]
    fn save_then_load_roundtrips() {
        let ws = TempWorkspace::new("roundtrip");
        let repo = JsonRepository::new();
        let mut data = WorkspaceData::new();
        data.assets
            .insert(AssetId::script("/w/a.sh"), script_asset("/w/a.sh"));

        repo.save(&ws.0, &data).unwrap();
        let loaded = repo.load(&ws.0).unwrap();
        assert_eq!(loaded.assets.len(), 1);
        assert!(loaded.assets.contains_key(&AssetId::script("/w/a.sh")));
        assert_eq!(loaded.schema_version, SCHEMA_VERSION);
    }

    #[test]
    fn first_load_creates_an_empty_workspace_file() {
        let ws = TempWorkspace::new("fresh");
        let data = JsonRepository::new().load(&ws.0).unwrap();
        assert!(data.assets.is_empty());
        assert_eq!(data.schema_version, SCHEMA_VERSION);
        assert!(ws.0.assets_file().exists());
        assert_eq!(data.assets.len(), data.profiles.len());
    }

    #[test]
    fn newer_schema_is_refused() {
        let ws = TempWorkspace::new("newer");
        let path = ws.0.assets_file();
        let json = format!(
            r#"{{"schema_version": {}, "assets": {{}}}}"#,
            SCHEMA_VERSION + 1
        );
        std::fs::write(&path, json).unwrap();
        let err = JsonRepository::new().load(&ws.0).unwrap_err();
        assert!(err.to_string().contains("高于"), "{err}");
    }

    #[test]
    fn older_schema_is_migrated_and_backed_up() {
        let ws = TempWorkspace::new("older");
        let path = ws.0.assets_file();
        // A v1 file with one asset and no profiles key.
        let json = r#"{
            "schema_version": 1,
            "assets": {
                "script:/w/a.sh": {
                    "id": "script:/w/a.sh",
                    "name": "a.sh",
                    "data": { "type": "script", "data": { "file_path": "/w/a.sh" } }
                }
            }
        }"#;
        std::fs::write(&path, json).unwrap();

        let data = JsonRepository::new().load(&ws.0).unwrap();
        assert_eq!(data.schema_version, SCHEMA_VERSION);
        assert_eq!(data.assets.len(), 1);

        // The pre-migration content is preserved under backups/.
        let backups: Vec<_> = std::fs::read_dir(ws.0.backups_dir())
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(backups.len(), 1, "one backup expected");
    }

    #[test]
    fn unknown_top_level_keys_survive_a_roundtrip() {
        let ws = TempWorkspace::new("unknown");
        let mut data = WorkspaceData::new();
        data.unknown
            .insert("future".into(), serde_json::json!({ "a": 1 }));
        let repo = JsonRepository::new();
        repo.save(&ws.0, &data).unwrap();
        let loaded = repo.load(&ws.0).unwrap();
        assert_eq!(loaded.unknown["future"]["a"], 1);
    }

    #[test]
    fn find_by_legacy_id_works() {
        let mut data = WorkspaceData::new();
        let mut a = script_asset("/w/a.sh");
        a.legacy_ids = vec!["script:/old/a.sh".into()];
        data.assets.insert(a.id.clone(), a);
        assert!(data.find_by_legacy_id("script:/old/a.sh").is_some());
        assert!(data.find_by_legacy_id("script:/nope").is_none());
    }

    #[test]
    fn all_asset_types_survive_a_roundtrip() {
        let ws = TempWorkspace::new("types");
        let repo = JsonRepository::new();
        let mut data = WorkspaceData::new();
        for t in AssetType::ALL {
            let id = match t {
                AssetType::Script => AssetId::script("/w/s.sh"),
                AssetType::Command => AssetId::command("/usr/bin/git"),
                AssetType::Environment => AssetId::environment("dev", "A"),
                AssetType::Alias => AssetId::alias("zsh", "ll"),
                AssetType::Compose => AssetId::compose("/w/c"),
            };
            let payload = crate::core::asset::AssetData::Script(Default::default());
            data.assets
                .insert(id.clone(), Asset::new(id, t.tag(), payload));
        }
        repo.save(&ws.0, &data).unwrap();
        let loaded = repo.load(&ws.0).unwrap();
        assert_eq!(loaded.assets.len(), AssetType::ALL.len());
    }
}

#[cfg(test)]
mod legacy_import_tests {
    use super::*;
    use crate::storage::migration;

    struct TempWorkspace(Workspace);

    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.0.root());
        }
    }

    /// The repository imports a real v1 file and keeps it in `legacy_meta`, so
    /// notes written by v0.1.0 are recoverable after the migration.
    #[test]
    fn imports_a_v1_file_without_touching_it() {
        let _ = std::fs::remove_dir_all("/tmp/shshelf-legacy-import");
        let ws = Workspace::at("/tmp/shshelf-legacy-import");
        ws.init().unwrap();
        let _guard = TempWorkspace(ws.clone());

        let legacy_path = ws.store_dir().join("legacy-probe.json");
        let legacy = r#"{"version":1,"entries":{"script:/w/a.sh":{"note":"老备注","tags":["t"]}}}"#;
        std::fs::write(&legacy_path, legacy).unwrap();

        let parsed = migration::read_legacy(&legacy_path).unwrap();
        let data = migration::import_legacy(&parsed, &ws).unwrap();
        assert_eq!(data.legacy_meta["script:/w/a.sh"].note, "老备注");

        // The import does not rewrite the source file.
        assert_eq!(std::fs::read_to_string(&legacy_path).unwrap(), legacy);
    }

    /// `assets.json` (repository) and `store.json` (legacy Store) must not share
    /// a path: an import used to be clobbered by the repository's own save.
    #[test]
    fn repository_and_legacy_store_use_different_files() {
        let ws = Workspace::at("/tmp/shshelf-paths-check");
        let paths = crate::store::Paths::for_workspace(&ws);
        assert_ne!(paths.store, ws.assets_file());
        assert_eq!(paths.store, ws.store_dir().join("store.json"));
        assert_eq!(ws.assets_file(), ws.store_dir().join("assets.json"));
    }
}
