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

    pub fn title_in(self, lang: crate::i18n::Lang) -> &'static str {
        match self {
            Tab::All => lang.t("全部", "All"),
            Tab::Favorites => lang.t("收藏", "Favorites"),
            Tab::Scripts => lang.t("脚本", "Scripts"),
            Tab::Paths => "PATH",
            Tab::Env => lang.t("环境变量", "Env"),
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
    /// True when the file had more lines than the preview limit.
    pub truncated: bool,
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
        let first_run = !workspace.assets_file().exists();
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
            pending_profile: None,
            include_system,
        };
        app.reload()?;
        if first_run {
            let lang = app.lang();
            app.notify(
                lang.t(
                    "欢迎使用 shshelf！按 / 搜索 · a 新建脚本 · M 换主题 · L 切语言 · ? 帮助",
                    "Welcome to shshelf! / search · a new script · M theme · L language · ? help",
                ),
                false,
            );
        }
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

        // Also scan managed scripts stored inside `<workspace>/assets/scripts/`.
        let managed_scripts_dir = self.workspace.scripts_dir();
        if managed_scripts_dir.is_dir() && managed_scripts_dir != self.script_dir {
            let mut managed = model::scan_script_dir(&managed_scripts_dir);
            entries.append(&mut managed);
        }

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

        // Rebuild the persisted asset list from the fresh scan before projecting
        // managed non-file assets (Environment / Alias / Compose) so their rich
        // AssetData payloads are never overwritten by the Entry adapter.
        self.data.sync_assets(&entries);

        // Project managed Environment, Alias, and Compose assets into the TUI
        // list so all five asset types can be browsed and searched uniformly.
        for asset in self.data.assets.values() {
            if !asset.managed {
                continue;
            }
            match &asset.data {
                crate::core::asset::AssetData::Environment(e) => {
                    let masked = crate::core::secret::mask_if_secret(&e.value, e.secret, false);
                    entries.push(Entry {
                        id: asset.id.to_string(),
                        name: e.key.clone(),
                        kind: Kind::Variable,
                        source: Source::Rc(PathBuf::from(format!("profile:{}", e.profile_id))),
                        path: PathBuf::from(masked),
                        origin: Some(PathBuf::from(format!("profile:{}", e.profile_id))),
                        path_dir: None,
                        in_path: true,
                        executable: false,
                        size: 0,
                        modified: None,
                        auto_note: if asset.description.is_empty() {
                            None
                        } else {
                            Some(asset.description.clone())
                        },
                        line_no: None,
                        raw_def: Some(format!("export {}={}", e.key, masked)),
                        health: model::Health::default(),
                    });
                }
                crate::core::asset::AssetData::Alias(al) => {
                    let sh = if al.shell.is_empty() { "sh" } else { &al.shell };
                    entries.push(Entry {
                        id: asset.id.to_string(),
                        name: al.alias_name.clone(),
                        kind: Kind::Alias,
                        source: Source::Rc(PathBuf::from(format!("managed:{sh}"))),
                        path: PathBuf::from(&al.command),
                        origin: Some(PathBuf::from(format!("managed:{sh}"))),
                        path_dir: None,
                        in_path: true,
                        executable: false,
                        size: 0,
                        modified: None,
                        auto_note: if asset.description.is_empty() {
                            None
                        } else {
                            Some(asset.description.clone())
                        },
                        line_no: None,
                        raw_def: Some(format!("alias {}='{}'", al.alias_name, al.command)),
                        health: model::Health::default(),
                    });
                }
                crate::core::asset::AssetData::Compose(c) => {
                    let real = std::fs::canonicalize(&c.project_path)
                        .unwrap_or_else(|_| c.project_path.clone());
                    if seen_real.insert(real) {
                        let svc_summary = if c.services.is_empty() {
                            "Compose 项目".to_string()
                        } else {
                            format!("Compose 服务: {}", c.services.join(", "))
                        };
                        entries.push(Entry {
                            id: asset.id.to_string(),
                            name: c.project_name.clone(),
                            kind: Kind::Directory,
                            source: Source::ScriptDir(self.workspace.compose_dir()),
                            path: c.project_path.clone(),
                            origin: None,
                            path_dir: None,
                            in_path: false,
                            executable: false,
                            size: 0,
                            modified: None,
                            auto_note: Some(svc_summary),
                            line_no: None,
                            raw_def: None,
                            health: model::Health::default(),
                        });
                    }
                }
                _ => {}
            }
        }

        // Stable ordering: favorites first, then name.
        entries.sort_by(|a, b| {
            let fa = self.data.meta_for(a).favorite;
            let fb = self.data.meta_for(b).favorite;
            fb.cmp(&fa)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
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
        let (lines, truncated) = match read_preview_head(&entry.path, 120) {
            Ok((l, trunc)) => (Some(l), trunc),
            Err(_) => (None, false),
        };
        self.preview_cache = Some(PreviewCache {
            entry_id,
            lines,
            truncated,
        });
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

    /// Resolve the active TUI color theme (`$SHSHELF_THEME` → workspace → default).
    pub fn theme(&self) -> crate::theme::Theme {
        crate::theme::Theme::resolve(&self.data.theme)
    }

    /// Resolve the active UI language (`$SHSHELF_LANG` → workspace → default `zh`).
    pub fn lang(&self) -> crate::i18n::Lang {
        crate::i18n::Lang::resolve(&self.data.lang)
    }

    /// Toggle between built-in languages (`zh` / `en`) and persist it.
    pub fn next_lang(&mut self) {
        let current = crate::i18n::Lang::by_name(&self.data.lang).unwrap_or(crate::i18n::Lang::Zh);
        let next = current.next();
        self.data.lang = next.id().to_string();
        self.save();
        self.notify(
            match next {
                crate::i18n::Lang::Zh => "已切换语言: 简体中文 (zh)",
                crate::i18n::Lang::En => "Language switched to: English (en)",
            },
            false,
        );
    }

    /// Cycle to the next built-in theme and persist it to the workspace.
    pub fn next_theme(&mut self) {
        let current =
            crate::theme::Theme::by_name(&self.data.theme).unwrap_or(crate::theme::TOKYO_NIGHT);
        let next = crate::theme::Theme::next(current.id);
        self.data.theme = next.id.to_string();
        self.save();
        let msg = match self.lang() {
            crate::i18n::Lang::Zh => format!("已切换主题: {} ({})", next.label, next.id),
            crate::i18n::Lang::En => format!("Theme switched to: {} ({})", next.label, next.id),
        };
        self.notify(msg, false);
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

fn read_preview_head(
    path: &std::path::Path,
    max_lines: usize,
) -> std::io::Result<(Vec<String>, bool)> {
    use std::io::{BufRead, BufReader};
    let f = std::fs::File::open(path)?;
    let reader = BufReader::new(f);
    let mut out = Vec::new();
    let mut truncated = false;
    for (idx, line) in reader.lines().enumerate() {
        let line = line?;
        if line.contains('\0') {
            return Err(std::io::Error::other("binary"));
        }
        if idx >= max_lines {
            truncated = true;
            break;
        }
        out.push(line);
    }
    Ok((out, truncated))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    struct TempAppEnv {
        ws: Workspace,
        scripts: PathBuf,
    }

    impl TempAppEnv {
        fn new(name: &str) -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let base =
                std::env::temp_dir().join(format!("shshelf-app-{name}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            let ws = Workspace::at(base.join("ws"));
            ws.init().unwrap();
            let scripts = base.join("scripts");
            std::fs::create_dir_all(&scripts).unwrap();
            Self { ws, scripts }
        }
    }

    impl Drop for TempAppEnv {
        fn drop(&mut self) {
            if let Some(parent) = self.ws.root().parent() {
                let _ = std::fs::remove_dir_all(parent);
            }
        }
    }

    fn make_entry(id: &str, name: &str, kind: Kind, in_path: bool, ok: bool) -> Entry {
        let health = model::Health {
            not_executable: !ok,
            ..Default::default()
        };
        Entry {
            id: id.into(),
            name: name.into(),
            kind,
            source: if matches!(kind, Kind::Variable | Kind::Alias) {
                Source::Rc(PathBuf::from("~/.zshrc"))
            } else if in_path {
                Source::Path
            } else {
                Source::ScriptDir(PathBuf::from("/tmp/scripts"))
            },
            path: PathBuf::from(format!("/tmp/{name}")),
            origin: None,
            path_dir: None,
            in_path,
            executable: ok,
            size: 10,
            modified: None,
            auto_note: None,
            line_no: None,
            raw_def: None,
            health,
        }
    }

    #[test]
    fn flags_and_tags_matching() {
        let e = make_entry("script:/a.sh", "a.sh", Kind::Script, false, false);
        let m = Meta {
            favorite: true,
            tags: vec!["Backup".into(), "db".into()],
            ..Default::default()
        };

        assert!(flags_match(
            &["no-path".into(), "warn".into(), "fav".into()],
            &e,
            &m
        ));
        assert!(!flags_match(&["path".into()], &e, &m));
        assert!(!flags_match(&["unknown-flag".into()], &e, &m));

        assert!(tags_match(&["backup".into(), "db".into()], &m));
        assert!(!tags_match(&["backup".into(), "net".into()], &m));
    }

    #[test]
    fn refilter_ranks_favorites_first_and_filters_by_tab_and_query() {
        let env = TempAppEnv::new("refilter");
        let mut app = App::with_workspace(env.ws.clone(), env.scripts.clone(), None).unwrap();

        let e1 = make_entry("script:/a.sh", "alpha.sh", Kind::Script, false, true);
        let e2 = make_entry("script:/b.sh", "beta.sh", Kind::Script, false, true);
        let e3 = make_entry("rc:z:var:PORT", "PORT", Kind::Variable, true, true);

        app.data.set_tags(&e2, vec!["ops".into()]);
        app.data.toggle_favorite(&e2);
        app.entries = vec![e1, e2, e3];

        app.tab = Tab::Scripts;
        app.search.clear();
        app.refilter();
        assert_eq!(app.filtered.len(), 2);
        // Favorite beta.sh comes before alpha.sh.
        assert_eq!(app.entries[app.filtered[0]].name, "beta.sh");

        app.search = "#ops".into();
        app.refilter();
        assert_eq!(app.filtered.len(), 1);
        assert_eq!(app.entries[app.filtered[0]].name, "beta.sh");

        app.tab = Tab::Env;
        app.search.clear();
        app.refilter();
        assert_eq!(app.filtered.len(), 1);
        assert_eq!(app.entries[app.filtered[0]].name, "PORT");
    }

    #[test]
    fn tab_focus_and_input_mode_transitions() {
        let env = TempAppEnv::new("modes");
        let mut app = App::with_workspace(env.ws.clone(), env.scripts.clone(), None).unwrap();

        assert_eq!(app.tab, Tab::All);
        app.next_tab();
        assert_eq!(app.tab, Tab::Favorites);
        app.prev_tab();
        assert_eq!(app.tab, Tab::All);

        assert_eq!(app.focus, Focus::List);
        app.focus_right();
        assert_eq!(app.focus, Focus::Preview);
        app.focus_right();
        assert_eq!(app.focus, Focus::Detail);
        app.focus_left();
        assert_eq!(app.focus, Focus::Preview);

        app.start_input(InputKind::Search);
        assert!(matches!(app.mode, Mode::Input(ref i) if i.kind == InputKind::Search));
        if let Mode::Input(ref mut inp) = app.mode {
            inp.text = "hello".into();
        }
        app.commit_input();
        assert!(matches!(app.mode, Mode::Normal));
        assert_eq!(app.search, "hello");
    }

    #[test]
    fn preview_head_reports_truncation_beyond_limit() {
        let env = TempAppEnv::new("trunc");
        let p = env.scripts.join("long.sh");
        let content: String = (1..=150).map(|i| format!("echo {i}\n")).collect();
        std::fs::write(&p, content).unwrap();

        let (lines, truncated) = read_preview_head(&p, 120).unwrap();
        assert_eq!(lines.len(), 120);
        assert!(truncated);

        let short = env.scripts.join("short.sh");
        std::fs::write(&short, "#!/bin/sh\necho ok\n").unwrap();
        let (lines2, truncated2) = read_preview_head(&short, 120).unwrap();
        assert_eq!(lines2.len(), 2);
        assert!(!truncated2);
    }

    #[test]
    fn reload_projects_managed_env_with_secret_masked() {
        let env = TempAppEnv::new("managed-proj");
        let mut data = WorkspaceData::new();
        crate::assets::environment::create_env(
            &mut data,
            Some("prod"),
            "SECRET_KEY",
            "PLAIN_TEXT_NEVER_SHOWN",
            "密钥",
            true,
            true,
        )
        .unwrap();
        JsonRepository::new().save(&env.ws, &data).unwrap();

        let app = App::with_workspace(env.ws.clone(), env.scripts.clone(), None).unwrap();
        let found = app
            .entries
            .iter()
            .find(|e| e.name == "SECRET_KEY")
            .expect("managed env should be visible in TUI");
        assert_eq!(found.path.to_string_lossy(), crate::core::secret::MASK);
        assert!(
            !found
                .raw_def
                .as_deref()
                .unwrap_or("")
                .contains("PLAIN_TEXT_NEVER_SHOWN")
        );
    }
}
