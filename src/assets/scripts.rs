//! Managed script assets: copy/move import into the workspace, metadata edits,
//! and boundary-safe deletion.

use std::path::{Component, Path, PathBuf};

use crate::core::asset::{Asset, AssetData, AssetId, AssetStatus, ScriptData};
use crate::model::{extract_auto_note, is_executable, parse_shebang};
use crate::ops;
use crate::storage::Workspace;
use crate::storage::repository::WorkspaceData;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportMode {
    /// Copy the source file into `<workspace>/assets/scripts/`, leaving the
    /// original untouched.
    Copy,
    /// Copy into `<workspace>/assets/scripts/` and remove the original. Only
    /// permitted when the source file itself lies inside the Guard boundary.
    Move,
}

/// Import an existing script file into `<workspace>/assets/scripts/`.
///
/// Always writes through `workspace.guard()`. `ImportMode::Move` refuses
/// sources outside the guard boundary so shshelf never deletes arbitrary host
/// files.
pub fn import_script(
    workspace: &Workspace,
    data: &mut WorkspaceData,
    source: &Path,
    mode: ImportMode,
    target_rel: Option<&str>,
    category: Option<&str>,
    tags: Vec<String>,
) -> anyhow::Result<Asset> {
    if !source.exists() {
        anyhow::bail!("找不到源脚本: {}", source.display());
    }
    let meta = std::fs::metadata(source)
        .map_err(|e| anyhow::anyhow!("无法读取源脚本 {}: {e}", source.display()))?;
    if !meta.is_file() {
        anyhow::bail!("源路径不是普通文件: {}", source.display());
    }

    let guard = workspace.guard();
    if mode == ImportMode::Move && !guard.allows(source) {
        anyhow::bail!(
            "移动导入仅允许工作空间或项目目录内的脚本，外部脚本请使用默认复制导入: {}",
            source.display()
        );
    }

    let rel_path = match target_rel {
        Some(raw) if !raw.trim().is_empty() => sanitize_relative_path(raw)?,
        _ => {
            let name = source
                .file_name()
                .ok_or_else(|| anyhow::anyhow!("无法获取脚本文件名: {}", source.display()))?;
            PathBuf::from(name)
        }
    };

    let dest = workspace.scripts_dir().join(&rel_path);
    if dest.exists() {
        anyhow::bail!("托管目录中已存在同名脚本: {}", dest.display());
    }

    let bytes = std::fs::read(source)
        .map_err(|e| anyhow::anyhow!("读取源脚本 {} 失败: {e}", source.display()))?;
    guard
        .write(&dest, &bytes)
        .map_err(|d| anyhow::anyhow!("写入托管脚本失败: {d}"))?;

    // Preserve executable bit when present, or set +x for shell/shebang scripts.
    if is_executable(&meta) || bytes.starts_with(b"#!") {
        guard
            .set_executable(&dest)
            .map_err(|d| anyhow::anyhow!("设置脚本可执行权限失败: {d}"))?;
    }

    let interpreter = parse_shebang(&dest).map(|s| s.binary);
    let description = extract_auto_note(&dest).unwrap_or_default();
    let name = rel_path.to_string_lossy().into_owned();
    let canonical = std::fs::canonicalize(&dest).unwrap_or_else(|_| dest.clone());

    let mut asset = Asset::new(
        AssetId::script(&canonical),
        name,
        AssetData::Script(ScriptData {
            file_path: canonical,
            interpreter,
            working_directory: None,
            parameters: Vec::new(),
        }),
    );
    asset.description = description;
    asset.category = category.unwrap_or_default().trim().to_string();
    asset.tags = tags
        .into_iter()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    asset.managed = true;
    asset.status = AssetStatus::Ready;

    let created = data.create_asset(asset)?.clone();

    if mode == ImportMode::Move {
        guard
            .remove(source)
            .map_err(|d| anyhow::anyhow!("移动导入后删除源文件失败: {d}"))?;
    }

    Ok(created)
}

/// Update editable fields of an existing script asset.
pub fn edit_script(
    data: &mut WorkspaceData,
    id: &AssetId,
    description: Option<String>,
    category: Option<String>,
    tags: Option<Vec<String>>,
    working_directory: Option<Option<PathBuf>>,
) -> anyhow::Result<Asset> {
    let updated = data.update_asset(id, |a| {
        if let Some(d) = description {
            a.description = d;
        }
        if let Some(c) = category {
            a.category = c.trim().to_string();
        }
        if let Some(ts) = tags {
            a.tags = ts
                .into_iter()
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect();
        }
        if let Some(wd) = working_directory {
            match &mut a.data {
                AssetData::Script(s) => s.working_directory = wd,
                _ => anyhow::bail!("资产 {id} 不是脚本类型"),
            }
        }
        Ok(())
    })?;
    Ok(updated.clone())
}

/// Delete a script asset.
///
/// Managed scripts have their backing file moved to the workspace trash (or
/// removed directly when `purge` is true). Unmanaged scripts are only removed
/// from the repository index; their disk files are never touched.
pub fn delete_script(
    workspace: &Workspace,
    data: &mut WorkspaceData,
    id: &AssetId,
    purge: bool,
) -> anyhow::Result<Asset> {
    let existing = data
        .asset(id)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("找不到脚本资产: {id}"))?;
    let file_path = match &existing.data {
        AssetData::Script(s) => s.file_path.clone(),
        _ => anyhow::bail!("资产 {id} 不是脚本类型"),
    };

    if existing.managed && file_path.exists() {
        if purge {
            workspace
                .guard()
                .remove(&file_path)
                .map_err(|d| anyhow::anyhow!("删除托管脚本文件失败: {d}"))?;
        } else {
            ops::trash_file(data, workspace, &file_path)?;
        }
    }

    data.delete_asset(id)
}

fn sanitize_relative_path(raw: &str) -> anyhow::Result<PathBuf> {
    let p = Path::new(raw.trim());
    let mut clean = PathBuf::new();
    for comp in p.components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                anyhow::bail!("脚本相对路径不能包含绝对路径或 '..': {raw}");
            }
        }
    }
    if clean.as_os_str().is_empty() {
        anyhow::bail!("脚本文件名不能为空");
    }
    Ok(clean)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    struct TempEnv {
        ws: Workspace,
        external_dir: PathBuf,
    }

    impl TempEnv {
        fn new(name: &str) -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let base = std::env::temp_dir()
                .join(format!("shshelf-scripts-{name}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            let ws_root = base.join("ws");
            let ext = base.join("external");
            std::fs::create_dir_all(&ext).unwrap();
            let ws = Workspace::at(&ws_root);
            ws.init().unwrap();
            Self {
                ws,
                external_dir: ext,
            }
        }
    }

    impl Drop for TempEnv {
        fn drop(&mut self) {
            if let Some(parent) = self.ws.root().parent() {
                let _ = std::fs::remove_dir_all(parent);
            }
        }
    }

    #[test]
    fn copy_import_keeps_original_and_registers_managed_asset() {
        let env = TempEnv::new("copy");
        let src = env.external_dir.join("backup.sh");
        std::fs::write(&src, "#!/usr/bin/env bash\n# 每日备份脚本\necho ok\n").unwrap();

        let mut data = WorkspaceData::new();
        let asset = import_script(
            &env.ws,
            &mut data,
            &src,
            ImportMode::Copy,
            Some("ops/backup.sh"),
            Some("ops"),
            vec!["db".into()],
        )
        .unwrap();

        assert!(asset.managed);
        assert_eq!(asset.description, "每日备份脚本");
        assert_eq!(asset.category, "ops");
        assert!(src.exists(), "copy import must preserve original");
        assert!(env.ws.scripts_dir().join("ops/backup.sh").exists());
        assert!(data.asset(&asset.id).is_some());
    }

    #[test]
    fn move_import_rejects_external_source_outside_guard() {
        let env = TempEnv::new("move-reject");
        let src = env.external_dir.join("outside.sh");
        std::fs::write(&src, "#!/bin/sh\necho hi\n").unwrap();

        let mut data = WorkspaceData::new();
        let err = import_script(
            &env.ws,
            &mut data,
            &src,
            ImportMode::Move,
            None,
            None,
            vec![],
        )
        .unwrap_err();
        assert!(err.to_string().contains("移动导入"));
        assert!(src.exists());
    }

    #[test]
    fn delete_managed_script_trashes_file_while_unmanaged_is_untouched() {
        let env = TempEnv::new("delete");
        let src = env.external_dir.join("hello.sh");
        std::fs::write(&src, "#!/bin/sh\necho hi\n").unwrap();

        let mut data = WorkspaceData::new();
        let managed = import_script(
            &env.ws,
            &mut data,
            &src,
            ImportMode::Copy,
            None,
            None,
            vec![],
        )
        .unwrap();
        let managed_path = managed.path().unwrap().to_path_buf();

        delete_script(&env.ws, &mut data, &managed.id, false).unwrap();
        assert!(!managed_path.exists());
        assert_eq!(data.trash.len(), 1);
        assert!(data.asset(&managed.id).is_none());

        // Unmanaged script: disk file stays intact.
        let mut unmanaged = Asset::new(
            AssetId::script(&src),
            "hello.sh",
            AssetData::Script(ScriptData {
                file_path: src.clone(),
                ..Default::default()
            }),
        );
        unmanaged.managed = false;
        data.create_asset(unmanaged.clone()).unwrap();

        delete_script(&env.ws, &mut data, &unmanaged.id, true).unwrap();
        assert!(src.exists(), "unmanaged script file must never be deleted");
    }
}
