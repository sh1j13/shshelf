//! Application state: filtering, navigation, and the action dispatcher.

use std::path::PathBuf;

use crate::model::{self, Entry, Kind, Meta, Source};
use crate::ops;
use crate::rcfile;
use crate::storage::Workspace;
use crate::storage::repository::{AssetRepository, JsonRepository, WorkspaceData};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    All,
    Favorites,
    Scripts,
    Paths,
    Env,
}

impl Tab {
    pub const ALL: [Tab; 5] = [Tab::All, Tab::Favorites, Tab::Scripts, Tab::Paths, Tab::Env];

    pub fn title(self) -> &'static str {
        match self {
            Tab::All => "全部",
            Tab::Favorites => "收藏",
            Tab::Scripts => "脚本",
            Tab::Paths => "PATH",
            Tab::Env => "环境变量",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Tab::All => Tab::Favorites,
            Tab::Favorites => Tab::Scripts,
            Tab::Scripts => Tab::Paths,
            Tab::Paths => Tab::Env,
            Tab::Env => Tab::All,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Tab::All => Tab::Env,
            Tab::Favorites => Tab::All,
            Tab::Scripts => Tab::Favorites,
            Tab::Paths => Tab::Scripts,
            Tab::Env => Tab::Paths,
        }
    }
}

/// Does an entry satisfy every `@flag` filter? Unknown flags match nothing, so
/// a typo is visible rather than silently ignored.
fn flags_match(flags: &[String], e: &Entry, m: &Meta) -> bool {
    flags.iter().all(|f| match f.as_str() {
        "no-path" | "nopath" => !e.in_path,
        "path" => e.in_path,
        "warn" | "warning" | "bad" => !e.health.is_ok(),
        "ok" | "healthy" => e.health.is_ok(),
        "fav" | "favorite" => m.favorite,
        "script" => matches!(e.kind, Kind::Script),
        "link" | "symlink" => matches!(e.kind, Kind::Symlink),
        "dir" => matches!(e.kind, Kind::Directory),
        "env" | "var" => matches!(e.kind, Kind::Variable | Kind::Alias),
        "run" | "ran" => m.last_run.is_some(),
        "fail" | "failed" => m.last_run.as_ref().map(|r| !r.ok()).unwrap_or(false),
        _ => false,
    })
}

/// Tags are AND-ed: `#backup #db` needs both.
fn tags_match(tags: &[String], m: &Meta) -> bool {
    tags.iter().all(|wanted| {
        m.tags
            .iter()
            .any(|t| t.to_lowercase().contains(wanted.as_str()))
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    List,
    Preview,
    Detail,
}

impl Focus {
    pub fn next(self) -> Self {
        match self {
            Focus::List => Focus::Preview,
            Focus::Preview => Focus::Detail,
            Focus::Detail => Focus::Detail,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Focus::List => Focus::List,
            Focus::Preview => Focus::List,
            Focus::Detail => Focus::Preview,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputKind {
    Search,
    Note,
    Tags,
    Command,
    EnvKey,
    EnvValue,
    NewScript,
    /// Arguments for a one-off run.
    RunArgs,
    /// Name for a new environment profile.
    NewProfile,
    /// Variable key being added to a profile.
    ProfileVarKey,
    /// Value for the profile variable named in `pending_env_key`.
    ProfileVarValue,
}

#[derive(Debug, Clone)]
pub struct Input {
    pub kind: InputKind,
    /// When `Some(idx)`, editing an existing `meta.env[idx]` value instead of appending.
    pub env_index: Option<usize>,
    pub text: String,
    pub cursor: usize,
    /// For `RunArgs`: which history entry is currently shown.
    pub history_index: Option<usize>,
}

#[derive(Debug, Clone)]
pub enum Mode {
    Normal,
    Input(Input),
    Confirm {
        message: String,
        action: ConfirmAction,
    },
    Help,
    /// Overlay listing switchable environment profiles.
    Profiles {
        selected: usize,
    },
    /// Overlay listing files in `.shshelf/trash/`.
    Trash {
        selected: usize,
    },
}

#[derive(Debug, Clone)]
pub enum ConfirmAction {
    DeleteEnv {
        index: usize,
    },
    OpenExternal(PathBuf),
    /// Move the current entry's file into the trash.
    TrashFile {
        path: PathBuf,
    },
    /// Permanently delete a trashed item.
    PurgeTrash {
        id: String,
    },
    /// Remove a profile definition.
    DeleteProfile {
        name: String,
    },
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub text: String,
    pub is_error: bool,
    pub born: std::time::Instant,
}

/// Cached head lines of the currently selected file so rendering does not
/// re-open and read the script on every terminal redraw.
#[derive(Debug, Clone)]
pub struct PreviewCache {
    pub entry_id: String,
    /// `None` when the file is binary or unreadable as UTF-8 text.
    pub lines: Option<Vec<String>>,
}

pub struct App {
    pub entries: Vec<Entry>,
    pub filtered: Vec<usize>,
    pub selected: usize,
    pub tab: Tab,
    pub focus: Focus,
    pub mode: Mode,
    pub search: String,
    pub workspace: Workspace,
    pub data: WorkspaceData,
    pub rc_files: Vec<rcfile::RcFile>,
    pub script_dir: PathBuf,
    pub preview_scroll: u16,
    pub preview_cache: Option<PreviewCache>,
    pub detail_scroll: u16,
    pub env_selected: usize,
    pub toast: Option<Toast>,
    pub should_quit: bool,
    /// Directory to run entries from.
    pub cwd: Option<PathBuf>,
    /// Set between the env-name and env-value prompts when adding a new env var.
    pub pending_env_key: Option<String>,
    /// Profile name being typed while creating one.
    pub pending_profile_name: Option<String>,
    /// Profile being edited when adding a variable from the panel.
    pub pending_profile: Option<String>,
    /// Whether scanning includes system directories like /usr/bin.
    pub include_system: bool,
}

impl App {
    pub fn new(script_dir: PathBuf, cwd: Option<PathBuf>) -> anyhow::Result<Self> {
        let workspace = crate::storage::Workspace::resolve();
        Self::with_workspace(workspace, script_dir, cwd)
    }

    /// Build the app against a specific workspace. Tests use this so they never
    /// touch the real one.
    pub fn with_workspace(
        workspace: crate::storage::Workspace,
        script_dir: PathBuf,
        cwd: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        workspace.init()?;
        let data = JsonRepository::new().load(&workspace)?;
        let include_system = std::env::var_os("SHSHELF_SYSTEM").is_some();
        let mut app = App {
            entries: Vec::new(),
            filtered: Vec::new(),
            selected: 0,
            tab: Tab::All,
            focus: Focus::List,
            mode: Mode::Normal,
            search: String::new(),
            workspace,
            data,
            rc_files: Vec::new(),
            script_dir,
            preview_scroll: 0,
            preview_cache: None,
            detail_scroll: 0,
            env_selected: 0,
            toast: None,
            should_quit: false,
            cwd,
            pending_env_key: None,
            pending_profile_name: None,
            pending_profile: None,
            include_system,
        };
        app.reload()?;
        Ok(app)
    }

    pub fn reload(&mut self) -> anyhow::Result<()> {
        let dirs = model::path_dirs(self.include_system);
        let mut entries = model::scan_path(&dirs);

        self.rc_files = rcfile::default_rc_files()
            .iter()
            .filter_map(|p| rcfile::parse(p).ok())
            .collect();
        entries.extend(rcfile::entries_from_rc(&self.rc_files));

        let mut scripts = model::scan_script_dir(&self.script_dir);
        entries.append(&mut scripts);

        // Deduplicate file-backed entries (e.g. a script in scripts/ that is also
        // linked onto PATH) without dropping distinct RC variables/aliases.
        let mut seen_real = std::collections::HashSet::new();
        entries.retain(|e| {
            if matches!(e.kind, Kind::Variable | Kind::Alias) {
                return true;
            }
            let real = std::fs::canonicalize(&e.path).unwrap_or_else(|_| e.path.clone());
            seen_real.insert(real)
        });

        // Stable ordering: favorites first, then name.
        entries.sort_by(|a, b| {
            let fa = self.data.meta_for(a).favorite;
            let fb = self.data.meta_for(b).favorite;
            fb.cmp(&fa)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        // Rebuild the persisted asset list from the fresh scan, carrying notes,
        // tags and run history forward; assets without a matching entry are kept.
        self.data.sync_assets(&entries);
        self.entries = entries;
        self.preview_cache = None;
        self.refilter();
        self.save();
        Ok(())
    }

    pub fn refilter(&mut self) {
        let anchor = self.current().map(|e| e.id.clone());
        let query = model::Query::parse(&self.search);
        let tab = self.tab;
        let data = &self.data;
        let entries = &self.entries;

        let mut scored: Vec<(usize, i32)> = Vec::new();
        for (i, e) in entries.iter().enumerate() {
            let m = data.meta_for(e);
            let tab_ok = match tab {
                Tab::All => true,
                Tab::Favorites => m.favorite,
                Tab::Scripts => matches!(e.source, Source::ScriptDir(_)) || e.kind == Kind::Script,
                Tab::Paths => matches!(e.source, Source::Path),
                Tab::Env => matches!(e.kind, Kind::Variable | Kind::Alias),
            };
            if !tab_ok || !flags_match(&query.flags, e, &m) || !tags_match(&query.tags, &m) {
                continue;
            }

            if query.text.is_empty() {
                scored.push((i, 0));
                continue;
            }

            // Fuzzy-match the name. Descriptions match by substring only:
            // fuzzy subsequence over free text matches far too loosely (e.g.
            // "dbd" hitting an unrelated alias body).
            let q = &query.text;
            let ql = q.to_lowercase();
            let mut best = model::fuzzy_score(q, &e.name);
            for hay in [
                Some(m.note.as_str()),
                e.auto_note.as_deref(),
                e.raw_def.as_deref(),
            ]
            .into_iter()
            .flatten()
            {
                if hay.to_lowercase().contains(&ql) {
                    best = Some(best.map_or(20, |b| b.max(20)));
                }
            }
            for tag in &m.tags {
                if tag.to_lowercase().contains(&ql) {
                    best = Some(best.map_or(25, |b| b.max(25)));
                }
            }
            if let Some(score) = best {
                scored.push((i, score));
            }
        }

        // Favourites first, then match quality, then name.
        scored.sort_by(|(ia, sa), (ib, sb)| {
            let ea = &entries[*ia];
            let eb = &entries[*ib];
            let fa = data.meta_for(ea).favorite;
            let fb = data.meta_for(eb).favorite;
            fb.cmp(&fa)
                .then_with(|| sb.cmp(sa))
                .then_with(|| ea.name.to_lowercase().cmp(&eb.name.to_lowercase()))
        });
        self.filtered = scored.into_iter().map(|(i, _)| i).collect();

        if let Some(id) = anchor {
            if let Some(pos) = self.filtered.iter().position(|i| self.entries[*i].id == id) {
                self.selected = pos;
                self.clamp_env_selected();
                return;
            }
        }
        if self.selected >= self.filtered.len() {
            self.selected = self.filtered.len().saturating_sub(1);
        }
        self.clamp_env_selected();
    }

    pub fn select_by_id(&mut self, id: &str) {
        if let Some(pos) = self.filtered.iter().position(|i| self.entries[*i].id == id) {
            self.selected = pos;
            self.reset_pane_state();
        }
    }

    pub fn current(&self) -> Option<&Entry> {
        self.filtered
            .get(self.selected)
            .and_then(|i| self.entries.get(*i))
    }

    pub fn current_id(&self) -> Option<String> {
        self.current().map(|e| e.id.clone())
    }

    pub fn current_meta(&self) -> Meta {
        self.current()
            .map(|e| self.data.meta_for(e))
            .unwrap_or_default()
    }

    /// Populate `preview_cache` for the currently selected file entry if stale.
    pub fn ensure_preview_loaded(&mut self) {
        let Some(entry) = self.current() else {
            self.preview_cache = None;
            return;
        };
        if !matches!(entry.kind, Kind::Script | Kind::Symlink | Kind::Binary)
            || !entry.path.is_file()
        {
            self.preview_cache = None;
            return;
        }
        if self
            .preview_cache
            .as_ref()
            .is_some_and(|c| c.entry_id == entry.id)
        {
            return;
        }
        let entry_id = entry.id.clone();
        let lines = read_preview_head(&entry.path, 120).ok();
        self.preview_cache = Some(PreviewCache { entry_id, lines });
    }

    fn reset_pane_state(&mut self) {
        self.preview_scroll = 0;
        self.detail_scroll = 0;
        self.env_selected = 0;
    }

    pub fn clamp_env_selected(&mut self) {
        let len = self.current_meta().env.len();
        if len == 0 {
            self.env_selected = 0;
        } else if self.env_selected >= len {
            self.env_selected = len - 1;
        }
    }

    pub fn move_up(&mut self) {
        if self.selected > 0 {
            self.selected -= 1;
            self.reset_pane_state();
        }
    }

    pub fn move_down(&mut self) {
        if self.selected + 1 < self.filtered.len() {
            self.selected += 1;
            self.reset_pane_state();
        }
    }

    pub fn move_top(&mut self) {
        self.selected = 0;
        self.reset_pane_state();
    }

    pub fn move_bottom(&mut self) {
        self.selected = self.filtered.len().saturating_sub(1);
        self.reset_pane_state();
    }

    pub fn focus_left(&mut self) {
        self.focus = self.focus.prev();
    }

    pub fn focus_right(&mut self) {
        self.focus = self.focus.next();
    }

    pub fn preview_up(&mut self) {
        self.preview_scroll = self.preview_scroll.saturating_sub(1);
    }

    pub fn preview_down(&mut self) {
        self.preview_scroll = self.preview_scroll.saturating_add(1);
    }

    pub fn detail_up(&mut self) {
        let env_len = self.current_meta().env.len();
        if env_len > 0 && self.env_selected > 0 {
            self.env_selected -= 1;
        } else {
            self.detail_scroll = self.detail_scroll.saturating_sub(1);
        }
    }

    pub fn detail_down(&mut self) {
        let env_len = self.current_meta().env.len();
        if env_len > 0 && self.env_selected + 1 < env_len {
            self.env_selected += 1;
        } else {
            self.detail_scroll = self.detail_scroll.saturating_add(1);
        }
    }

    pub fn toggle_selected_env(&mut self) {
        let Some(entry) = self.current().cloned() else {
            return;
        };
        let mut meta = self.data.meta_for(&entry);
        if let Some(var) = meta.env.get_mut(self.env_selected) {
            var.enabled = !var.enabled;
            let state = if var.enabled {
                "已启用"
            } else {
                "已禁用"
            };
            let key = var.key.clone();
            self.data.set_env(&entry, meta.env);
            self.save();
            self.notify(format!("{key} {state}"), false);
        }
    }

    pub fn next_tab(&mut self) {
        self.tab = self.tab.next();
        self.selected = 0;
        self.reset_pane_state();
        self.refilter();
    }

    pub fn prev_tab(&mut self) {
        self.tab = self.tab.prev();
        self.selected = 0;
        self.reset_pane_state();
        self.refilter();
    }

    pub fn notify(&mut self, text: impl Into<String>, is_error: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            is_error,
            born: std::time::Instant::now(),
        });
    }

    pub fn save(&mut self) {
        if let Err(e) = JsonRepository::new().save(&self.workspace, &self.data) {
            self.notify(format!("保存失败: {e}"), true);
        }
    }

    pub fn toggle_favorite(&mut self) {
        if let Some(entry) = self.current().cloned() {
            let on = self.data.toggle_favorite(&entry);
            self.save();
            self.refilter();
            self.notify(if on { "已收藏" } else { "已取消收藏" }, false);
        }
    }

    pub fn start_input(&mut self, kind: InputKind) {
        let text = match &kind {
            // A fresh search starts empty; the active filter is still visible in
            // the header, and Esc clears it. Reopening with the old text makes
            // it hard to type a new query.
            InputKind::Search => String::new(),
            InputKind::Note => self.current_meta().note,
            InputKind::Tags => self.current_meta().tags.join(", "),
            InputKind::Command => self.current_meta().command,
            InputKind::EnvKey
            | InputKind::EnvValue
            | InputKind::NewScript
            | InputKind::RunArgs
            | InputKind::NewProfile
            | InputKind::ProfileVarKey
            | InputKind::ProfileVarValue => String::new(),
        };
        let cursor = text.chars().count();
        self.mode = Mode::Input(Input {
            kind,
            env_index: None,
            text,
            cursor,
            history_index: None,
        });
    }

    pub fn commit_input(&mut self) {
        let Mode::Input(input) = self.mode.clone() else {
            return;
        };
        match input.kind {
            InputKind::Search => {
                self.search = input.text;
                self.refilter();
            }
            InputKind::Note => {
                if let Some(entry) = self.current().cloned() {
                    self.data.set_note(&entry, input.text.trim_end());
                    self.save();
                    self.notify("备注已保存", false);
                }
            }
            InputKind::Tags => {
                if let Some(entry) = self.current().cloned() {
                    let tags: Vec<String> = input
                        .text
                        .split([',', '，'])
                        .map(|t| t.trim().trim_start_matches('#').to_string())
                        .filter(|t| !t.is_empty())
                        .collect();
                    self.data.set_tags(&entry, tags);
                    self.save();
                    self.notify("标签已更新", false);
                }
            }
            InputKind::Command => {
                if let Some(entry) = self.current().cloned() {
                    self.data.set_command(&entry, input.text.trim());
                    self.save();
                    self.notify("启动命令已更新", false);
                }
            }
            InputKind::NewScript => {
                let guard = self.workspace.guard();
                match model::create_script(&guard, &self.script_dir, &input.text) {
                    Ok(created) => {
                        let new_id = format!("script:{}", created.display());
                        if let Err(e) = self.reload() {
                            self.notify(format!("已创建，但刷新失败: {e}"), true);
                        } else {
                            self.select_by_id(&new_id);
                            self.notify(format!("已创建脚本: {}", created.display()), false);
                        }
                    }
                    Err(e) => self.notify(format!("创建失败: {e}"), true),
                }
            }
            InputKind::NewProfile => {
                // Handled by the caller so it can reopen the profiles panel.
            }
            InputKind::ProfileVarKey => {
                let key = input.text.trim().to_string();
                if key.is_empty() {
                    self.notify("变量名不能为空", true);
                } else if !model::is_valid_env_key(&key) {
                    self.notify(
                        "变量名不合法（仅允许字母、数字和下划线，且不能以数字开头）",
                        true,
                    );
                } else {
                    self.pending_env_key = Some(key);
                    self.mode = Mode::Input(Input {
                        kind: InputKind::ProfileVarValue,
                        env_index: None,
                        text: String::new(),
                        cursor: 0,
                        history_index: None,
                    });
                    return;
                }
            }
            InputKind::ProfileVarValue => {
                if let (Some(profile), Some(key)) =
                    (self.pending_profile.clone(), self.pending_env_key.take())
                {
                    self.set_profile_var(&profile, &key, input.text.trim());
                }
            }
            InputKind::EnvKey | InputKind::EnvValue | InputKind::RunArgs => {}
        }
        self.mode = Mode::Normal;
    }

    /// `chmod +x` on the selected script, then rescan so the warning clears.
    pub fn fix_permissions(&mut self) {
        let Some(entry) = self.current().cloned() else {
            return;
        };
        if !matches!(entry.kind, Kind::Script) {
            self.notify("只有脚本需要执行权限", true);
            return;
        }
        let target = entry.origin.clone().unwrap_or_else(|| entry.path.clone());
        // Respect the same boundary as every other write.
        let result = self
            .workspace
            .guard()
            .set_executable(&target)
            .map_err(|d| anyhow::anyhow!(d));
        match result {
            Ok(()) => {
                self.reload().ok();
                self.select_by_id(&entry.id);
                self.notify(format!("已添加执行权限: {}", entry.name), false);
            }
            Err(e) => self.notify(format!("修复失败: {e}"), true),
        }
    }

    /// Payload for the run-arguments prompt, prefilled with the last args used.
    pub fn last_run_args(&self) -> String {
        self.current_meta()
            .last_run
            .map(|r| r.args)
            .unwrap_or_default()
    }

    // ---- Profiles -------------------------------------------------------

    /// Cycle to the next profile, wrapping; records the switch.
    pub fn next_profile(&mut self) {
        if self.data.profiles.is_empty() {
            self.notify("还没有 profile，按 P 打开面板后按 a 新建", true);
            return;
        }
        let current = self.data.active_profile.clone();
        let idx = current
            .as_ref()
            .and_then(|n| self.data.profiles.iter().position(|p| &p.name == n))
            .map(|i| (i + 1) % self.data.profiles.len())
            .unwrap_or(0);
        let name = self.data.profiles[idx].name.clone();
        self.data.set_active_profile(&name);
        self.save();
        self.after_profile_switch(&name);
    }

    pub fn switch_profile(&mut self, name: &str) {
        if self.data.set_active_profile(name) {
            self.save();
            self.after_profile_switch(name);
        }
    }

    /// Regenerate env.sh so the export reflects the new active profile.
    fn after_profile_switch(&mut self, name: &str) {
        let n = self.data.active_profile_vars().len();
        match ops::export_env_sh(&self.data, &self.workspace, &self.script_dir, &self.entries) {
            Ok(_) => self.notify(format!("已切换到 profile '{name}'（{n} 个变量）"), false),
            Err(e) => self.notify(format!("已切换，但导出 env.sh 失败: {e}"), true),
        }
    }

    pub fn clear_profile(&mut self) {
        self.data.clear_active_profile();
        self.save();
        match ops::export_env_sh(&self.data, &self.workspace, &self.script_dir, &self.entries) {
            Ok(_) => self.notify("已停用 profile 并更新 env.sh", false),
            Err(e) => self.notify(format!("已停用 profile，但更新 env.sh 失败: {e}"), true),
        }
    }

    /// Create a profile from the pending name typed in the prompt.
    /// Returns the new profile's index, for re-opening the panel on it.
    pub fn commit_new_profile(&mut self, name: &str) -> Option<usize> {
        let name = name.trim();
        if name.is_empty() {
            self.notify("profile 名不能为空", true);
            return None;
        }
        if !self.data.ensure_profile(name) {
            self.notify(format!("profile '{name}' 已存在"), true);
            return None;
        }
        self.data.set_active_profile(name);
        self.save();
        self.after_profile_switch(name);
        self.data.profiles.iter().position(|p| p.name == name)
    }

    pub fn delete_profile(&mut self, name: &str) {
        let was_active = self.data.active_profile.as_deref() == Some(name);
        if self.data.remove_profile(name) {
            self.save();
            if was_active {
                match ops::export_env_sh(
                    &self.data,
                    &self.workspace,
                    &self.script_dir,
                    &self.entries,
                ) {
                    Ok(_) => self.notify(format!("已删除 profile '{name}' 并更新 env.sh"), false),
                    Err(e) => self.notify(
                        format!("已删除 profile '{name}'，但更新 env.sh 失败: {e}"),
                        true,
                    ),
                }
            } else {
                self.notify(format!("已删除 profile '{name}'"), false);
            }
        }
    }

    /// Add or replace a variable in a specific profile.
    pub fn set_profile_var(&mut self, profile: &str, key: &str, value: &str) {
        let Some(p) = self.data.profile(profile) else {
            self.notify(format!("profile '{profile}' 不存在"), true);
            return;
        };
        let mut vars = p.vars.clone();
        let is_secret = match vars.iter_mut().find(|v| v.key == key) {
            Some(v) => {
                v.value = value.to_string();
                v.secret
            }
            None => {
                let s = crate::core::secret::is_likely_secret_key(key);
                vars.push(crate::core::asset::ProfileVar {
                    key: key.to_string(),
                    value: value.to_string(),
                    enabled: true,
                    secret: s,
                    ..Default::default()
                });
                s
            }
        };
        self.data.set_profile_vars(profile, vars);
        self.save();
        // Keep env.sh in sync with the active profile.
        if self.data.active_profile.as_deref() == Some(profile) {
            let _ =
                ops::export_env_sh(&self.data, &self.workspace, &self.script_dir, &self.entries);
        }
        let shown = crate::core::secret::mask_if_secret(value, is_secret, false);
        self.notify(format!("{profile}: {key}={shown}"), false);
    }

    // ---- Trash ----------------------------------------------------------

    /// Trash a specific file already confirmed by the user.
    pub fn trash_current_file(&mut self, file: &std::path::Path) -> anyhow::Result<String> {
        let item = ops::trash_file(&mut self.data, &self.workspace, file)?;
        self.save();
        self.reload()?;
        Ok(format!(
            "已移入回收站: {}（按 T 可恢复）",
            item.display_name()
        ))
    }

    pub fn purge_trash(&mut self, id: &str) {
        match ops::purge_trashed(&mut self.data, &self.workspace, id) {
            Ok(()) => {
                self.save();
                self.notify("已永久删除", false);
            }
            Err(e) => self.notify(format!("永久删除失败: {e}"), true),
        }
    }

    /// Clear out trash older than the retention window; called at startup.
    pub fn sweep_old_trash(&mut self, days: i64) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let n = ops::purge_older_than(&mut self.data, &self.workspace, days, now);
        if n > 0 {
            self.save();
            self.notify(
                format!("已自动清理 {n} 个超过 {days} 天的回收站条目"),
                false,
            );
        }
    }
}

fn read_preview_head(path: &std::path::Path, max_lines: usize) -> std::io::Result<Vec<String>> {
    use std::io::{BufRead, BufReader};
    let f = std::fs::File::open(path)?;
    let reader = BufReader::new(f);
    let mut out = Vec::new();
    for line in reader.lines().take(max_lines) {
        let line = line?;
        if line.contains('\0') {
            return Err(std::io::Error::other("binary"));
        }
        out.push(line);
    }
    Ok(out)
}
