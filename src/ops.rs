//! File-system operations that used to live on the legacy `Store`.
//!
//! This is a transitional home: trash move/restore/purge and the `env.sh` /
//! `bin/` link-farm export touch both persisted state ([`WorkspaceData`]) and
//! the filesystem ([`Workspace`]). Later sprints split them into an
//! `environment` exporter and per-type `managers`.

use std::path::{Path, PathBuf};

use crate::launch::shell_quote;
use crate::model::{Entry, Source};
use crate::storage::Workspace;
use crate::storage::repository::{TrashItem, WorkspaceData};

/// Compute a path to `target` relative to the directory `from`.
///
/// Both are assumed absolute and already canonicalized. Falls back to the
/// absolute target if no shared prefix exists (different mount points).
fn relative_from(from: &Path, target: &Path) -> PathBuf {
    let from_parts: Vec<_> = from.components().collect();
    let target_parts: Vec<_> = target.components().collect();
    let common = from_parts
        .iter()
        .zip(target_parts.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let mut out = PathBuf::new();
    for _ in common..from_parts.len() {
        out.push("..");
    }
    for part in &target_parts[common..] {
        out.push(part.as_os_str());
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

/// Safely export a shell snippet to the workspace's `env.sh`. Never modifies
/// `~/.zshrc` or `~/.bashrc`; the user can optionally `source` it.
pub fn export_env_sh(
    data: &WorkspaceData,
    workspace: &Workspace,
    script_dir: &Path,
    entries: &[Entry],
) -> anyhow::Result<PathBuf> {
    export_env_sh_with_profile(data, workspace, script_dir, entries, None)
}

/// Export with an explicit profile override; `None` uses the saved active
/// profile. Used by `shshelf export-env --profile prod` so a script can pick a
/// profile without mutating the user's saved choice.
pub fn export_env_sh_with_profile(
    data: &WorkspaceData,
    workspace: &Workspace,
    script_dir: &Path,
    entries: &[Entry],
    profile_override: Option<&str>,
) -> anyhow::Result<PathBuf> {
    let guard = workspace.guard();
    let env_sh = workspace.env_sh_file();
    let bin_dir = workspace.bin_dir();

    let mut out = String::new();
    out.push_str("# 由 shshelf 自动生成 — 请勿直接编辑\n");
    out.push_str("# 如需生效，可手动将下面这行加入 ~/.zshrc 或 ~/.bashrc：\n");
    out.push_str(&format!(
        "#   source {}\n\n",
        shell_quote(&env_sh.display().to_string())
    ));

    // Build the link farm: one extension-less name per script.
    let links = sync_script_links(data, workspace, script_dir, entries)?;

    out.push_str("# 脚本统一通过工作空间的 bin/ 暴露，只往 PATH 加这一个目录\n");
    let d = shell_quote(&bin_dir.display().to_string());
    out.push_str(&format!(
        "case \":$PATH:\" in *:{d}:*) ;; *) export PATH={d}:\"$PATH\" ;; esac\n"
    ));
    if links.is_empty() {
        out.push_str("#（目前没有可执行的脚本）\n");
    } else {
        out.push_str("# 可直接调用的脚本:\n");
        for (cmd, src) in &links {
            let rel = src.strip_prefix(guard.root());
            let shown = rel
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| src.display().to_string());
            out.push_str(&format!("#   {cmd:<24} → {shown}\n"));
        }
    }
    out.push('\n');

    // Active profile: a named environment set applied to every run.
    let chosen = profile_override
        .and_then(|n| data.profile(n))
        .or_else(|| data.active_profile());
    if let Some(p) = chosen {
        out.push_str(&format!("# 激活的 profile: {}\n", p.name));
        out.push_str(&format!(
            "export SHSHELF_ACTIVE_PROFILE={}\n",
            shell_quote(&p.name)
        ));
        if !p.description.trim().is_empty() {
            out.push_str(&format!("# {}\n", p.description));
        }
        let vars: Vec<_> = p
            .active_vars()
            .filter(|v| crate::model::is_valid_env_key(&v.key))
            .collect();
        if vars.is_empty() {
            out.push_str("#（该 profile 还没有变量）\n");
        }
        for v in vars {
            out.push_str(&format_sh_export(&v.key, &v.value, &p.name));
        }
        out.push('\n');
    } else {
        out.push_str("unset SHSHELF_ACTIVE_PROFILE 2>/dev/null || true\n\n");
    }

    // Export managed Environment assets matching the active/override profile
    // (or `default` when no profile is active).
    let active_profile_name = profile_override
        .or_else(|| chosen.map(|p| p.name.as_str()))
        .unwrap_or(crate::assets::environment::DEFAULT_PROFILE);
    let managed_envs: Vec<_> =
        crate::assets::environment::list_envs(data, Some(active_profile_name))
            .into_iter()
            .filter_map(|a| match &a.data {
                crate::core::asset::AssetData::Environment(e)
                    if a.managed && e.enabled && crate::model::is_valid_env_key(&e.key) =>
                {
                    Some(e)
                }
                _ => None,
            })
            .collect();
    if !managed_envs.is_empty() {
        out.push_str(&format!(
            "# 托管环境变量 (profile: {active_profile_name})\n"
        ));
        for e in managed_envs {
            out.push_str(&format_sh_export(&e.key, &e.value, active_profile_name));
        }
        out.push('\n');
    }

    // Export enabled per-entry env vars.
    let mut wrote_env = false;
    for e in entries {
        let meta = data.meta_for(e);
        let enabled: Vec<_> = meta
            .env
            .iter()
            .filter(|v| v.enabled && crate::model::is_valid_env_key(&v.key))
            .collect();
        if enabled.is_empty() {
            continue;
        }
        if !wrote_env {
            out.push_str("# 条目关联的环境变量\n");
            wrote_env = true;
        }
        out.push_str(&format!("# [{}]\n", e.name));
        for v in enabled {
            out.push_str(&format!("export {}={}\n", v.key, shell_quote(&v.value)));
        }
    }

    guard
        .write_atomic_private(&env_sh, out.as_bytes())
        .map_err(|d| anyhow::anyhow!(d))?;
    Ok(env_sh)
}

/// Export a Fish-compatible environment snippet to `<workspace>/env.fish` with
/// `0600` permissions.
pub fn export_env_fish_with_profile(
    data: &WorkspaceData,
    workspace: &Workspace,
    script_dir: &Path,
    entries: &[Entry],
    profile_override: Option<&str>,
) -> anyhow::Result<PathBuf> {
    let guard = workspace.guard();
    let env_fish = workspace.env_fish_file();
    let bin_dir = workspace.bin_dir();

    let _ = sync_script_links(data, workspace, script_dir, entries)?;

    let mut out = String::new();
    out.push_str("# 由 shshelf 自动生成（Fish）— 请勿直接编辑\n");
    out.push_str(&format!(
        "#   source {}\n\n",
        shell_quote(&env_fish.display().to_string())
    ));
    out.push_str(&format!(
        "fish_add_path -p {}\n\n",
        shell_quote(&bin_dir.display().to_string())
    ));

    let chosen = profile_override
        .and_then(|n| data.profile(n))
        .or_else(|| data.active_profile());
    if let Some(p) = chosen {
        out.push_str(&format!("# 激活的 profile: {}\n", p.name));
        out.push_str(&format!(
            "set -gx SHSHELF_ACTIVE_PROFILE {}\n",
            shell_quote(&p.name)
        ));
        for v in p
            .active_vars()
            .filter(|v| crate::model::is_valid_env_key(&v.key))
        {
            out.push_str(&format_fish_export(&v.key, &v.value, &p.name));
        }
        out.push('\n');
    } else {
        out.push_str("set -e SHSHELF_ACTIVE_PROFILE\n\n");
    }

    let active_profile_name = profile_override
        .or_else(|| chosen.map(|p| p.name.as_str()))
        .unwrap_or(crate::assets::environment::DEFAULT_PROFILE);
    for a in crate::assets::environment::list_envs(data, Some(active_profile_name)) {
        if let crate::core::asset::AssetData::Environment(e) = &a.data {
            if a.managed && e.enabled && crate::model::is_valid_env_key(&e.key) {
                out.push_str(&format_fish_export(&e.key, &e.value, active_profile_name));
            }
        }
    }

    guard
        .write_atomic_private(&env_fish, out.as_bytes())
        .map_err(|d| anyhow::anyhow!(d))?;
    Ok(env_fish)
}

/// Format a POSIX `export` line; `secret://` references fetch from the OS
/// keyring at shell-source time so plaintext is never persisted to `env.sh`.
fn format_sh_export(key: &str, value: &str, default_profile: &str) -> String {
    if let Some((prof, sec_key)) = crate::core::secret::parse_secret_ref(value, default_profile) {
        format!(
            "export {key}=\"$(shshelf secret get {} --profile {})\"\n",
            shell_quote(&sec_key),
            shell_quote(&prof)
        )
    } else {
        format!("export {key}={}\n", shell_quote(value))
    }
}

/// Format a Fish `set -gx` line; `secret://` references fetch from the OS
/// keyring at shell-source time.
fn format_fish_export(key: &str, value: &str, default_profile: &str) -> String {
    if let Some((prof, sec_key)) = crate::core::secret::parse_secret_ref(value, default_profile) {
        format!(
            "set -gx {key} (shshelf secret get {} --profile {})\n",
            shell_quote(&sec_key),
            shell_quote(&prof)
        )
    } else {
        format!("set -gx {key} {}\n", shell_quote(value))
    }
}

/// Generate unified shell loader scripts (`init.sh` for bash/zsh and
/// `init.fish` for Fish) that source the workspace env and aliases files and
/// provide a `shshelf-reload` helper function.
pub fn export_shell_init(workspace: &Workspace) -> anyhow::Result<(PathBuf, PathBuf)> {
    let guard = workspace.guard();
    let init_sh = workspace.init_sh_file();
    let init_fish = workspace.init_fish_file();
    let env_sh = shell_quote(&workspace.env_sh_file().display().to_string());
    let aliases_sh = shell_quote(&workspace.aliases_sh_file().display().to_string());
    let env_fish = shell_quote(&workspace.env_fish_file().display().to_string());
    let aliases_fish = shell_quote(&workspace.aliases_fish_file().display().to_string());

    let sh_body = format!(
        "# 由 shshelf 自动生成（bash / zsh 统一加载器）\n\
         # 将下面这行加入 ~/.zshrc 或 ~/.bashrc：\n\
         #   source {}\n\n\
         [ -f {env_sh} ] && source {env_sh}\n\
         [ -f {aliases_sh} ] && source {aliases_sh}\n\n\
         shshelf-reload() {{\n\
           [ -f {env_sh} ] && source {env_sh}\n\
           [ -f {aliases_sh} ] && source {aliases_sh}\n\
         }}\n",
        shell_quote(&init_sh.display().to_string())
    );

    let fish_body = format!(
        "# 由 shshelf 自动生成（Fish 统一加载器）\n\
         # 将下面这行加入 ~/.config/fish/config.fish：\n\
         #   source {}\n\n\
         test -f {env_fish}; and source {env_fish}\n\
         test -f {aliases_fish}; and source {aliases_fish}\n\n\
         function shshelf-reload\n\
           test -f {env_fish}; and source {env_fish}\n\
           test -f {aliases_fish}; and source {aliases_fish}\n\
         end\n",
        shell_quote(&init_fish.display().to_string())
    );

    guard
        .write_atomic_private(&init_sh, sh_body.as_bytes())
        .map_err(|d| anyhow::anyhow!("写入 init.sh 失败: {d}"))?;
    guard
        .write_atomic_private(&init_fish, fish_body.as_bytes())
        .map_err(|d| anyhow::anyhow!("写入 init.fish 失败: {d}"))?;
    Ok((init_sh, init_fish))
}

/// Reconcile the workspace `bin/` with the scripts that currently exist.
///
/// Returns `(command_name, script_path)` pairs for the generated env.sh.
/// Stale links whose target no longer exists are removed, so the directory
/// never accumulates entries for deleted scripts.
fn sync_script_links(
    data: &WorkspaceData,
    workspace: &Workspace,
    script_dir: &Path,
    entries: &[Entry],
) -> anyhow::Result<Vec<(String, PathBuf)>> {
    let guard = workspace.guard();
    let bin_dir = workspace.bin_dir();
    guard
        .create_dir(&bin_dir)
        .map_err(|d| anyhow::anyhow!("创建 {} 失败: {d}", bin_dir.display()))?;

    // Collect executable scripts from the project scripts/ tree and the
    // workspace's managed assets/scripts/ tree.
    let mut scripts: Vec<(PathBuf, String)> = Vec::new();
    let mut seen_canon: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    for e in entries {
        if !matches!(e.source, Source::ScriptDir(_)) || !e.executable {
            continue;
        }
        let Some(stem) = e.path.file_stem() else {
            continue;
        };
        let stem = stem.to_string_lossy().into_owned();
        if stem.is_empty() {
            continue;
        }
        let canon = std::fs::canonicalize(&e.path).unwrap_or_else(|_| e.path.clone());
        if !seen_canon.insert(canon) {
            continue;
        }
        let rel_parent = e
            .path
            .strip_prefix(script_dir)
            .ok()
            .and_then(|p| p.parent())
            .map(|p| p.to_string_lossy().replace('/', "-"))
            .filter(|s| !s.is_empty())
            .unwrap_or_default();
        scripts.push((e.path.clone(), rel_parent));
    }

    let managed_root = workspace.scripts_dir();
    for asset in data.assets.values() {
        if !asset.managed {
            continue;
        }
        if let crate::core::asset::AssetData::Script(s) = &asset.data {
            if !s.file_path.is_file() {
                continue;
            }
            let executable = std::fs::metadata(&s.file_path)
                .map(|m| crate::model::is_executable(&m))
                .unwrap_or(false);
            if !executable {
                continue;
            }
            let canon = std::fs::canonicalize(&s.file_path).unwrap_or_else(|_| s.file_path.clone());
            if !seen_canon.insert(canon) {
                continue;
            }
            let rel_parent = s
                .file_path
                .strip_prefix(&managed_root)
                .ok()
                .and_then(|p| p.parent())
                .map(|p| p.to_string_lossy().replace('/', "-"))
                .filter(|s| !s.is_empty())
                .unwrap_or_default();
            scripts.push((s.file_path.clone(), rel_parent));
        }
    }

    // Only names that collide get a parent-directory prefix.
    let mut stem_count: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (path, _) in &scripts {
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            *stem_count.entry(stem.to_string()).or_insert(0) += 1;
        }
    }

    let mut wanted: Vec<(String, PathBuf)> = scripts
        .into_iter()
        .filter_map(|(path, rel_parent)| {
            let stem = path.file_stem()?.to_string_lossy().into_owned();
            let collides = stem_count.get(&stem).copied().unwrap_or(0) > 1;
            let cmd = if collides && !rel_parent.is_empty() {
                format!("{rel_parent}-{stem}")
            } else {
                stem
            };
            Some((cmd, path))
        })
        .collect();
    wanted.sort_by(|a, b| a.0.cmp(&b.0));
    wanted.dedup_by(|a, b| a.0 == b.0);

    let wanted_names: std::collections::HashSet<&str> =
        wanted.iter().map(|(c, _)| c.as_str()).collect();

    // Remove links that no longer correspond to a live script.
    if let Ok(read) = std::fs::read_dir(&bin_dir) {
        for dent in read.flatten() {
            let p = dent.path();
            let name = dent.file_name().to_string_lossy().into_owned();
            let stale = match std::fs::read_link(&p) {
                Ok(target) => {
                    let resolved = bin_dir.join(&target);
                    !resolved.exists() || !wanted_names.contains(name.as_str())
                }
                Err(_) => true,
            };
            if stale {
                let _ = guard.remove(&p);
            }
        }
    }

    // Create relative symlinks so the farm survives moving the project.
    let bin_canon = std::fs::canonicalize(&bin_dir).unwrap_or_else(|_| bin_dir.clone());
    for (cmd, src) in &wanted {
        let link = bin_dir.join(cmd);
        let src_canon = std::fs::canonicalize(src).unwrap_or_else(|_| src.clone());
        let rel = relative_from(&bin_canon, &src_canon);
        if let Err(d) = guard.symlink(&link, &rel) {
            // Fall back to an absolute target if relative resolution hiccups.
            guard.symlink(&link, src).map_err(|_| anyhow::anyhow!(d))?;
        }
    }

    Ok(wanted)
}

/// Move a project file into the workspace `trash/` and record it.
///
/// Nothing is ever hard-deleted here: the file is `rename`d within the
/// workspace/project, which is atomic on the same filesystem. A cross-device
/// rename falls back to copy-then-remove.
pub fn trash_file(
    data: &mut WorkspaceData,
    workspace: &Workspace,
    file: &Path,
) -> anyhow::Result<TrashItem> {
    let guard = workspace.guard();
    if !guard.allows(file) {
        anyhow::bail!("拒绝删除项目目录之外的文件: {}", file.display());
    }
    if !file.is_file() {
        anyhow::bail!("只能删除文件: {}", file.display());
    }
    let size = std::fs::metadata(file).map(|m| m.len()).unwrap_or(0);
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    // A unique id: timestamp plus a short hash of the path.
    let path_hash = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        file.hash(&mut h);
        h.finish() % 0xffff
    };
    let id = format!("{at}-{path_hash:04x}");

    let dest_dir = workspace.trash_dir().join(&id);
    guard
        .create_dir(&dest_dir)
        .map_err(|d| anyhow::anyhow!(d))?;
    let dest = dest_dir.join(
        file.file_name()
            .map(|n| n.to_owned())
            .unwrap_or_else(|| std::ffi::OsString::from("file")),
    );

    match guard.rename(file, &dest) {
        Ok(()) => {}
        Err(_) => {
            // Cross-device: copy then remove the original.
            guard
                .copy(file, &dest)
                .map_err(|d| anyhow::anyhow!("复制到回收站失败: {d}"))?;
            guard
                .remove(file)
                .map_err(|d| anyhow::anyhow!("删除原文件失败: {d}"))?;
        }
    }

    let item = TrashItem {
        id,
        original: file.to_path_buf(),
        at,
        size,
        asset_id: None,
    };
    data.trash.insert(0, item.clone());
    Ok(item)
}

/// Put a trashed file back where it came from.
pub fn restore_trashed(
    data: &mut WorkspaceData,
    workspace: &Workspace,
    id: &str,
) -> anyhow::Result<PathBuf> {
    let item = data
        .trash_item(id)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("回收站里没有 id={id} 的条目"))?;
    let guard = workspace.guard();
    if !guard.allows(&item.original) {
        anyhow::bail!("原路径在项目目录之外: {}", item.original.display());
    }
    let src = workspace.trash_dir().join(&item.id).join(
        item.original
            .file_name()
            .map(|n| n.to_owned())
            .unwrap_or_else(|| std::ffi::OsString::from("file")),
    );
    if !src.exists() {
        anyhow::bail!("回收站里的文件已不存在: {}", src.display());
    }
    if item.original.exists() {
        anyhow::bail!("目标位置已有同名文件: {}", item.original.display());
    }
    if let Some(parent) = item.original.parent() {
        guard.create_dir(parent).map_err(|d| anyhow::anyhow!(d))?;
    }
    match guard.rename(&src, &item.original) {
        Ok(()) => {}
        Err(_) => {
            guard
                .copy(&src, &item.original)
                .map_err(|d| anyhow::anyhow!("恢复失败: {d}"))?;
            let _ = guard.remove(&src);
        }
    }
    // Drop the now-empty trash directory and the record.
    let _ = std::fs::remove_dir(workspace.trash_dir().join(&item.id));
    data.trash.retain(|t| t.id != id);
    Ok(item.original)
}

/// Permanently delete one trashed file (explicit user action only).
pub fn purge_trashed(
    data: &mut WorkspaceData,
    workspace: &Workspace,
    id: &str,
) -> anyhow::Result<()> {
    let item = data
        .trash_item(id)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("回收站里没有 id={id} 的条目"))?;
    let dir = workspace.trash_dir().join(&item.id);
    workspace
        .guard()
        .remove_tree(&dir)
        .map_err(|d| anyhow::anyhow!("清空失败: {d}"))?;
    data.trash.retain(|t| t.id != id);
    Ok(())
}

/// Purge everything trashed more than `days` days ago; returns how many.
pub fn purge_older_than(
    data: &mut WorkspaceData,
    workspace: &Workspace,
    days: i64,
    now: i64,
) -> usize {
    let cutoff = now - days * 86_400;
    let expired: Vec<String> = data
        .trash
        .iter()
        .filter(|t| t.at < cutoff)
        .map(|t| t.id.clone())
        .collect();
    let mut n = 0;
    for id in expired {
        if purge_trashed(data, workspace, &id).is_ok() {
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::asset::ProfileVar;
    use crate::model::Kind;

    struct TempWorkspace(Workspace);

    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.0.root());
        }
    }

    fn tmp_ws(name: &str) -> TempWorkspace {
        let root = std::env::temp_dir().join(format!("shshelf-ops-{name}"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("scripts/dev")).unwrap();
        std::fs::create_dir_all(root.join("scripts/net")).unwrap();
        let ws = Workspace::at(root);
        ws.init().unwrap();
        TempWorkspace(ws)
    }

    fn make_script(dir: &Path, name: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, "#!/usr/bin/env bash\necho hi\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    fn entry(scripts_dir: &Path, path: &Path) -> Entry {
        Entry {
            id: format!("script:{}", path.display()),
            name: path.file_name().unwrap().to_string_lossy().into_owned(),
            kind: Kind::Script,
            path: path.to_path_buf(),
            origin: None,
            executable: true,
            in_path: false,
            size: 0,
            modified: None,
            path_dir: None,
            source: Source::ScriptDir(scripts_dir.to_path_buf()),
            auto_note: None,
            line_no: None,
            raw_def: None,
            health: Default::default(),
        }
    }

    fn var(k: &str, v: &str) -> ProfileVar {
        ProfileVar {
            key: k.into(),
            value: v.into(),
            enabled: true,
            ..Default::default()
        }
    }

    #[test]
    fn export_creates_extensionless_links() {
        let ws = tmp_ws("links");
        let scripts = ws.0.root().join("scripts");
        let a = make_script(&scripts.join("dev"), "serve.sh");
        let entries = vec![entry(&scripts, &a)];
        let data = WorkspaceData::new();
        export_env_sh(&data, &ws.0, &scripts, &entries).unwrap();

        let link = ws.0.bin_dir().join("serve");
        assert!(link.exists());
        assert!(std::fs::read_link(&link).unwrap().is_relative());
        assert!(!ws.0.bin_dir().join("serve.sh").exists(), "no .sh link");
    }

    #[test]
    fn colliding_names_get_parent_prefix() {
        let ws = tmp_ws("collide");
        let scripts = ws.0.root().join("scripts");
        let a = make_script(&scripts.join("dev"), "run.sh");
        let b = make_script(&scripts.join("net"), "run.sh");
        let entries = vec![entry(&scripts, &a), entry(&scripts, &b)];
        export_env_sh(&WorkspaceData::new(), &ws.0, &scripts, &entries).unwrap();

        assert!(ws.0.bin_dir().join("dev-run").exists());
        assert!(ws.0.bin_dir().join("net-run").exists());
        assert!(!ws.0.bin_dir().join("run").exists());
    }

    #[test]
    fn export_removes_stale_links() {
        let ws = tmp_ws("stale");
        let scripts = ws.0.root().join("scripts");
        let a = make_script(&scripts.join("dev"), "gone.sh");
        export_env_sh(
            &WorkspaceData::new(),
            &ws.0,
            &scripts,
            &[entry(&scripts, &a)],
        )
        .unwrap();
        assert!(ws.0.bin_dir().join("gone").exists());

        std::fs::remove_file(&a).unwrap();
        export_env_sh(&WorkspaceData::new(), &ws.0, &scripts, &[]).unwrap();
        assert!(!ws.0.bin_dir().join("gone").exists(), "stale link removed");
    }

    #[test]
    fn env_sh_adds_exactly_one_path_entry() {
        let ws = tmp_ws("onepath");
        let scripts = ws.0.root().join("scripts");
        let a = make_script(&scripts.join("dev"), "x.sh");
        let b = make_script(&scripts.join("net"), "y.sh");
        export_env_sh(
            &WorkspaceData::new(),
            &ws.0,
            &scripts,
            &[entry(&scripts, &a), entry(&scripts, &b)],
        )
        .unwrap();
        let text = std::fs::read_to_string(ws.0.env_sh_file()).unwrap();
        assert_eq!(text.matches("export PATH=").count(), 1, "{text}");
    }

    #[test]
    fn profile_switch_changes_export() {
        let ws = tmp_ws("switch");
        let scripts = ws.0.root().join("scripts");
        let mut data = WorkspaceData::new();
        data.ensure_profile("dev");
        data.set_profile_vars("dev", vec![var("API_URL", "http://localhost:3000")]);
        data.ensure_profile("prod");
        data.set_profile_vars("prod", vec![var("API_URL", "https://api.example.com")]);

        data.set_active_profile("dev");
        export_env_sh(&data, &ws.0, &scripts, &[]).unwrap();
        let dev = std::fs::read_to_string(ws.0.env_sh_file()).unwrap();
        assert!(dev.contains("API_URL=http://localhost:3000"), "{dev}");

        data.set_active_profile("prod");
        export_env_sh(&data, &ws.0, &scripts, &[]).unwrap();
        let prod = std::fs::read_to_string(ws.0.env_sh_file()).unwrap();
        assert!(prod.contains("API_URL=https://api.example.com"), "{prod}");
        assert!(
            !prod.contains("localhost:3000"),
            "no dev vars leak:\n{prod}"
        );
    }

    #[test]
    fn disabled_profile_var_not_exported() {
        let ws = tmp_ws("disabled");
        let scripts = ws.0.root().join("scripts");
        let mut data = WorkspaceData::new();
        data.ensure_profile("dev");
        let mut v = var("SECRET", "x");
        v.enabled = false;
        data.set_profile_vars("dev", vec![v]);
        data.set_active_profile("dev");
        export_env_sh(&data, &ws.0, &scripts, &[]).unwrap();
        let text = std::fs::read_to_string(ws.0.env_sh_file()).unwrap();
        assert!(!text.contains("SECRET"), "{text}");
    }

    #[test]
    fn profile_override_does_not_mutate_state() {
        let ws = tmp_ws("override");
        let scripts = ws.0.root().join("scripts");
        let mut data = WorkspaceData::new();
        data.ensure_profile("dev");
        data.set_profile_vars("dev", vec![var("A", "1")]);
        data.ensure_profile("prod");
        data.set_profile_vars("prod", vec![var("A", "2")]);
        data.set_active_profile("dev");

        export_env_sh_with_profile(&data, &ws.0, &scripts, &[], Some("prod")).unwrap();
        let text = std::fs::read_to_string(ws.0.env_sh_file()).unwrap();
        assert!(text.contains("A=2"), "{text}");
        assert_eq!(data.active_profile.as_deref(), Some("dev"));
    }

    #[test]
    fn export_skips_invalid_env_keys() {
        let ws = tmp_ws("invalid-key");
        let scripts = ws.0.root().join("scripts");
        let mut data = WorkspaceData::new();
        data.ensure_profile("dev");
        data.set_profile_vars(
            "dev",
            vec![
                var("VALID_VAR", "1"),
                ProfileVar {
                    key: "BAD; rm -rf /".into(),
                    value: "2".into(),
                    enabled: true,
                    ..Default::default()
                },
            ],
        );
        data.set_active_profile("dev");
        export_env_sh(&data, &ws.0, &scripts, &[]).unwrap();
        let text = std::fs::read_to_string(ws.0.env_sh_file()).unwrap();
        assert!(text.contains("export VALID_VAR=1"));
        assert!(!text.contains("rm -rf"));
    }

    #[test]
    fn trash_restore_roundtrip() {
        let ws = tmp_ws("roundtrip");
        let file = ws.0.root().join("scripts/dev/gone.sh");
        std::fs::write(&file, "#!/bin/sh\necho hi\n").unwrap();

        let mut data = WorkspaceData::new();
        let item = trash_file(&mut data, &ws.0, &file).unwrap();
        assert!(!file.exists(), "original moved away");
        assert_eq!(data.trash.len(), 1);
        assert!(ws.0.trash_dir().join(&item.id).exists());

        restore_trashed(&mut data, &ws.0, &item.id).unwrap();
        assert!(file.exists(), "file restored");
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "#!/bin/sh\necho hi\n"
        );
        assert!(data.trash.is_empty());
    }

    #[test]
    fn trash_refuses_outside_workspace() {
        let ws = tmp_ws("outside");
        let mut data = WorkspaceData::new();
        let outside =
            std::env::temp_dir().join(format!("shshelf-outside-{}.txt", std::process::id()));
        std::fs::write(&outside, "keep").unwrap();
        let err = trash_file(&mut data, &ws.0, &outside);
        assert!(err.is_err());
        assert!(outside.exists(), "项目外文件未被动");
        let _ = std::fs::remove_file(&outside);
        assert!(data.trash.is_empty());
    }

    #[test]
    fn purge_removes_from_disk() {
        let ws = tmp_ws("purge");
        let file = ws.0.root().join("scripts/dev/x.sh");
        std::fs::write(&file, "x").unwrap();
        let mut data = WorkspaceData::new();
        let item = trash_file(&mut data, &ws.0, &file).unwrap();
        assert!(ws.0.trash_dir().join(&item.id).exists());
        purge_trashed(&mut data, &ws.0, &item.id).unwrap();
        assert!(!ws.0.trash_dir().join(&item.id).exists());
        assert!(data.trash.is_empty());
    }

    #[test]
    fn purge_older_than_respects_age() {
        let ws = tmp_ws("age");
        let old = ws.0.root().join("scripts/dev/old.sh");
        let fresh = ws.0.root().join("scripts/dev/fresh.sh");
        std::fs::write(&old, "o").unwrap();
        std::fs::write(&fresh, "f").unwrap();
        let mut data = WorkspaceData::new();
        let a = trash_file(&mut data, &ws.0, &old).unwrap();
        let b = trash_file(&mut data, &ws.0, &fresh).unwrap();
        if let Some(t) = data.trash.iter_mut().find(|t| t.id == a.id) {
            t.at = 1_000_000;
        }
        let now = 1_000_000 + 40 * 86_400;
        let n = purge_older_than(&mut data, &ws.0, 30, now);
        assert_eq!(n, 1, "only the old item is purged");
        assert!(data.trash.iter().any(|t| t.id == b.id), "fresh kept");
    }

    #[test]
    fn restore_fails_when_target_exists() {
        let ws = tmp_ws("conflict");
        let file = ws.0.root().join("scripts/dev/y.sh");
        std::fs::write(&file, "original").unwrap();
        let mut data = WorkspaceData::new();
        let item = trash_file(&mut data, &ws.0, &file).unwrap();
        std::fs::write(&file, "newcomer").unwrap();
        let err = restore_trashed(&mut data, &ws.0, &item.id);
        assert!(err.is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "newcomer");
        assert!(ws.0.trash_dir().join(&item.id).exists());
    }
}
