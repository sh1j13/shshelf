//! Lightweight workspace asset index (`store/index.json`).
//!
//! Stores aggregate counts (by type, category, tag) and a compact summary of
//! every asset — deliberately omitting environment variable values and any
//! other secret payload. Rebuilt automatically whenever [`JsonRepository::save`]
//! commits `store/assets.json`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::core::asset::{AssetId, AssetStatus, AssetType};
use crate::storage::Workspace;
use crate::storage::repository::{SCHEMA_VERSION, WorkspaceData};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexEntry {
    pub id: AssetId,
    pub name: String,
    pub asset_type: AssetType,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub managed: bool,
    #[serde(default)]
    pub status: AssetStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AssetIndex {
    pub schema_version: u32,
    pub updated_at: i64,
    pub total_assets: usize,
    #[serde(default)]
    pub counts_by_type: BTreeMap<AssetType, usize>,
    #[serde(default)]
    pub categories: BTreeMap<String, usize>,
    #[serde(default)]
    pub tags: BTreeMap<String, usize>,
    #[serde(default)]
    pub entries: Vec<IndexEntry>,
}

impl AssetIndex {
    /// Build a fresh index from the in-memory [`WorkspaceData`].
    pub fn build(data: &WorkspaceData) -> Self {
        let mut counts_by_type: BTreeMap<AssetType, usize> = BTreeMap::new();
        let mut categories: BTreeMap<String, usize> = BTreeMap::new();
        let mut tags: BTreeMap<String, usize> = BTreeMap::new();
        let mut entries: Vec<IndexEntry> = Vec::with_capacity(data.assets.len());

        for asset in data.assets.values() {
            *counts_by_type.entry(asset.asset_type()).or_insert(0) += 1;
            let cat = asset.category.trim();
            if !cat.is_empty() {
                *categories.entry(cat.to_string()).or_insert(0) += 1;
            }
            for tag in &asset.tags {
                let t = tag.trim();
                if !t.is_empty() {
                    *tags.entry(t.to_string()).or_insert(0) += 1;
                }
            }
            entries.push(IndexEntry {
                id: asset.id.clone(),
                name: asset.name.clone(),
                asset_type: asset.asset_type(),
                category: asset.category.clone(),
                tags: asset.tags.clone(),
                favorite: asset.favorite,
                managed: asset.managed,
                status: asset.status,
            });
        }

        let updated_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        Self {
            schema_version: SCHEMA_VERSION,
            updated_at,
            total_assets: entries.len(),
            counts_by_type,
            categories,
            tags,
            entries,
        }
    }
}

/// Write `store/index.json` atomically with `0600` permissions via `Guard`.
pub fn save_index(workspace: &Workspace, data: &WorkspaceData) -> anyhow::Result<AssetIndex> {
    let index = AssetIndex::build(data);
    let text = serde_json::to_string_pretty(&index)?;
    workspace
        .guard()
        .write_atomic_private(&workspace.index_file(), text.as_bytes())
        .map_err(|d| anyhow::anyhow!("写入资产索引失败: {d}"))?;
    Ok(index)
}

/// Read `store/index.json` if present.
pub fn load_index(workspace: &Workspace) -> anyhow::Result<Option<AssetIndex>> {
    let path = workspace.index_file();
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|e| anyhow::anyhow!("读取索引 {} 失败: {e}", path.display()))?;
    let index: AssetIndex = serde_json::from_str(&text)
        .map_err(|e| anyhow::anyhow!("解析索引 {} 失败: {e}", path.display()))?;
    Ok(Some(index))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::asset::{Asset, AssetData, EnvironmentData, ScriptData};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    struct TempWs(Workspace);

    impl TempWs {
        fn new(name: &str) -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let root =
                std::env::temp_dir().join(format!("shshelf-idx-{name}-{}-{n}", std::process::id()));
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

    #[test]
    fn index_summarizes_assets_without_leaking_secret_values() {
        let ws = TempWs::new("no-secret");
        let mut data = WorkspaceData::new();

        let mut s = Asset::new(
            AssetId::script("/ws/assets/scripts/run.sh"),
            "run.sh",
            AssetData::Script(ScriptData {
                file_path: "/ws/assets/scripts/run.sh".into(),
                ..Default::default()
            }),
        );
        s.category = "ops".into();
        s.tags = vec!["ci".into()];
        data.create_asset(s).unwrap();

        let e = Asset::new(
            AssetId::environment("prod", "DB_PASSWORD"),
            "DB_PASSWORD",
            AssetData::Environment(EnvironmentData {
                key: "DB_PASSWORD".into(),
                value: "ULTRA_SECRET_VALUE_999".into(),
                profile_id: "prod".into(),
                secret: true,
                enabled: true,
                ..Default::default()
            }),
        );
        data.create_asset(e).unwrap();

        let idx = save_index(&ws.0, &data).unwrap();
        assert_eq!(idx.total_assets, 2);
        assert_eq!(idx.counts_by_type.get(&AssetType::Script), Some(&1));
        assert_eq!(idx.counts_by_type.get(&AssetType::Environment), Some(&1));

        let raw = std::fs::read_to_string(ws.0.index_file()).unwrap();
        assert!(
            !raw.contains("ULTRA_SECRET_VALUE_999"),
            "index must never store env var values"
        );

        let loaded = load_index(&ws.0).unwrap().unwrap();
        assert_eq!(loaded.total_assets, 2);
    }
}
