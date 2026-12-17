//! Workspace backup and restore: manual snapshots, listing, restore preview
//! with validation, and pre-restore safety snapshots.
//!
//! Every backup file is written atomically with `0600` permissions through
//! [`crate::safety::Guard`] because `assets.json` may contain secret
//! environment variables.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::core::asset::AssetId;
use crate::storage::Workspace;
use crate::storage::migration;
use crate::storage::repository::{AssetRepository, JsonRepository, SCHEMA_VERSION, WorkspaceData};

const MANIFEST_NAME: &str = "manifest.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupManifest {
    pub id: String,
    pub label: String,
    pub created_at: i64,
    pub schema_version: u32,
    pub asset_count: usize,
    pub profile_count: usize,
    pub file_name: String,
}

/// Summary of a backup directory under `<workspace>/backups/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupInfo {
    pub id: String,
    pub label: String,
    pub created_at: i64,
    pub path: PathBuf,
    pub data_file: PathBuf,
    pub size: u64,
    pub schema_version: Option<u32>,
    pub asset_count: Option<usize>,
    pub valid: bool,
}

/// Dry-run diff and validation result before committing a restore.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestorePreview {
    pub backup_id: String,
    pub schema_version: u32,
    pub needs_migration: bool,
    pub backup_assets: usize,
    pub current_assets: usize,
    pub added: usize,
    pub removed: usize,
    pub unchanged: usize,
    pub backup_profiles: usize,
    pub current_profiles: usize,
}

/// Result of a completed restore.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreResult {
    pub backup_id: String,
    pub pre_restore_backup_id: Option<String>,
    pub restored_assets: usize,
    pub restored_profiles: usize,
}

/// Create a timestamped backup of `<workspace>/store/assets.json` under
/// `<workspace>/backups/<ts>-<label>/`.
pub fn create_backup(workspace: &Workspace, label: &str) -> anyhow::Result<BackupInfo> {
    let source = workspace.assets_file();
    if !source.is_file() {
        anyhow::bail!("尚未生成工作空间数据文件: {}", source.display());
    }

    let raw = std::fs::read(&source)
        .map_err(|e| anyhow::anyhow!("读取 {} 失败: {e}", source.display()))?;
    let parsed: WorkspaceData = serde_json::from_slice(&raw)
        .map_err(|e| anyhow::anyhow!("当前工作空间数据解析失败，中止备份: {e}"))?;

    let clean_label = sanitize_label(label);
    let now = now_unix();
    let backups_root = workspace.backups_dir();
    let id = unique_backup_id(&backups_root, now, &clean_label);
    let dir = backups_root.join(&id);
    let data_dest = dir.join("assets.json");
    let manifest_dest = dir.join(MANIFEST_NAME);

    let guard = workspace.guard();
    guard
        .write_atomic_private(&data_dest, &raw)
        .map_err(|d| anyhow::anyhow!("写入备份文件失败: {d}"))?;

    let manifest = BackupManifest {
        id: id.clone(),
        label: clean_label.clone(),
        created_at: now,
        schema_version: parsed.schema_version,
        asset_count: parsed.assets.len(),
        profile_count: parsed.profiles.len(),
        file_name: "assets.json".to_string(),
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
    guard
        .write_atomic_private(&manifest_dest, &manifest_bytes)
        .map_err(|d| anyhow::anyhow!("写入备份清单失败: {d}"))?;

    Ok(BackupInfo {
        id,
        label: clean_label,
        created_at: now,
        path: dir,
        data_file: data_dest,
        size: raw.len() as u64,
        schema_version: Some(parsed.schema_version),
        asset_count: Some(parsed.assets.len()),
        valid: true,
    })
}

/// List all backup snapshots under `<workspace>/backups/`, newest first.
///
/// Recognizes both manifest-bearing snapshots created by [`create_backup`] and
/// automatic pre-migration snapshots (which contain `assets.json` or
/// `store.json` directly).
pub fn list_backups(workspace: &Workspace) -> anyhow::Result<Vec<BackupInfo>> {
    let root = workspace.backups_dir();
    if !root.is_dir() {
        return Ok(Vec::new());
    }

    let mut out = Vec::new();
    for entry in std::fs::read_dir(&root)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let id = entry.file_name().to_string_lossy().into_owned();
        if let Some(info) = inspect_backup_dir(&path, &id) {
            out.push(info);
        }
    }

    out.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.id.cmp(&a.id))
    });
    Ok(out)
}

/// Validate a backup snapshot and compute the diff against the current
/// workspace state without modifying anything on disk.
pub fn preview_restore(workspace: &Workspace, backup_id: &str) -> anyhow::Result<RestorePreview> {
    let target = load_validated_backup(workspace, backup_id)?;
    let current = if workspace.assets_file().is_file() {
        JsonRepository::new().load(workspace)?
    } else {
        WorkspaceData::new()
    };

    let backup_ids: BTreeSet<&AssetId> = target.assets.keys().collect();
    let current_ids: BTreeSet<&AssetId> = current.assets.keys().collect();

    let added = backup_ids.difference(&current_ids).count();
    let removed = current_ids.difference(&backup_ids).count();
    let unchanged = backup_ids.intersection(&current_ids).count();

    Ok(RestorePreview {
        backup_id: backup_id.to_string(),
        schema_version: target.schema_version,
        needs_migration: target.schema_version < SCHEMA_VERSION,
        backup_assets: target.assets.len(),
        current_assets: current.assets.len(),
        added,
        removed,
        unchanged,
        backup_profiles: target.profiles.len(),
        current_profiles: current.profiles.len(),
    })
}

/// Restore `<workspace>/store/assets.json` from a validated backup snapshot.
///
/// Always takes a `pre-restore` safety backup of the current `assets.json`
/// before overwriting, migrates older schema versions if needed, and saves
/// atomically with `0600` permissions (which also refreshes `index.json`).
pub fn restore_backup(workspace: &Workspace, backup_id: &str) -> anyhow::Result<RestoreResult> {
    let mut restored = load_validated_backup(workspace, backup_id)?;

    let pre_restore_backup_id = if workspace.assets_file().is_file() {
        let snap = create_backup(workspace, "pre-restore")?;
        Some(snap.id)
    } else {
        None
    };

    if restored.schema_version < SCHEMA_VERSION {
        restored = migration::migrate(restored, SCHEMA_VERSION)?;
    }

    let restored_assets = restored.assets.len();
    let restored_profiles = restored.profiles.len();
    JsonRepository::new().save(workspace, &restored)?;

    // Post-restore integrity verification: reload both assets.json and
    // index.json and confirm they match the restored snapshot.
    let verified = JsonRepository::new().load(workspace)?;
    if verified.assets.len() != restored_assets {
        anyhow::bail!(
            "恢复后完整性校验失败：期望 {} 项资产，实际读取到 {} 项",
            restored_assets,
            verified.assets.len()
        );
    }
    if let Some(idx) = crate::storage::index::load_index(workspace)? {
        if idx.total_assets != restored_assets {
            anyhow::bail!(
                "恢复后索引一致性校验失败：索引 {} 项 vs 数据 {} 项",
                idx.total_assets,
                restored_assets
            );
        }
    }

    Ok(RestoreResult {
        backup_id: backup_id.to_string(),
        pre_restore_backup_id,
        restored_assets,
        restored_profiles,
    })
}

fn validate_backup_id(backup_id: &str) -> anyhow::Result<()> {
    if backup_id.is_empty()
        || backup_id == "."
        || backup_id == ".."
        || backup_id.contains('/')
        || backup_id.contains('\\')
        || backup_id.contains('\0')
    {
        anyhow::bail!("无效的备份 ID: {backup_id}");
    }
    Ok(())
}

fn load_validated_backup(workspace: &Workspace, backup_id: &str) -> anyhow::Result<WorkspaceData> {
    validate_backup_id(backup_id)?;
    let dir = workspace.backups_dir().join(backup_id);
    if !dir.is_dir() {
        anyhow::bail!("找不到备份: {backup_id}");
    }
    let data_file = locate_backup_data_file(&dir)
        .ok_or_else(|| anyhow::anyhow!("备份 {backup_id} 中缺少数据文件"))?;

    let text = std::fs::read_to_string(&data_file)
        .map_err(|e| anyhow::anyhow!("读取备份 {} 失败: {e}", data_file.display()))?;
    let data: WorkspaceData = serde_json::from_str(&text)
        .map_err(|e| anyhow::anyhow!("备份 {backup_id} 数据已损坏，无法恢复: {e}"))?;

    if data.schema_version > SCHEMA_VERSION {
        anyhow::bail!(
            "备份 {backup_id} 的数据版本 ({}) 高于当前程序支持的版本 ({})，请升级 shshelf",
            data.schema_version,
            SCHEMA_VERSION
        );
    }
    Ok(data)
}

fn locate_backup_data_file(dir: &Path) -> Option<PathBuf> {
    let manifest_path = dir.join(MANIFEST_NAME);
    if let Ok(text) = std::fs::read_to_string(&manifest_path) {
        if let Ok(m) = serde_json::from_str::<BackupManifest>(&text) {
            let p = dir.join(&m.file_name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    for name in ["assets.json", "store.json"] {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    // Fall back to any other `.json` file (e.g. custom legacy store filename),
    // skipping our own manifest.
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file()
                && p.extension().and_then(|e| e.to_str()) == Some("json")
                && p.file_name().and_then(|n| n.to_str()) != Some(MANIFEST_NAME)
            {
                return Some(p);
            }
        }
    }
    None
}

fn inspect_backup_dir(dir: &Path, id: &str) -> Option<BackupInfo> {
    let data_file = locate_backup_data_file(dir)?;
    let size = std::fs::metadata(&data_file).map(|m| m.len()).unwrap_or(0);

    let manifest_path = dir.join(MANIFEST_NAME);
    if let Ok(text) = std::fs::read_to_string(&manifest_path) {
        if let Ok(m) = serde_json::from_str::<BackupManifest>(&text) {
            let valid = std::fs::read_to_string(&data_file)
                .ok()
                .and_then(|raw| serde_json::from_str::<WorkspaceData>(&raw).ok())
                .map(|d| d.schema_version <= SCHEMA_VERSION)
                .unwrap_or(false);
            return Some(BackupInfo {
                id: id.to_string(),
                label: m.label,
                created_at: m.created_at,
                path: dir.to_path_buf(),
                data_file,
                size,
                schema_version: Some(m.schema_version),
                asset_count: Some(m.asset_count),
                valid,
            });
        }
    }

    // Legacy / manifest-less backup directory: parse timestamp and label from `<ts>-<label>`.
    let (created_at, label) = match id.split_once('-') {
        Some((ts, rest)) => (ts.parse::<i64>().unwrap_or(0), rest.to_string()),
        None => (0, id.to_string()),
    };
    let parsed = std::fs::read_to_string(&data_file)
        .ok()
        .and_then(|raw| serde_json::from_str::<WorkspaceData>(&raw).ok());
    let valid = parsed
        .as_ref()
        .map(|d| d.schema_version <= SCHEMA_VERSION)
        .unwrap_or(false);
    Some(BackupInfo {
        id: id.to_string(),
        label,
        created_at,
        path: dir.to_path_buf(),
        data_file,
        size,
        schema_version: parsed.as_ref().map(|d| d.schema_version),
        asset_count: parsed.as_ref().map(|d| d.assets.len()),
        valid,
    })
}

fn sanitize_label(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        "manual".to_string()
    } else {
        trimmed.to_string()
    }
}

fn unique_backup_id(root: &Path, ts: i64, label: &str) -> String {
    let base = format!("{ts}-{label}");
    if !root.join(&base).exists() {
        return base;
    }
    for n in 1..1000 {
        let candidate = format!("{base}-{n}");
        if !root.join(&candidate).exists() {
            return candidate;
        }
    }
    format!("{base}-{}", std::process::id())
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::asset::{AliasData, Asset, AssetData, AssetId};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    struct TempWs(Workspace);

    impl TempWs {
        fn new(name: &str) -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let root =
                std::env::temp_dir().join(format!("shshelf-bkp-{name}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let ws = Workspace::at(root);
            ws.init().unwrap();
            Self(ws)
        }
    }

    impl Drop for TempWs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.0.root());
        }
    }

    fn alias_asset(name: &str, cmd: &str) -> Asset {
        Asset::new(
            AssetId::alias("sh", name),
            name,
            AssetData::Alias(AliasData {
                alias_name: name.into(),
                command: cmd.into(),
                shell: String::new(),
                enabled: true,
            }),
        )
    }

    #[test]
    fn backup_preview_and_restore_roundtrip_with_pre_restore_snapshot() {
        let ws = TempWs::new("roundtrip");
        let repo = JsonRepository::new();

        let mut data = WorkspaceData::new();
        data.create_asset(alias_asset("gs", "git status")).unwrap();
        repo.save(&ws.0, &data).unwrap();

        let snap = create_backup(&ws.0, "before-change").unwrap();
        assert!(snap.valid);
        assert_eq!(snap.asset_count, Some(1));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&snap.data_file)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Mutate workspace: remove gs, add ll.
        data.delete_asset(&AssetId::alias("sh", "gs")).unwrap();
        data.create_asset(alias_asset("ll", "ls -la")).unwrap();
        repo.save(&ws.0, &data).unwrap();

        let preview = preview_restore(&ws.0, &snap.id).unwrap();
        assert_eq!(preview.backup_assets, 1);
        assert_eq!(preview.current_assets, 1);
        assert_eq!(preview.added, 1);
        assert_eq!(preview.removed, 1);
        assert_eq!(preview.unchanged, 0);

        let res = restore_backup(&ws.0, &snap.id).unwrap();
        assert!(res.pre_restore_backup_id.is_some());
        assert_eq!(res.restored_assets, 1);

        let reloaded = repo.load(&ws.0).unwrap();
        assert!(reloaded.asset(&AssetId::alias("sh", "gs")).is_some());
        assert!(reloaded.asset(&AssetId::alias("sh", "ll")).is_none());

        // Listing should show both the manual backup and the auto pre-restore backup.
        let list = list_backups(&ws.0).unwrap();
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn corrupt_backup_and_path_traversal_are_rejected() {
        let ws = TempWs::new("corrupt");
        let repo = JsonRepository::new();
        let mut data = WorkspaceData::new();
        data.create_asset(alias_asset("gs", "git status")).unwrap();
        repo.save(&ws.0, &data).unwrap();

        // Inject a corrupt backup.
        let bad_dir = ws.0.backups_dir().join("100-broken");
        ws.0.guard()
            .write(&bad_dir.join("assets.json"), b"{not valid json")
            .unwrap();
        assert!(preview_restore(&ws.0, "100-broken").is_err());
        assert!(restore_backup(&ws.0, "100-broken").is_err());

        // Path traversal must be rejected.
        assert!(preview_restore(&ws.0, "../store").is_err());

        // Current data must remain intact.
        let still_ok = repo.load(&ws.0).unwrap();
        assert!(still_ok.asset(&AssetId::alias("sh", "gs")).is_some());
    }

    #[test]
    fn incompatible_future_schema_backup_is_rejected_without_touching_state() {
        let ws = TempWs::new("future-schema");
        let repo = JsonRepository::new();
        let mut data = WorkspaceData::new();
        data.create_asset(alias_asset("gs", "git status")).unwrap();
        repo.save(&ws.0, &data).unwrap();

        let future_dir = ws.0.backups_dir().join("200-future");
        ws.0.guard()
            .write(
                &future_dir.join("assets.json"),
                br#"{"schema_version": 999, "assets": {}}"#,
            )
            .unwrap();

        let err = restore_backup(&ws.0, "200-future").unwrap_err();
        assert!(err.to_string().contains("999"));
        let still_ok = repo.load(&ws.0).unwrap();
        assert!(still_ok.asset(&AssetId::alias("sh", "gs")).is_some());
        let idx = crate::storage::index::load_index(&ws.0).unwrap().unwrap();
        assert_eq!(idx.total_assets, 1);
    }

    #[cfg(unix)]
    #[test]
    fn restore_into_readonly_store_preserves_existing_data() {
        use std::os::unix::fs::PermissionsExt;
        let ws = TempWs::new("ro-restore");
        let repo = JsonRepository::new();

        let mut data = WorkspaceData::new();
        data.create_asset(alias_asset("gs", "git status")).unwrap();
        repo.save(&ws.0, &data).unwrap();
        let snap = create_backup(&ws.0, "v1").unwrap();

        data.create_asset(alias_asset("ll", "ls -la")).unwrap();
        repo.save(&ws.0, &data).unwrap();

        // Make store/ read-only so writing the restored snapshot fails.
        let store_dir = ws.0.store_dir();
        std::fs::set_permissions(&store_dir, std::fs::Permissions::from_mode(0o500)).unwrap();
        let res = restore_backup(&ws.0, &snap.id);
        std::fs::set_permissions(&store_dir, std::fs::Permissions::from_mode(0o700)).unwrap();

        if unsafe { libc::geteuid() } != 0 {
            assert!(res.is_err(), "restore into 0500 store must fail");
            let intact = repo.load(&ws.0).unwrap();
            assert_eq!(intact.assets.len(), 2);
            assert!(intact.asset(&AssetId::alias("sh", "gs")).is_some());
            assert!(intact.asset(&AssetId::alias("sh", "ll")).is_some());
            // Ensure no leftover temporary files remain in store/.
            let names: Vec<String> = std::fs::read_dir(&store_dir)
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            assert!(names.iter().all(|n| !n.starts_with(".tmp-")));
        }
    }
}
