//! The persisted workspace payload and the repository that reads and writes it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::core::asset::{Asset, AssetId, Profile, ProfileVar};
use crate::core::query::{AssetFilter, collect_categories, collect_tags, filter_assets};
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

/// A user-approved plugin fingerprint so first-time or modified plugins require
/// explicit confirmation before execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustedPlugin {
    pub canonical_path: PathBuf,
    pub source: String,
    pub sha256: String,
    pub trusted_at: i64,
}

/// Execution history record for a plugin invocation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRunRecord {
    pub plugin: String,
    pub path: PathBuf,
    pub source: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub at: i64,
    pub duration_ms: u64,
    pub exit_code: i32,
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
    /// Selected built-in TUI theme id (empty means default `tokyo-night`).
    #[serde(default)]
    pub theme: String,
    /// Selected UI language (`zh` or `en`; empty means default `zh`).
    #[serde(default)]
    pub lang: String,
    /// True once the user has dismissed the first-run onboarding modal.
    #[serde(default)]
    pub onboarding_seen: bool,
    #[serde(default)]
    pub trash: Vec<TrashItem>,
    /// Explicitly trusted plugins keyed by plugin name (`shshelf-<name>`).
    #[serde(default)]
    pub trusted_plugins: BTreeMap<String, TrustedPlugin>,
    /// Recent plugin executions, newest first (capped at 50).
    #[serde(default)]
    pub plugin_history: Vec<PluginRunRecord>,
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

    /// Unified list/search across all five asset types.
    pub fn list_assets(&self, filter: &AssetFilter) -> Vec<&Asset> {
        filter_assets(self.assets.values(), filter)
    }

    /// All non-empty tags in the workspace with asset counts.
    pub fn all_tags(&self) -> Vec<(String, usize)> {
        collect_tags(self.assets.values())
    }

    /// All non-empty categories in the workspace with asset counts.
    pub fn all_categories(&self) -> Vec<(String, usize)> {
        collect_categories(self.assets.values())
    }

    /// Create a new asset after validating its type boundary. Fails if an asset
    /// with the same [`AssetId`] already exists.
    pub fn create_asset(&mut self, mut asset: Asset) -> anyhow::Result<&Asset> {
        asset.validate().map_err(anyhow::Error::msg)?;
        if self.assets.contains_key(&asset.id) {
            anyhow::bail!("资产已存在: {}", asset.id);
        }
        asset.touch(now_unix());
        let id = asset.id.clone();
        self.assets.insert(id.clone(), asset);
        Ok(self.assets.get(&id).expect("just inserted"))
    }

    /// Insert or replace an asset after validating it, preserving `created_at`
    /// when updating an existing record.
    pub fn upsert_asset(&mut self, mut asset: Asset) -> anyhow::Result<&Asset> {
        asset.validate().map_err(anyhow::Error::msg)?;
        if let Some(prev) = self.assets.get(&asset.id) {
            if asset.created_at == 0 {
                asset.created_at = prev.created_at;
            }
        }
        asset.touch(now_unix());
        let id = asset.id.clone();
        self.assets.insert(id.clone(), asset);
        Ok(self.assets.get(&id).expect("just inserted"))
    }

    /// Update an existing asset in place, re-validating before committing.
    pub fn update_asset<F>(&mut self, id: &AssetId, f: F) -> anyhow::Result<&Asset>
    where
        F: FnOnce(&mut Asset) -> anyhow::Result<()>,
    {
        let mut candidate = self
            .assets
            .get(id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("找不到资产: {id}"))?;
        f(&mut candidate)?;
        candidate.validate().map_err(anyhow::Error::msg)?;
        candidate.touch(now_unix());
        self.assets.insert(id.clone(), candidate);
        Ok(self.assets.get(id).expect("just updated"))
    }

    /// Remove an asset from the repository by id.
    pub fn delete_asset(&mut self, id: &AssetId) -> anyhow::Result<Asset> {
        self.assets
            .remove(id)
            .ok_or_else(|| anyhow::anyhow!("找不到资产: {id}"))
    }

    /// Unified metadata setters by [`AssetId`], shared by all five asset types.
    pub fn set_asset_description(
        &mut self,
        id: &AssetId,
        description: impl Into<String>,
    ) -> anyhow::Result<()> {
        let desc = description.into();
        self.update_asset(id, |a| {
            a.description = desc;
            Ok(())
        })?;
        Ok(())
    }

    pub fn set_asset_category(
        &mut self,
        id: &AssetId,
        category: impl Into<String>,
    ) -> anyhow::Result<()> {
        let cat = category.into().trim().to_string();
        self.update_asset(id, |a| {
            a.category = cat;
            Ok(())
        })?;
        Ok(())
    }

    pub fn set_asset_tags(&mut self, id: &AssetId, tags: Vec<String>) -> anyhow::Result<()> {
        let cleaned: Vec<String> = tags
            .into_iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        self.update_asset(id, |a| {
            a.tags = cleaned;
            Ok(())
        })?;
        Ok(())
    }

    pub fn set_asset_favorite(&mut self, id: &AssetId, favorite: bool) -> anyhow::Result<bool> {
        let mut state = false;
        self.update_asset(id, |a| {
            a.favorite = favorite;
            state = a.favorite;
            Ok(())
        })?;
        Ok(state)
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

    /// The asset for an entry, creating an empty one from the entry if absent.
    fn asset_for_mut(&mut self, entry: &crate::model::Entry) -> &mut Asset {
        let id = crate::core::convert::asset_id(entry);
        self.assets.entry(id).or_insert_with(|| {
            crate::core::convert::asset_from_entry(entry, &crate::model::Meta::default())
        })
    }

    pub fn set_note(&mut self, entry: &crate::model::Entry, note: &str) {
        self.asset_for_mut(entry).description = note.to_string();
    }

    pub fn set_tags(&mut self, entry: &crate::model::Entry, tags: Vec<String>) {
        self.asset_for_mut(entry).tags = tags;
    }

    pub fn set_command(&mut self, entry: &crate::model::Entry, command: &str) {
        self.asset_for_mut(entry).command = command.to_string();
    }

    pub fn set_env(&mut self, entry: &crate::model::Entry, env: Vec<crate::model::EnvVar>) {
        self.asset_for_mut(entry).env = env
            .into_iter()
            .map(|v| crate::core::asset::EnvVar {
                key: v.key,
                value: v.value,
                enabled: v.enabled,
            })
            .collect();
    }

    pub fn toggle_favorite(&mut self, entry: &crate::model::Entry) -> bool {
        let a = self.asset_for_mut(entry);
        a.favorite = !a.favorite;
        a.favorite
    }

    pub fn record_run(&mut self, entry: &crate::model::Entry, record: crate::model::RunRecord) {
        let asset_record = crate::core::asset::RunRecord {
            at: record.at,
            duration_ms: record.duration_ms,
            exit_code: record.exit_code,
            args: record.args,
            cwd: None,
            profile: None,
            log: None,
        };
        self.asset_for_mut(entry).record_run(asset_record, 10);
    }

    pub fn param_history(&self, entry: &crate::model::Entry) -> Vec<String> {
        let id = crate::core::convert::asset_id(entry);
        self.assets
            .get(&id)
            .map(|a| a.param_history.clone())
            .unwrap_or_default()
    }

    /// Runtime metadata for a scanned entry: prefer the stored asset (keyed by
    /// the entry's unified id), then fall back to metadata imported from a v1
    /// store (keyed by the legacy id) on the first scan after migration.
    pub fn meta_for(&self, entry: &crate::model::Entry) -> crate::model::Meta {
        let id = crate::core::convert::asset_id(entry);
        if let Some(asset) = self.assets.get(&id) {
            return crate::core::convert::meta_from_asset(entry, asset);
        }
        if let Some(meta) = self.legacy_meta.get(&entry.id) {
            return meta.clone();
        }
        crate::model::Meta::default()
    }

    /// Rebuild `assets` from a fresh scan, carrying metadata forward for every
    /// entry. Assets with no matching entry are kept, so a note or tag on a
    /// temporarily missing script survives — the same behaviour the legacy store
    /// had by keeping `entries` keyed independently of the scan.
    pub fn sync_assets(&mut self, entries: &[crate::model::Entry]) {
        // Collect first (immutable borrow of `self`), then insert, so a lookup
        // always sees the previous state rather than a partially rebuilt map.
        let rebuilt: Vec<(AssetId, Asset)> = entries
            .iter()
            .map(|entry| {
                let meta = self.meta_for(entry);
                let mut asset = crate::core::convert::asset_from_entry(entry, &meta);
                // Preserve fields that live only on `Asset` (not `Meta`), such as
                // category, managed flag, timestamps, and unknown extra fields.
                if let Some(prev) = self.assets.get(&asset.id) {
                    asset.category = prev.category.clone();
                    asset.managed = prev.managed;
                    asset.created_at = prev.created_at;
                    asset.updated_at = prev.updated_at;
                    asset.extra = prev.extra.clone();
                }
                (asset.id.clone(), asset)
            })
            .collect();
        for (id, asset) in rebuilt {
            self.assets.insert(id, asset);
        }
    }

    pub fn ensure_profile(&mut self, name: &str) -> bool {
        if self.profile(name).is_some() {
            return false;
        }
        self.profiles.push(Profile::new(name));
        true
    }

    /// Switch the active profile. Returns `false` if no such profile exists.
    pub fn set_active_profile(&mut self, name: &str) -> bool {
        if self.profile(name).is_none() {
            return false;
        }
        self.active_profile = Some(name.to_string());
        true
    }

    pub fn clear_active_profile(&mut self) {
        self.active_profile = None;
    }

    pub fn remove_profile(&mut self, name: &str) -> bool {
        let before = self.profiles.len();
        self.profiles.retain(|p| p.name != name);
        if self.active_profile.as_deref() == Some(name) {
            self.active_profile = None;
        }
        self.profiles.len() != before
    }

    pub fn set_profile_vars(&mut self, name: &str, vars: Vec<ProfileVar>) {
        if let Some(p) = self.profiles.iter_mut().find(|p| p.name == name) {
            p.vars = vars;
        }
    }

    pub fn trash_item(&self, id: &str) -> Option<&TrashItem> {
        self.trash.iter().find(|t| t.id == id)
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
            // First run in this workspace: import the most recent legacy state.
            // v0.2.0 wrote the workspace-local `store/store.json`; only fall back
            // to the pre-workspace `.shshelf/store.json` (v0.1) when that is gone.
            let legacy = migration::detect_workspace_store(workspace)
                .or_else(migration::detect_legacy_store);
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
            .write_atomic_private(&path, text.as_bytes())
            .map_err(|d| anyhow::anyhow!("保存失败: {d}"))?;
        // Keep the lightweight asset index in sync with the store.
        let _ = crate::storage::index::save_index(workspace, data);
        Ok(())
    }
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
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
        .write_atomic_private(&dest, &contents)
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

    /// The assets file lives under `store/` with a versioned name.
    #[test]
    fn assets_file_lives_under_store_dir() {
        let ws = Workspace::at("/tmp/shshelf-paths-check");
        assert_eq!(ws.assets_file(), ws.store_dir().join("assets.json"));
    }
}

#[cfg(test)]
mod metadata_tests {
    use super::*;
    use crate::model::{Entry, EnvVar, Health, Kind, Meta, Source};
    use std::path::PathBuf;

    fn entry(path: &str) -> Entry {
        Entry {
            id: format!("script:{path}"),
            name: path.rsplit('/').next().unwrap_or(path).to_string(),
            kind: Kind::Script,
            path: PathBuf::from(path),
            origin: None,
            executable: true,
            in_path: false,
            size: 0,
            modified: None,
            path_dir: None,
            source: Source::ScriptDir(PathBuf::from("/w/scripts")),
            auto_note: None,
            line_no: None,
            raw_def: None,
            health: Health::default(),
        }
    }

    fn run(code: Option<i32>, args: &str) -> crate::model::RunRecord {
        crate::model::RunRecord {
            at: 100,
            duration_ms: 5,
            exit_code: code,
            args: args.to_string(),
        }
    }

    #[test]
    fn record_run_keeps_history_and_caps() {
        let mut data = WorkspaceData::new();
        let e = entry("/w/r.sh");
        data.record_run(&e, run(Some(0), "--full"));
        data.record_run(&e, run(Some(1), "--dry"));
        assert_eq!(data.param_history(&e), vec!["--dry", "--full"]);
        assert!(!data.meta_for(&e).last_run.as_ref().unwrap().ok());

        // Repeating an old arg moves it to the front without duplicating.
        data.record_run(&e, run(Some(0), "--full"));
        assert_eq!(data.param_history(&e), vec!["--full", "--dry"]);

        for i in 0..15 {
            data.record_run(&e, run(Some(0), &format!("--a{i}")));
        }
        assert_eq!(data.param_history(&e).len(), 10);
        assert_eq!(data.param_history(&e)[0], "--a14");
    }

    #[test]
    fn empty_args_never_enter_history() {
        let mut data = WorkspaceData::new();
        let e = entry("/w/y.sh");
        data.record_run(&e, run(Some(0), "   "));
        assert!(data.param_history(&e).is_empty());
    }

    #[test]
    fn sync_assets_carries_metadata_from_legacy_and_roundtrips() {
        let mut data = WorkspaceData::new();
        data.legacy_meta.insert(
            "script:/w/a.sh".into(),
            Meta {
                note: "备份".into(),
                tags: vec!["db".into()],
                favorite: true,
                env: vec![EnvVar {
                    key: "DB".into(),
                    value: "main".into(),
                    enabled: true,
                }],
                ..Default::default()
            },
        );
        let e = entry("/w/a.sh");
        data.sync_assets(std::slice::from_ref(&e));

        let meta = data.meta_for(&e);
        assert_eq!(meta.note, "备份");
        assert_eq!(meta.tags, vec!["db"]);
        assert!(meta.favorite);
        assert_eq!(meta.env.len(), 1);

        // The asset is now keyed by the unified id, and further edits hit it.
        let id = crate::core::convert::asset_id(&e);
        assert!(data.assets.contains_key(&id));
        data.set_note(&e, "新备注");
        assert_eq!(data.meta_for(&e).note, "新备注");
    }

    #[test]
    fn removing_active_profile_clears_activation() {
        let mut data = WorkspaceData::new();
        data.ensure_profile("dev");
        data.set_active_profile("dev");
        assert!(data.remove_profile("dev"));
        assert_eq!(data.active_profile, None);
    }

    #[test]
    fn unified_crud_validates_boundaries_and_persists_all_five_types() {
        use crate::core::asset::{
            AliasData, AssetData, CommandData, ComposeData, EnvironmentData, ScriptData,
        };
        let mut data = WorkspaceData::new();

        // Command marked managed must be rejected.
        let mut bad_cmd = Asset::new(
            AssetId::command("/usr/bin/git"),
            "git",
            AssetData::Command(CommandData {
                executable_path: "/usr/bin/git".into(),
                ..Default::default()
            }),
        );
        bad_cmd.managed = true;
        assert!(data.create_asset(bad_cmd).is_err());

        // Valid assets of all five types go through the exact same CRUD API.
        let s_id = AssetId::script("/ws/assets/scripts/a.sh");
        data.create_asset(Asset::new(
            s_id.clone(),
            "a.sh",
            AssetData::Script(ScriptData {
                file_path: "/ws/assets/scripts/a.sh".into(),
                ..Default::default()
            }),
        ))
        .unwrap();
        // Duplicate create is rejected.
        assert!(
            data.create_asset(Asset::new(
                s_id.clone(),
                "a.sh",
                AssetData::Script(ScriptData {
                    file_path: "/ws/assets/scripts/a.sh".into(),
                    ..Default::default()
                }),
            ))
            .is_err()
        );

        data.create_asset(Asset::new(
            AssetId::command("/usr/bin/git"),
            "git",
            AssetData::Command(CommandData {
                executable_path: "/usr/bin/git".into(),
                ..Default::default()
            }),
        ))
        .unwrap();
        data.create_asset(Asset::new(
            AssetId::environment("dev", "FOO"),
            "FOO",
            AssetData::Environment(EnvironmentData {
                key: "FOO".into(),
                value: "bar".into(),
                profile_id: "dev".into(),
                ..Default::default()
            }),
        ))
        .unwrap();
        data.create_asset(Asset::new(
            AssetId::alias("sh", "gs"),
            "gs",
            AssetData::Alias(AliasData {
                alias_name: "gs".into(),
                command: "git status".into(),
                shell: String::new(),
                enabled: true,
            }),
        ))
        .unwrap();
        data.create_asset(Asset::new(
            AssetId::compose("/ws/assets/compose/demo"),
            "demo",
            AssetData::Compose(ComposeData {
                project_name: "demo".into(),
                project_path: "/ws/assets/compose/demo".into(),
                ..Default::default()
            }),
        ))
        .unwrap();

        data.set_asset_category(&s_id, "ops").unwrap();
        data.set_asset_tags(&s_id, vec!["daily".into()]).unwrap();
        assert_eq!(data.all_categories(), vec![("ops".into(), 1)]);
        assert_eq!(data.all_tags(), vec![("daily".into(), 1)]);
        assert_eq!(data.list_assets(&AssetFilter::all()).len(), 5);

        data.delete_asset(&s_id).unwrap();
        assert_eq!(data.list_assets(&AssetFilter::all()).len(), 4);
    }
}
