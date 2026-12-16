//! Persistent metadata store: notes, tags, launch commands, per-entry env.
//!
//! Lives inside the project at `<project>/.shshelf/store.json`. Nothing is ever
//! written outside the project directory — see [`crate::safety`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Context;
use serde::{Deserialize, Serialize};

use crate::launch::shell_quote;
use crate::model::{Entry, Meta, Source};
use crate::safety::Guard;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub version: u32,
    /// id -> user metadata
    #[serde(default)]
    pub entries: BTreeMap<String, Meta>,
    /// Directories the user wants to keep an eye on (advisory only).
    #[serde(default)]
    pub watch_paths: Vec<PathBuf>,
    /// Switchable environment sets, e.g. `dev` / `prod`.
    #[serde(default)]
    pub profiles: Vec<crate::model::Profile>,
    /// Name of the active profile; `None` means no profile is applied.
    #[serde(default)]
    pub active_profile: Option<String>,
    /// Files currently in `.shshelf/trash/`.
    #[serde(default)]
    pub trash: Vec<crate::model::TrashItem>,
}

#[derive(Debug, Clone)]
pub struct Paths {
    pub store: PathBuf,
    pub env_sh: PathBuf,
    /// Link farm: one extension-less symlink per script, added to PATH.
    pub bin_dir: PathBuf,
    /// Where deleted files wait to be restored or purged.
    pub trash_dir: PathBuf,
    pub guard: Guard,
}

impl Paths {
    /// Locate every file the legacy `Store` owns inside the given workspace.
    ///
    /// The store file is `store.json`, deliberately *not* the repository's
    /// `assets.json`: the two formats are different, and sharing a path would let
    /// either one overwrite the other (an imported v1 store was being clobbered
    /// by the repository's own save on first run).
    pub fn for_workspace(workspace: &crate::storage::Workspace) -> Self {
        Self {
            store: workspace.store_dir().join("store.json"),
            env_sh: workspace.root().join("env.sh"),
            bin_dir: workspace.root().join("bin"),
            trash_dir: workspace.trash_dir(),
            guard: workspace.guard(),
        }
    }

    /// Legacy layout: everything under `<project>/.shshelf/`. Only used to find
    /// and migrate state written by v0.1.0.
    #[allow(dead_code)]
    pub fn legacy_project_local() -> Self {
        let guard = Guard::new(Guard::detect_project_root());
        let data_dir = guard.root().join(".shshelf");
        Self {
            store: data_dir.join("store.json"),
            env_sh: data_dir.join("env.sh"),
            bin_dir: data_dir.join("bin"),
            trash_dir: data_dir.join("trash"),
            guard,
        }
    }
}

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

impl Store {
    pub fn load(paths: &Paths) -> anyhow::Result<Self> {
        if !paths.store.exists() {
            // First run in this workspace: adopt the pre-workspace store if one
            // exists. The repository/backup step happens in migration, which
            // runs first and leaves a copy under `backups/`.
            if let Some(legacy) = crate::storage::migration::detect_legacy_store() {
                let text = std::fs::read_to_string(&legacy)
                    .with_context(|| format!("reading {}", legacy.display()))?;
                let mut store: Store = serde_json::from_str(&text)
                    .with_context(|| format!("parsing {}", legacy.display()))?;
                if store.version == 0 {
                    store.version = 1;
                }
                store.seed_watch_paths();
                store.save(paths)?;
                return Ok(store);
            }
            let mut s = Store {
                version: 1,
                ..Default::default()
            };
            s.seed_watch_paths();
            return Ok(s);
        }
        let text = std::fs::read_to_string(&paths.store)
            .with_context(|| format!("reading {}", paths.store.display()))?;
        let mut store: Store = serde_json::from_str(&text)
            .with_context(|| format!("parsing {}", paths.store.display()))?;
        if store.version == 0 {
            store.version = 1;
        }
        store.seed_watch_paths();
        Ok(store)
    }

    /// Record directories that exist but may not be on PATH. Purely advisory.
    fn seed_watch_paths(&mut self) {
        let home = crate::model::user_home();
        for c in [home.join("go/bin"), home.join(".npm-global/bin")] {
            if c.is_dir() && !self.watch_paths.contains(&c) {
                self.watch_paths.push(c);
            }
        }
    }

    pub fn save(&self, paths: &Paths) -> anyhow::Result<()> {
        let text = serde_json::to_string_pretty(self)?;
        // Atomic: a crash mid-write must not leave a truncated store behind.
        paths
            .guard
            .write_atomic(&paths.store, text.as_bytes())
            .map_err(|d| anyhow::anyhow!(d))?;
        Ok(())
    }

    /// Safely export a shell snippet to `<project>/.shshelf/env.sh`.
    /// Never modifies `~/.zshrc` or `~/.bashrc`; the user can optionally `source` it.
    ///
    /// Scripts are not exposed by adding every directory to PATH. Instead each
    /// script gets one extension-less symlink in the workspace `bin/`, so PATH stays
    /// short and scripts are callable by name (`db-dump` rather than
    /// `db-dump.sh`). Only that single directory is added to PATH.
    pub fn export_env_sh(
        &self,
        paths: &Paths,
        script_dir: &Path,
        entries: &[Entry],
    ) -> anyhow::Result<PathBuf> {
        self.export_env_sh_with_profile(paths, script_dir, entries, None)
    }

    /// Export with an explicit profile override; `None` uses the saved active
    /// profile. Used by `shshelf export-env --profile prod` so a script can pick a
    /// profile without mutating the user's saved choice.
    pub fn export_env_sh_with_profile(
        &self,
        paths: &Paths,
        script_dir: &Path,
        entries: &[Entry],
        profile_override: Option<&str>,
    ) -> anyhow::Result<PathBuf> {
        let mut out = String::new();
        out.push_str("# 由 shshelf 自动生成 — 请勿直接编辑\n");
        out.push_str("# 如需生效，可手动将下面这行加入 ~/.zshrc 或 ~/.bashrc：\n");
        out.push_str(&format!(
            "#   source {}\n\n",
            shell_quote(&paths.env_sh.display().to_string())
        ));

        // Build the link farm: one extension-less name per script.
        let links = self.sync_script_links(paths, script_dir, entries)?;

        out.push_str("# 脚本统一通过工作空间的 bin/ 暴露，只往 PATH 加这一个目录\n");
        let d = shell_quote(&paths.bin_dir.display().to_string());
        out.push_str(&format!(
            "case \":$PATH:\" in *:{d}:*) ;; *) export PATH={d}:\"$PATH\" ;; esac\n"
        ));
        if links.is_empty() {
            out.push_str("#（目前没有可执行的脚本）\n");
        } else {
            out.push_str("# 可直接调用的脚本:\n");
            for (cmd, src) in &links {
                let rel = src.strip_prefix(paths.guard.root());
                let shown = rel
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|_| src.display().to_string());
                out.push_str(&format!("#   {cmd:<24} → {shown}\n"));
            }
        }
        out.push('\n');

        // Active profile: a named environment set applied to every run.
        let chosen = profile_override
            .and_then(|n| self.profile(n))
            .or_else(|| self.active_profile());
        if let Some(p) = chosen {
            out.push_str(&format!("# 激活的 profile: {}\n", p.name));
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
                out.push_str(&format!("export {}={}\n", v.key, shell_quote(&v.value)));
            }
            out.push('\n');
        }

        // Export enabled per-entry env vars.
        let mut wrote_env = false;
        for e in entries {
            let meta = self.meta(&e.id);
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

        paths
            .guard
            .write(&paths.env_sh, out.as_bytes())
            .map_err(|d| anyhow::anyhow!(d))?;
        Ok(paths.env_sh.clone())
    }

    /// Reconcile the workspace `bin/` with the scripts that currently exist.
    ///
    /// Returns `(command_name, script_path)` pairs for the generated env.sh.
    /// Stale links whose target no longer exists are removed, so the directory
    /// never accumulates entries for deleted scripts.
    fn sync_script_links(
        &self,
        paths: &Paths,
        script_dir: &Path,
        entries: &[Entry],
    ) -> anyhow::Result<Vec<(String, PathBuf)>> {
        let guard = &paths.guard;
        guard
            .create_dir(&paths.bin_dir)
            .map_err(|d| anyhow::anyhow!("创建 {} 失败: {d}", paths.bin_dir.display()))?;

        // Collect executable scripts from the scripts/ tree.
        let mut scripts: Vec<(PathBuf, String)> = Vec::new();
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

        // Only names that collide get a parent-directory prefix.
        let mut stem_count: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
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
        if let Ok(read) = std::fs::read_dir(&paths.bin_dir) {
            for dent in read.flatten() {
                let p = dent.path();
                let name = dent.file_name().to_string_lossy().into_owned();
                let stale = match std::fs::read_link(&p) {
                    Ok(target) => {
                        let resolved = paths.bin_dir.join(&target);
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
        let bin_canon =
            std::fs::canonicalize(&paths.bin_dir).unwrap_or_else(|_| paths.bin_dir.clone());
        for (cmd, src) in &wanted {
            let link = paths.bin_dir.join(cmd);
            let src_canon = std::fs::canonicalize(src).unwrap_or_else(|_| src.clone());
            let rel = relative_from(&bin_canon, &src_canon);
            if let Err(d) = guard.symlink(&link, &rel) {
                // Fall back to an absolute target if relative resolution hiccups.
                guard.symlink(&link, src).map_err(|_| anyhow::anyhow!(d))?;
            }
        }

        Ok(wanted)
    }

    pub fn meta(&self, id: &str) -> Meta {
        self.entries.get(id).cloned().unwrap_or_default()
    }

    pub fn set_note(&mut self, id: &str, note: &str) {
        let m = self.entries.entry(id.to_string()).or_default();
        m.note = note.to_string();
    }

    pub fn set_command(&mut self, id: &str, command: &str) {
        let m = self.entries.entry(id.to_string()).or_default();
        m.command = command.to_string();
    }

    pub fn toggle_favorite(&mut self, id: &str) -> bool {
        let m = self.entries.entry(id.to_string()).or_default();
        m.favorite = !m.favorite;
        m.favorite
    }

    pub fn set_tags(&mut self, id: &str, tags: Vec<String>) {
        let m = self.entries.entry(id.to_string()).or_default();
        m.tags = tags;
    }

    pub fn set_env(&mut self, id: &str, env: Vec<crate::model::EnvVar>) {
        let m = self.entries.entry(id.to_string()).or_default();
        m.env = env;
    }

    /// Record the outcome of a run and remember the arguments used.
    pub fn record_run(&mut self, id: &str, record: crate::model::RunRecord) {
        let m = self.entries.entry(id.to_string()).or_default();
        if !record.args.trim().is_empty() {
            m.param_history.retain(|a| a != &record.args);
            m.param_history.insert(0, record.args.clone());
            m.param_history.truncate(10);
        }
        m.last_run = Some(record);
    }

    /// Most recent argument strings for an entry, newest first.
    pub fn param_history(&self, id: &str) -> Vec<String> {
        self.entries
            .get(id)
            .map(|m| m.param_history.clone())
            .unwrap_or_default()
    }

    // ---- Profiles -------------------------------------------------------

    pub fn profile(&self, name: &str) -> Option<&crate::model::Profile> {
        self.profiles.iter().find(|p| p.name == name)
    }

    pub fn active_profile(&self) -> Option<&crate::model::Profile> {
        self.active_profile.as_deref().and_then(|n| self.profile(n))
    }

    /// Create a profile if it does not exist; returns whether it was created.
    pub fn ensure_profile(&mut self, name: &str) -> bool {
        if self.profile(name).is_some() {
            return false;
        }
        self.profiles.push(crate::model::Profile::new(name));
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

    pub fn set_profile_vars(&mut self, name: &str, vars: Vec<crate::model::EnvVar>) {
        if let Some(p) = self.profiles.iter_mut().find(|p| p.name == name) {
            p.vars = vars;
        }
    }

    pub fn remove_profile(&mut self, name: &str) -> bool {
        let before = self.profiles.len();
        self.profiles.retain(|p| p.name != name);
        if self.active_profile.as_deref() == Some(name) {
            self.active_profile = None;
        }
        self.profiles.len() != before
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

    // ---- Trash ----------------------------------------------------------

    /// Move a project file into `.shshelf/trash/<id>/` and record it.
    ///
    /// Nothing is ever hard-deleted here: the file is `rename`d within the
    /// project, which is atomic on the same filesystem. A cross-device rename
    /// falls back to copy-then-remove.
    pub fn trash_file(
        &mut self,
        paths: &Paths,
        file: &Path,
    ) -> anyhow::Result<crate::model::TrashItem> {
        if !paths.guard.allows(file) {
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

        let dest_dir = paths.trash_dir.join(&id);
        paths
            .guard
            .create_dir(&dest_dir)
            .map_err(|d| anyhow::anyhow!(d))?;
        let dest = dest_dir.join(
            file.file_name()
                .map(|n| n.to_owned())
                .unwrap_or_else(|| std::ffi::OsString::from("file")),
        );

        match paths.guard.rename(file, &dest) {
            Ok(()) => {}
            Err(_) => {
                // Cross-device: copy then remove the original.
                paths
                    .guard
                    .copy(file, &dest)
                    .map_err(|d| anyhow::anyhow!("复制到回收站失败: {d}"))?;
                paths
                    .guard
                    .remove(file)
                    .map_err(|d| anyhow::anyhow!("删除原文件失败: {d}"))?;
            }
        }

        let item = crate::model::TrashItem {
            id,
            original: file.to_path_buf(),
            at,
            size,
        };
        self.trash.insert(0, item.clone());
        Ok(item)
    }

    pub fn trash_item(&self, id: &str) -> Option<&crate::model::TrashItem> {
        self.trash.iter().find(|t| t.id == id)
    }

    /// Put a trashed file back where it came from.
    pub fn restore_trashed(&mut self, paths: &Paths, id: &str) -> anyhow::Result<PathBuf> {
        let item = self
            .trash_item(id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("回收站里没有 id={id} 的条目"))?;
        if !paths.guard.allows(&item.original) {
            anyhow::bail!("原路径在项目目录之外: {}", item.original.display());
        }
        let src = paths.trash_dir.join(&item.id).join(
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
            paths
                .guard
                .create_dir(parent)
                .map_err(|d| anyhow::anyhow!(d))?;
        }
        match paths.guard.rename(&src, &item.original) {
            Ok(()) => {}
            Err(_) => {
                paths
                    .guard
                    .copy(&src, &item.original)
                    .map_err(|d| anyhow::anyhow!("恢复失败: {d}"))?;
                let _ = paths.guard.remove(&src);
            }
        }
        // Drop the now-empty trash directory and the record.
        let _ = std::fs::remove_dir(paths.trash_dir.join(&item.id));
        self.trash.retain(|t| t.id != id);
        Ok(item.original)
    }

    /// Permanently delete one trashed file (explicit user action only).
    pub fn purge_trashed(&mut self, paths: &Paths, id: &str) -> anyhow::Result<()> {
        let item = self
            .trash_item(id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("回收站里没有 id={id} 的条目"))?;
        let dir = paths.trash_dir.join(&item.id);
        paths
            .guard
            .remove_tree(&dir)
            .map_err(|d| anyhow::anyhow!("清空失败: {d}"))?;
        self.trash.retain(|t| t.id != id);
        Ok(())
    }

    /// Purge everything trashed more than `days` days ago; returns how many.
    pub fn purge_older_than(&mut self, paths: &Paths, days: i64, now: i64) -> usize {
        let cutoff = now - days * 86_400;
        let expired: Vec<String> = self
            .trash
            .iter()
            .filter(|t| t.at < cutoff)
            .map(|t| t.id.clone())
            .collect();
        let mut n = 0;
        for id in expired {
            if self.purge_trashed(paths, &id).is_ok() {
                n += 1;
            }
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deletes its directory on drop so the suite leaves nothing in /tmp.
    struct TempRoot(PathBuf);

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl std::ops::Deref for TempRoot {
        type Target = PathBuf;
        fn deref(&self) -> &PathBuf {
            &self.0
        }
    }

    fn tmp_root(name: &str) -> TempRoot {
        let p = std::env::temp_dir().join(format!("shshelf-store-{name}"));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(p.join("scripts/dev")).unwrap();
        std::fs::create_dir_all(p.join("scripts/net")).unwrap();
        TempRoot(std::fs::canonicalize(&p).unwrap())
    }

    fn make_script(dir: &Path, name: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, "#!/usr/bin/env bash\necho hi\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    fn paths_for(root: &Path) -> Paths {
        let data_dir = root.join(".shshelf");
        Paths {
            store: data_dir.join("store.json"),
            env_sh: data_dir.join("env.sh"),
            bin_dir: data_dir.join("bin"),
            trash_dir: data_dir.join("trash"),
            guard: Guard::new(root.to_path_buf()),
        }
    }

    fn entry(root: &Path, path: &Path) -> Entry {
        Entry {
            id: format!("script:{}", path.display()),
            name: path.file_name().unwrap().to_string_lossy().into_owned(),
            kind: crate::model::Kind::Script,
            path: path.to_path_buf(),
            origin: None,
            executable: true,
            in_path: false,
            size: 0,
            modified: None,
            path_dir: None,
            source: Source::ScriptDir(root.to_path_buf()),
            auto_note: None,
            line_no: None,
            raw_def: None,
            health: Default::default(),
        }
    }

    #[test]
    fn creates_extensionless_links() {
        let root = tmp_root("links");
        let paths = paths_for(&root);
        let a = make_script(&root.join("scripts/dev"), "serve.sh");
        let entries = vec![entry(&root, &a)];
        let store = Store::default();
        store
            .export_env_sh(&paths, &root.join("scripts"), &entries)
            .unwrap();

        let link = paths.bin_dir.join("serve");
        assert!(link.exists(), "link should exist");
        assert!(std::fs::read_link(&link).unwrap().is_relative());
        assert!(!paths.bin_dir.join("serve.sh").exists(), "no .sh link");
    }

    #[test]
    fn colliding_names_get_parent_prefix() {
        let root = tmp_root("collide");
        let paths = paths_for(&root);
        let a = make_script(&root.join("scripts/dev"), "run.sh");
        let b = make_script(&root.join("scripts/net"), "run.sh");
        let entries = vec![entry(&root, &a), entry(&root, &b)];
        Store::default()
            .export_env_sh(&paths, &root.join("scripts"), &entries)
            .unwrap();

        assert!(paths.bin_dir.join("dev-run").exists());
        assert!(paths.bin_dir.join("net-run").exists());
        assert!(!paths.bin_dir.join("run").exists());
    }

    #[test]
    fn removes_links_for_deleted_scripts() {
        let root = tmp_root("stale");
        let paths = paths_for(&root);
        let a = make_script(&root.join("scripts/dev"), "gone.sh");
        let store = Store::default();
        store
            .export_env_sh(&paths, &root.join("scripts"), &[entry(&root, &a)])
            .unwrap();
        assert!(paths.bin_dir.join("gone").exists());

        std::fs::remove_file(&a).unwrap();
        store
            .export_env_sh(&paths, &root.join("scripts"), &[])
            .unwrap();
        assert!(!paths.bin_dir.join("gone").exists(), "stale link removed");
    }

    #[test]
    fn env_sh_adds_exactly_one_path_entry() {
        let root = tmp_root("onepath");
        let paths = paths_for(&root);
        let a = make_script(&root.join("scripts/dev"), "x.sh");
        let b = make_script(&root.join("scripts/net"), "y.sh");
        Store::default()
            .export_env_sh(
                &paths,
                &root.join("scripts"),
                &[entry(&root, &a), entry(&root, &b)],
            )
            .unwrap();
        let text = std::fs::read_to_string(&paths.env_sh).unwrap();
        let exports = text.matches("export PATH=").count();
        assert_eq!(exports, 1, "only one PATH export:\n{text}");
    }
}

#[cfg(test)]
mod run_tests {
    use super::*;

    #[test]
    fn records_run_and_keeps_history() {
        let mut s = Store::default();
        let rec = |code, args: &str| crate::model::RunRecord {
            at: 100,
            duration_ms: 5,
            exit_code: Some(code),
            args: args.to_string(),
        };
        s.record_run("x", rec(0, "--full"));
        s.record_run("x", rec(1, "--dry"));
        // Newest first.
        assert_eq!(s.param_history("x"), vec!["--dry", "--full"]);
        assert!(!s.meta("x").last_run.as_ref().unwrap().ok());

        // Repeating an old arg moves it to the front without duplicating.
        s.record_run("x", rec(0, "--full"));
        assert_eq!(s.param_history("x"), vec!["--full", "--dry"]);
    }

    #[test]
    fn empty_args_are_not_stored_in_history() {
        let mut s = Store::default();
        s.record_run(
            "y",
            crate::model::RunRecord {
                at: 0,
                duration_ms: 1,
                exit_code: Some(0),
                args: "   ".into(),
            },
        );
        assert!(s.param_history("y").is_empty());
    }

    #[test]
    fn history_is_capped() {
        let mut s = Store::default();
        for i in 0..15 {
            s.record_run(
                "z",
                crate::model::RunRecord {
                    at: i,
                    duration_ms: 1,
                    exit_code: Some(0),
                    args: format!("--a{i}"),
                },
            );
        }
        assert_eq!(s.param_history("z").len(), 10);
        assert_eq!(s.param_history("z")[0], "--a14");
    }
}

#[cfg(test)]
mod profile_trash_tests {
    use super::*;

    /// Deletes its directory on drop so the suite leaves nothing in /tmp.
    struct TempRoot(PathBuf);

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl std::ops::Deref for TempRoot {
        type Target = PathBuf;
        fn deref(&self) -> &PathBuf {
            &self.0
        }
    }

    fn setup(name: &str) -> (TempRoot, Paths) {
        let root = std::env::temp_dir().join(format!("shshelf-pt-{name}"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("scripts/dev")).unwrap();
        let data_dir = root.join(".shshelf");
        let paths = Paths {
            store: data_dir.join("store.json"),
            env_sh: data_dir.join("env.sh"),
            bin_dir: data_dir.join("bin"),
            trash_dir: data_dir.join("trash"),
            guard: Guard::new(root.clone()),
        };
        (TempRoot(root), paths)
    }

    fn var(k: &str, v: &str) -> crate::model::EnvVar {
        crate::model::EnvVar {
            key: k.into(),
            value: v.into(),
            enabled: true,
        }
    }

    #[test]
    fn switching_profile_changes_export() {
        let (root, paths) = setup("switch");
        let mut store = Store::default();
        store.ensure_profile("dev");
        store.set_profile_vars("dev", vec![var("API_URL", "http://localhost:3000")]);
        store.ensure_profile("prod");
        store.set_profile_vars("prod", vec![var("API_URL", "https://api.example.com")]);

        store.set_active_profile("dev");
        store
            .export_env_sh(&paths, &root.join("scripts"), &[])
            .unwrap();
        let dev = std::fs::read_to_string(&paths.env_sh).unwrap();
        assert!(dev.contains("API_URL=http://localhost:3000"), "{dev}");

        store.set_active_profile("prod");
        store
            .export_env_sh(&paths, &root.join("scripts"), &[])
            .unwrap();
        let prod = std::fs::read_to_string(&paths.env_sh).unwrap();
        assert!(prod.contains("API_URL=https://api.example.com"), "{prod}");
        assert!(
            !prod.contains("localhost:3000"),
            "no dev vars leak:\n{prod}"
        );
    }

    #[test]
    fn disabled_profile_var_is_not_exported() {
        let (root, paths) = setup("disabled");
        let mut store = Store::default();
        store.ensure_profile("dev");
        let mut v = var("SECRET", "x");
        v.enabled = false;
        store.set_profile_vars("dev", vec![v]);
        store.set_active_profile("dev");
        store
            .export_env_sh(&paths, &root.join("scripts"), &[])
            .unwrap();
        let text = std::fs::read_to_string(&paths.env_sh).unwrap();
        assert!(!text.contains("SECRET"), "{text}");
    }

    #[test]
    fn profile_override_does_not_mutate_state() {
        let (root, paths) = setup("override");
        let mut store = Store::default();
        store.ensure_profile("dev");
        store.set_profile_vars("dev", vec![var("A", "1")]);
        store.ensure_profile("prod");
        store.set_profile_vars("prod", vec![var("A", "2")]);
        store.set_active_profile("dev");

        store
            .export_env_sh_with_profile(&paths, &root.join("scripts"), &[], Some("prod"))
            .unwrap();
        let text = std::fs::read_to_string(&paths.env_sh).unwrap();
        assert!(text.contains("A=2"), "{text}");
        // The saved active profile is untouched.
        assert_eq!(store.active_profile.as_deref(), Some("dev"));
    }

    #[test]
    fn removing_active_profile_clears_activation() {
        let mut store = Store::default();
        store.ensure_profile("dev");
        store.set_active_profile("dev");
        assert!(store.remove_profile("dev"));
        assert_eq!(store.active_profile, None);
    }

    #[test]
    fn trash_and_restore_roundtrip() {
        let (root, paths) = setup("roundtrip");
        let file = root.join("scripts/dev/gone.sh");
        std::fs::write(&file, "#!/bin/sh\necho hi\n").unwrap();

        let mut store = Store::default();
        let item = store.trash_file(&paths, &file).unwrap();
        assert!(!file.exists(), "original moved away");
        assert_eq!(store.trash.len(), 1);
        assert!(paths.trash_dir.join(&item.id).exists());

        store.restore_trashed(&paths, &item.id).unwrap();
        assert!(file.exists(), "file restored");
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "#!/bin/sh\necho hi\n"
        );
        assert!(store.trash.is_empty());
    }

    #[test]
    fn trash_refuses_outside_project() {
        let (_root, paths) = setup("outside");
        let mut store = Store::default();
        let outside =
            std::env::temp_dir().join(format!("shshelf-outside-{}.txt", std::process::id()));
        std::fs::write(&outside, "keep").unwrap();
        let err = store.trash_file(&paths, &outside);
        assert!(err.is_err());
        assert!(outside.exists(), "项目外文件未被动");
        let _ = std::fs::remove_file(&outside);
        assert!(store.trash.is_empty());
    }

    #[test]
    fn purge_removes_from_disk() {
        let (root, paths) = setup("purge");
        let file = root.join("scripts/dev/x.sh");
        std::fs::write(&file, "x").unwrap();
        let mut store = Store::default();
        let item = store.trash_file(&paths, &file).unwrap();
        assert!(paths.trash_dir.join(&item.id).exists());
        store.purge_trashed(&paths, &item.id).unwrap();
        assert!(!paths.trash_dir.join(&item.id).exists());
        assert!(store.trash.is_empty());
    }

    #[test]
    fn purge_older_than_respects_age() {
        let (root, paths) = setup("age");
        let old = root.join("scripts/dev/old.sh");
        let fresh = root.join("scripts/dev/fresh.sh");
        std::fs::write(&old, "o").unwrap();
        std::fs::write(&fresh, "f").unwrap();
        let mut store = Store::default();
        let a = store.trash_file(&paths, &old).unwrap();
        let b = store.trash_file(&paths, &fresh).unwrap();
        // Pretend `a` is 40 days old.
        if let Some(t) = store.trash.iter_mut().find(|t| t.id == a.id) {
            t.at = 1_000_000;
        }
        let now = 1_000_000 + 40 * 86_400;
        let n = store.purge_older_than(&paths, 30, now);
        assert_eq!(n, 1, "only the old item is purged");
        assert!(store.trash.iter().any(|t| t.id == b.id), "fresh kept");
    }

    #[test]
    fn restore_fails_when_target_exists() {
        let (root, paths) = setup("conflict");
        let file = root.join("scripts/dev/y.sh");
        std::fs::write(&file, "original").unwrap();
        let mut store = Store::default();
        let item = store.trash_file(&paths, &file).unwrap();
        // Something else appears at the old path.
        std::fs::write(&file, "newcomer").unwrap();
        let err = store.restore_trashed(&paths, &item.id);
        assert!(err.is_err());
        // The newcomer is untouched; the trashed copy still exists.
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "newcomer");
        assert!(paths.trash_dir.join(&item.id).exists());
    }

    #[test]
    fn export_env_sh_skips_invalid_env_keys() {
        let (root, paths) = setup("invalid-key");
        let mut store = Store::default();
        store.ensure_profile("dev");
        store.set_profile_vars(
            "dev",
            vec![
                crate::model::EnvVar {
                    key: "VALID_VAR".into(),
                    value: "1".into(),
                    enabled: true,
                },
                crate::model::EnvVar {
                    key: "BAD; rm -rf /".into(),
                    value: "2".into(),
                    enabled: true,
                },
            ],
        );
        store.set_active_profile("dev");

        let out = store
            .export_env_sh(&paths, &root.join("scripts"), &[])
            .unwrap();
        let text = std::fs::read_to_string(out).unwrap();
        assert!(text.contains("export VALID_VAR=1"));
        assert!(!text.contains("rm -rf"));
    }
}
