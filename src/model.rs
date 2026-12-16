use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::safety::Guard;

/// One thing the user has accumulated in their shell environment.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    /// Stable id used as the key in the metadata store.
    pub id: String,
    /// Display name: basename of the script/target, or the variable name.
    pub name: String,
    pub kind: Kind,
    /// Absolute path to the script, symlink target, directory, or rc value.
    pub path: PathBuf,
    /// For symlinks: the link path on disk. For rc entries: the rc file path.
    pub origin: Option<PathBuf>,
    pub executable: bool,
    /// True if this entry's directory is currently present in `$PATH`.
    pub in_path: bool,
    pub size: u64,
    /// Unix timestamp of last modification.
    pub modified: Option<i64>,
    /// Which PATH/candidate directory this was found in, if any.
    pub path_dir: Option<PathBuf>,
    /// Where the entry came from: PATH scan, project scripts/, or a shell rc file.
    pub source: Source,
    /// Initial note auto-extracted from the script's leading `#` comment.
    pub auto_note: Option<String>,
    /// Line number in the rc file, if parsed from an rc file.
    pub line_no: Option<usize>,
    /// Raw definition line in the rc file, if parsed from an rc file.
    pub raw_def: Option<String>,
    /// Pre-computed health problems for script-like entries.
    pub health: Health,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    Script,
    Symlink,
    Binary,
    Directory,
    /// An `export VAR=value` line from a shell rc file.
    Variable,
    /// An `alias name=...` line from a shell rc file.
    Alias,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Script => "script",
            Kind::Symlink => "link",
            Kind::Binary => "bin",
            Kind::Directory => "dir",
            Kind::Variable => "env",
            Kind::Alias => "alias",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Source {
    Path,
    ScriptDir(PathBuf),
    Rc(PathBuf),
}

impl Source {
    pub fn label(&self) -> String {
        match self {
            Source::Path => "PATH".to_string(),
            Source::ScriptDir(p) => p
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "scripts".to_string()),
            Source::Rc(p) => p
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string()),
        }
    }
}

/// User-authored metadata, persisted separately from the scanned files.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Meta {
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub command: String,
    /// Environment variables to export just before running the entry.
    #[serde(default)]
    pub env: Vec<EnvVar>,
    #[serde(default)]
    pub favorite: bool,
    /// Outcome of the most recent run, if any.
    #[serde(default)]
    pub last_run: Option<RunRecord>,
    /// Most-recent-first list of argument strings the user has run with.
    #[serde(default)]
    pub param_history: Vec<String>,
}

/// What happened the last time an entry was run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunRecord {
    /// Unix timestamp when the run started.
    pub at: i64,
    pub duration_ms: u64,
    /// `None` while a background (tmux) run is still in flight.
    pub exit_code: Option<i32>,
    /// Arguments used, for replaying from history.
    #[serde(default)]
    pub args: String,
}

impl RunRecord {
    pub fn ok(&self) -> bool {
        self.exit_code == Some(0)
    }
}

/// An environment variable attached to a single entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnvVar {
    pub key: String,
    pub value: String,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

/// True if `s` is a valid POSIX shell variable identifier (`[A-Za-z_][A-Za-z0-9_]*`).
///
/// Used before interpolating a variable name into `export NAME=...` so a typo
/// or crafted key cannot break shell syntax or inject commands.
pub fn is_valid_env_key(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A named set of environment variables, switched as a unit.
///
/// `dev` and `prod` are the common case, but any name works. Exactly one
/// profile is active at a time; its variables are exported by `env.sh` and by
/// runs started from shshelf.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    /// Optional short description shown in the profile picker.
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub vars: Vec<EnvVar>,
}

impl Profile {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Default::default()
        }
    }

    /// Enabled variables with a non-empty key.
    pub fn active_vars(&self) -> impl Iterator<Item = &EnvVar> {
        self.vars.iter().filter(|v| v.enabled && !v.key.is_empty())
    }
}

/// A file that was moved to `.shshelf/trash/` instead of being deleted.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrashItem {
    /// Unique id; also the directory name under `trash/`.
    pub id: String,
    /// Where the file was before it was trashed, for restoration.
    pub original: PathBuf,
    /// Unix timestamp of when it was trashed.
    pub at: i64,
    /// Size in bytes, for display.
    pub size: u64,
}

impl TrashItem {
    pub fn display_name(&self) -> String {
        self.original
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.original.display().to_string())
    }
}

/// How the user wants to start things.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchMode {
    /// Run in a tmux window so the terminal UI keeps running.
    Tmux,
    /// Suspend the UI and run in the foreground, returning when it exits.
    Foreground,
}

pub fn user_home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// PATH entries that actually exist, deduplicated, in PATH order,
/// plus common user bin directories that may have been forgotten from PATH.
pub fn path_dirs(include_system: bool) -> Vec<PathBuf> {
    let home = user_home();
    let mut seen = BTreeSet::new();
    let mut dirs = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            if !dir.is_dir() {
                continue;
            }
            let owned = dir.starts_with(&home) || dir.starts_with(home.join(".local"));
            if !include_system && !owned {
                continue;
            }
            if seen.insert(dir.clone()) {
                dirs.push(dir);
            }
        }
    }
    for cand in [
        home.join("bin"),
        home.join(".local/bin"),
        home.join("go/bin"),
        home.join(".cargo/bin"),
        home.join(".npm-global/bin"),
        home.join(".local/share/pnpm"),
    ] {
        if cand.is_dir() && seen.insert(cand.clone()) {
            dirs.push(cand);
        }
    }
    dirs
}

/// True if `dir` exists in the user's current `$PATH` environment variable.
pub fn on_path(dir: &Path) -> bool {
    let target = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    std::env::var_os("PATH")
        .map(|p| {
            std::env::split_paths(&p).any(|d| {
                d == dir
                    || std::fs::canonicalize(&d)
                        .map(|c| c == target)
                        .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

pub fn scan_path(dirs: &[PathBuf]) -> Vec<Entry> {
    let mut out = Vec::new();
    let exists = CachedExists::new();
    for dir in dirs {
        let dir_in_path = on_path(dir);
        let Ok(read) = std::fs::read_dir(dir) else {
            continue;
        };
        for dent in read.flatten() {
            let path = dent.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            let name = dent.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let is_link = meta.file_type().is_symlink();
            let target = if is_link {
                std::fs::read_link(&path).ok()
            } else {
                None
            };
            let resolved_path = target
                .as_ref()
                .map(|t| resolve(&path, t))
                .unwrap_or_else(|| path.clone());
            let followed = std::fs::metadata(&path).ok();
            let is_dir = followed.as_ref().map(|m| m.is_dir()).unwrap_or(false);
            let kind = if is_dir {
                Kind::Directory
            } else if is_link {
                Kind::Symlink
            } else if has_shebang(&path) || has_script_ext(&path) {
                Kind::Script
            } else if is_executable(&meta) {
                Kind::Binary
            } else {
                Kind::Script
            };
            let executable = followed.as_ref().map(is_executable).unwrap_or(false);
            let size = followed.as_ref().map(|m| m.len()).unwrap_or(0);
            let modified = followed
                .as_ref()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64);
            let auto_note =
                if matches!(kind, Kind::Script | Kind::Symlink) && resolved_path.is_file() {
                    extract_auto_note(&resolved_path)
                } else {
                    None
                };
            let in_path = if is_dir {
                on_path(&resolved_path)
            } else {
                dir_in_path
            };
            let health = if matches!(kind, Kind::Script)
                && resolved_path.is_file()
                && path_dir_is_managed(&path)
            {
                check_health(&resolved_path, executable, &exists)
            } else {
                Health::default()
            };
            out.push(Entry {
                id: format!("path:{}", path.display()),
                name,
                kind,
                path: resolved_path,
                origin: if is_link { Some(path) } else { None },
                executable,
                in_path,
                size,
                modified,
                path_dir: Some(dir.clone()),
                source: Source::Path,
                auto_note,
                line_no: None,
                raw_def: None,
                health,
            });
        }
    }
    out
}

/// Health checks are only meaningful for the project's own scripts; running
/// them across every binary in /usr/bin would be noise and slow.
fn path_dir_is_managed(path: &Path) -> bool {
    has_script_ext(path) || has_shebang(path)
}

/// Memoised `command_exists`, since a scripts/ tree shares few interpreters
/// but many dependency checks.
struct CachedExists {
    cache: std::cell::RefCell<std::collections::HashMap<String, bool>>,
}

impl CachedExists {
    fn new() -> Self {
        Self {
            cache: std::cell::RefCell::new(std::collections::HashMap::new()),
        }
    }
}

impl crate::model::Exists for CachedExists {
    fn exists(&self, name: &str) -> bool {
        if let Some(v) = self.cache.borrow().get(name) {
            return *v;
        }
        let v = command_exists(name);
        self.cache.borrow_mut().insert(name.to_string(), v);
        v
    }
}

/// Abstraction over "is this command on PATH" so health checks are testable.
pub trait Exists {
    fn exists(&self, name: &str) -> bool;
}

impl<F: Fn(&str) -> bool> Exists for F {
    fn exists(&self, name: &str) -> bool {
        self(name)
    }
}

/// Scan an explicit directory (e.g. the project's `scripts/` folder) recursively.
pub fn scan_script_dir(root: &Path) -> Vec<Entry> {
    let mut out = Vec::new();
    let exists = CachedExists::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for dent in read.flatten() {
            let path = dent.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                stack.push(path);
                continue;
            }
            let name = dent.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Some(kind) = classify_script(&path) else {
                continue;
            };
            let auto_note = extract_auto_note(&path);
            let in_path = path.parent().map(on_path).unwrap_or(false);
            let executable = is_executable(&meta);
            let health = check_health(&path, executable, &exists);
            let display_name = path
                .strip_prefix(root)
                .ok()
                .and_then(|rel| {
                    let s = rel.to_string_lossy();
                    if s.contains('/') {
                        Some(s.into_owned())
                    } else {
                        None
                    }
                })
                .unwrap_or(name);
            out.push(Entry {
                id: format!("script:{}", path.display()),
                name: display_name,
                kind,
                path: path.clone(),
                origin: None,
                executable,
                in_path,
                size: meta.len(),
                modified: meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64),
                path_dir: None,
                source: Source::ScriptDir(root.to_path_buf()),
                auto_note,
                line_no: None,
                raw_def: None,
                health,
            });
        }
    }
    out
}

/// Create a new executable script inside `script_dir` (enforced by `Guard`).
pub fn create_script(guard: &Guard, script_dir: &Path, rel_input: &str) -> anyhow::Result<PathBuf> {
    let trimmed = rel_input.trim();
    if trimmed.is_empty() {
        anyhow::bail!("脚本路径不能为空");
    }
    let rel = Path::new(trimmed);
    if rel.is_absolute()
        || rel.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        anyhow::bail!("请输入相对路径（不能包含 .. 或以 / 开头）");
    }
    let mut target = script_dir.join(rel);
    if target.extension().is_none() {
        target.set_extension("sh");
    }
    if target.exists() {
        anyhow::bail!("脚本已存在: {}", target.display());
    }
    let template = match target.extension().and_then(|e| e.to_str()) {
        Some("py") => {
            "#!/usr/bin/env python3\n# 描述此脚本用途\n\ndef main() -> None:\n    pass\n\nif __name__ == \"__main__\":\n    main()\n"
        }
        _ => "#!/usr/bin/env bash\n# 描述此脚本用途\nset -euo pipefail\n\n",
    };
    guard
        .write(&target, template.as_bytes())
        .map_err(|d| anyhow::anyhow!(d))?;
    guard
        .set_executable(&target)
        .map_err(|d| anyhow::anyhow!(d))?;
    Ok(target)
}

fn has_script_ext(path: &Path) -> bool {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "sh" | "bash" | "zsh" | "fish" | "py" | "rb" | "pl" | "lua" | "js" | "ts"
    )
}

/// Decide whether a file in a scripts directory is something worth managing.
fn classify_script(path: &Path) -> Option<Kind> {
    let name = path.file_name()?.to_string_lossy();
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if path.is_symlink() {
        return Some(Kind::Symlink);
    }
    if has_script_ext(path) {
        return Some(Kind::Script);
    }
    if ext.is_empty() && name != "README" && has_shebang(path) {
        return Some(Kind::Script);
    }
    None
}

fn has_shebang(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut buf = [0u8; 2];
    f.read_exact(&mut buf).is_ok() && &buf == b"#!"
}

/// Extract the first descriptive `# ...` comment near the top of a script.
pub fn extract_auto_note(path: &Path) -> Option<String> {
    use std::io::{BufRead, BufReader};
    let f = std::fs::File::open(path).ok()?;
    let reader = BufReader::new(f);
    for line in reader.lines().take(6) {
        let line = line.ok()?;
        if line.contains('\0') {
            return None;
        }
        let t = line.trim();
        if t.is_empty() || t.starts_with("#!") {
            continue;
        }
        if let Some(comment) = t.strip_prefix('#') {
            let text = comment.trim();
            if text.is_empty()
                || text.starts_with("shellcheck")
                || text.starts_with("-*-")
                || text.starts_with("coding:")
            {
                continue;
            }
            return Some(text.to_string());
        }
        // Stop once we hit actual code.
        break;
    }
    None
}

pub fn is_executable(meta: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}

/// Resolve a symlink target against its link's parent directory.
fn resolve(link: &Path, target: &Path) -> PathBuf {
    if target.is_absolute() {
        return target.to_path_buf();
    }
    link.parent()
        .map(|p| p.join(target))
        .unwrap_or_else(|| target.to_path_buf())
}

/// True if `name` resolves to an executable file on PATH.
pub fn command_exists(name: &str) -> bool {
    if name.is_empty() || name.contains('/') {
        return Path::new(name).is_file();
    }
    std::env::var_os("PATH")
        .map(|path| {
            std::env::split_paths(&path).map(|d| d.join(name)).any(|p| {
                p.is_file()
                    && std::fs::metadata(&p)
                        .map(|m| is_executable(&m))
                        .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "K", "M", "G", "T"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{bytes}{}", UNITS[0])
    } else {
        format!("{v:.1}{}", UNITS[i])
    }
}

/// The interpreter a script declares on its shebang line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shebang {
    /// e.g. `bash`, `python3`, `node` — the binary found after `env` if present.
    pub binary: String,
    /// Language name for display purposes.
    pub language: &'static str,
}

/// Parse the shebang of a text file, if it has one.
///
/// Handles `#!/bin/bash`, `#!/usr/bin/env python3`, and
/// `#!/usr/bin/env -S node --flag`.
pub fn parse_shebang(path: &Path) -> Option<Shebang> {
    use std::io::{BufRead, BufReader};
    let f = std::fs::File::open(path).ok()?;
    let first = BufReader::new(f).lines().next()?.ok()?;
    let rest = first.strip_prefix("#!")?.trim();
    let mut parts = rest.split_whitespace();
    let mut binary = parts.next()?.to_string();
    if binary == "/usr/bin/env" || binary.ends_with("/env") {
        // `env [-S] cmd [args...]`
        for p in parts {
            if p == "-S" || p.starts_with('-') {
                continue;
            }
            binary = p.to_string();
            break;
        }
    } else {
        // Use the basename of an absolute interpreter path.
        binary = binary.rsplit('/').next().unwrap_or(&binary).to_string();
    }
    let language = match binary.as_str() {
        "bash" | "sh" | "zsh" | "fish" | "dash" | "ksh" => "shell",
        "python" | "python3" => "python",
        "node" | "nodejs" | "deno" | "bun" => "javascript",
        "ruby" => "ruby",
        "perl" => "perl",
        "lua" | "luajit" => "lua",
        "php" => "php",
        "pwsh" | "powershell" => "powershell",
        _ => "text",
    };
    Some(Shebang { binary, language })
}

/// External commands a script declares it needs, via a line like
/// `# deps: jq, ffmpeg, docker`.
pub fn declared_deps(path: &Path) -> Vec<String> {
    use std::io::{BufRead, BufReader};
    let Ok(f) = std::fs::File::open(path) else {
        return Vec::new();
    };
    for line in BufReader::new(f).lines().take(10) {
        let Ok(line) = line else { continue };
        let t = line.trim();
        let Some(rest) = t.strip_prefix('#') else {
            if !t.is_empty() && !t.starts_with("#!") {
                break;
            }
            continue;
        };
        let rest = rest.trim();
        // Accept `deps:`, `dependencies:`, `requires:`, `依赖:`.
        let Some(list) = rest
            .strip_prefix("deps:")
            .or_else(|| rest.strip_prefix("dependencies:"))
            .or_else(|| rest.strip_prefix("requires:"))
            .or_else(|| rest.strip_prefix("依赖:"))
            .or_else(|| rest.strip_prefix("依赖："))
        else {
            continue;
        };
        return list
            .split([',', '，', ' '])
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty())
            .collect();
    }
    Vec::new()
}

/// Everything that could stop a script from running cleanly.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    /// The file exists but is not executable.
    pub not_executable: bool,
    /// The shebang interpreter is not on PATH.
    pub missing_interpreter: Option<String>,
    /// Commands declared with `# deps:` that are not on PATH.
    pub missing_deps: Vec<String>,
    /// All commands declared with `# deps:` paired with whether each is on PATH.
    /// Pre-computed during scan so UI rendering never re-reads files or walks `$PATH`.
    #[serde(default)]
    pub deps: Vec<(String, bool)>,
}

impl Health {
    pub fn is_ok(&self) -> bool {
        !self.not_executable && self.missing_interpreter.is_none() && self.missing_deps.is_empty()
    }

    /// Short one-line summary for the list; `None` when healthy.
    pub fn warning(&self) -> Option<String> {
        if self.not_executable {
            return Some("缺执行权限".to_string());
        }
        if let Some(interp) = &self.missing_interpreter {
            return Some(format!("缺解释器 {interp}"));
        }
        if !self.missing_deps.is_empty() {
            return Some(format!("缺依赖 {}", self.missing_deps.join(", ")));
        }
        None
    }
}

/// Check a script file for the problems a user would otherwise hit at run time.
///
/// `exists` is injected so tests do not depend on the host's PATH.
pub fn check_health(path: &Path, executable: bool, exists: &dyn Exists) -> Health {
    let mut h = Health {
        not_executable: path.is_file() && !executable,
        ..Default::default()
    };
    if !path.is_file() {
        return h;
    }
    if let Some(sb) = parse_shebang(path) {
        if !exists.exists(&sb.binary) {
            h.missing_interpreter = Some(sb.binary.clone());
        }
    }
    let deps: Vec<(String, bool)> = declared_deps(path)
        .into_iter()
        .map(|dep| {
            let ok = exists.exists(&dep);
            (dep, ok)
        })
        .collect();
    h.missing_deps = deps
        .iter()
        .filter(|(_, ok)| !ok)
        .map(|(dep, _)| dep.clone())
        .collect();
    h.deps = deps;
    h
}

/// Fuzzy-subsequence match, fzf-style: `dbd` matches `db-dump.sh`.
///
/// Returns a score where higher is better, or `None` if the query's characters
/// do not all appear in order. Consecutive and word-boundary hits score higher.
pub fn fuzzy_score(query: &str, target: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    let q: Vec<char> = query.to_lowercase().chars().collect();
    let t: Vec<char> = target.to_lowercase().chars().collect();
    let mut ti = 0;
    let mut score = 0i32;
    let mut last_hit: Option<usize> = None;
    for &qc in &q {
        let mut found = None;
        while ti < t.len() {
            if t[ti] == qc {
                found = Some(ti);
                break;
            }
            ti += 1;
        }
        let hit = found?;
        score += 10;
        if last_hit.map(|l| l + 1 == hit).unwrap_or(false) {
            score += 15; // consecutive
        }
        // Word boundary bonus: start, or after - _ . / space.
        if hit == 0
            || matches!(
                t.get(hit.wrapping_sub(1)),
                Some('-' | '_' | '.' | '/' | ' ') | None
            )
        {
            score += 20;
        }
        last_hit = Some(hit);
        ti = hit + 1;
    }
    // Prefer shorter targets when scores tie.
    Some(score - (t.len() as i32 / 4))
}

/// A parsed search query: free-text plus structured filters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    /// Remaining text to fuzzy-match against the name.
    pub text: String,
    /// `@...` tokens. Supported: `@no-path`, `@warn`, `@fav`, `@script`.
    pub flags: Vec<String>,
    /// `#...` tokens matched against the entry's tags.
    pub tags: Vec<String>,
}

impl Query {
    pub fn parse(raw: &str) -> Self {
        let mut q = Query::default();
        for token in raw.split_whitespace() {
            if let Some(flag) = token.strip_prefix('@') {
                q.flags.push(flag.to_lowercase());
            } else if let Some(tag) = token.strip_prefix('#') {
                if !tag.is_empty() {
                    q.tags.push(tag.to_lowercase());
                }
            } else {
                if !q.text.is_empty() {
                    q.text.push(' ');
                }
                q.text.push_str(token);
            }
        }
        q
    }

    /// True when no filter is set (used by tests).
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.flags.is_empty() && self.tags.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_second_line_comment() {
        let p = std::env::temp_dir().join("shshelf-test-autonote.sh");
        std::fs::write(&p, "#!/usr/bin/env bash\n# 备份本地数据库\nset -e\n").unwrap();
        assert_eq!(extract_auto_note(&p).as_deref(), Some("备份本地数据库"));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn skips_shellcheck_directive() {
        let p = std::env::temp_dir().join("shshelf-test-shellcheck.sh");
        std::fs::write(
            &p,
            "#!/usr/bin/env bash\n# shellcheck disable=SC2086\n# 真正的说明\n",
        )
        .unwrap();
        assert_eq!(extract_auto_note(&p).as_deref(), Some("真正的说明"));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn fuzzy_matches_abbreviation() {
        assert!(fuzzy_score("dbd", "db-dump.sh").is_some());
        assert!(fuzzy_score("serv", "serve.sh").is_some());
        assert!(fuzzy_score("xyz", "db-dump.sh").is_none());
        // Out-of-order characters must not match: p comes after d in the target.
        assert!(fuzzy_score("pd", "db-dump.sh").is_none());
    }

    #[test]
    fn fuzzy_prefers_word_boundaries() {
        // `sp` should score higher on "serve-pg" than on "grasp".
        let a = fuzzy_score("sp", "serve-pg").unwrap();
        let b = fuzzy_score("sp", "grasp").unwrap();
        assert!(a > b, "boundary hit should win: {a} vs {b}");
    }

    #[test]
    fn query_parses_flags_and_tags() {
        let q = Query::parse("@no-path #backup dbd");
        assert_eq!(q.text, "dbd");
        assert_eq!(q.flags, vec!["no-path"]);
        assert_eq!(q.tags, vec!["backup"]);
        assert!(!q.is_empty());

        let empty = Query::parse("   ");
        assert!(empty.is_empty());
    }

    #[test]
    fn query_tags_are_case_insensitive() {
        let q = Query::parse("#Backup");
        assert_eq!(q.tags, vec!["backup"]);
    }

    #[test]
    fn parses_shebang_variants() {
        let dir = std::env::temp_dir();
        let cases = [
            ("#!/bin/bash\n", "bash"),
            ("#!/usr/bin/env python3\n", "python3"),
            ("#!/usr/bin/env -S node --experimental\n", "node"),
            ("#!/usr/bin/perl -w\n", "perl"),
        ];
        for (i, (line, expected)) in cases.iter().enumerate() {
            let p = dir.join(format!("shshelf-shebang-{i}.txt"));
            std::fs::write(&p, line).unwrap();
            let sb = parse_shebang(&p).unwrap();
            assert_eq!(&sb.binary, expected, "input: {line:?}");
            let _ = std::fs::remove_file(&p);
        }
    }

    #[test]
    fn shebang_none_without_hashbang() {
        let p = std::env::temp_dir().join("shshelf-noshebang.txt");
        std::fs::write(&p, "echo hi\n").unwrap();
        assert!(parse_shebang(&p).is_none());
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn reads_declared_deps() {
        let p = std::env::temp_dir().join("shshelf-deps.sh");
        std::fs::write(
            &p,
            "#!/usr/bin/env bash\n# 备份\n# deps: jq, ffmpeg,docker\necho hi\n",
        )
        .unwrap();
        assert_eq!(declared_deps(&p), vec!["jq", "ffmpeg", "docker"]);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn reads_chinese_deps_line() {
        let p = std::env::temp_dir().join("shshelf-deps-cn.sh");
        std::fs::write(&p, "#!/usr/bin/env bash\n# 依赖: jq，curl\necho hi\n").unwrap();
        assert_eq!(declared_deps(&p), vec!["jq", "curl"]);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn health_flags_missing_exec_bit_and_deps() {
        let p = std::env::temp_dir().join("shshelf-health.sh");
        std::fs::write(
            &p,
            "#!/usr/bin/env bash\n# deps: definitely-not-installed-xyz\n",
        )
        .unwrap();
        // Simulate: bash exists, the dep does not.
        let exists = |name: &str| name == "bash";
        let h = check_health(&p, false, &exists);
        assert!(h.not_executable);
        assert_eq!(h.missing_interpreter, None);
        assert_eq!(h.missing_deps, vec!["definitely-not-installed-xyz"]);
        assert_eq!(
            h.deps,
            vec![("definitely-not-installed-xyz".to_string(), false)]
        );
        assert!(h.warning().unwrap().contains("执行权限"));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn health_flags_missing_interpreter() {
        let p = std::env::temp_dir().join("shshelf-health-interp.sh");
        std::fs::write(&p, "#!/usr/bin/env definitely-not-a-real-interp\n").unwrap();
        let exists = |_: &str| false;
        let h = check_health(&p, true, &exists);
        assert_eq!(
            h.missing_interpreter.as_deref(),
            Some("definitely-not-a-real-interp")
        );
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn healthy_script_has_no_warning() {
        let p = std::env::temp_dir().join("shshelf-health-ok.sh");
        std::fs::write(&p, "#!/usr/bin/env bash\necho hi\n").unwrap();
        let exists = |name: &str| name == "bash";
        let h = check_health(&p, true, &exists);
        assert!(h.is_ok());
        assert!(h.warning().is_none());
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn formats_human_size() {
        assert_eq!(human_size(512), "512B");
        assert_eq!(human_size(2048), "2.0K");
    }

    #[test]
    fn validates_posix_env_keys() {
        assert!(is_valid_env_key("PATH"));
        assert!(is_valid_env_key("_PRIVATE_1"));
        assert!(is_valid_env_key("a1_b2"));
        assert!(!is_valid_env_key(""));
        assert!(!is_valid_env_key("1ABC"));
        assert!(!is_valid_env_key("FOO=bar"));
        assert!(!is_valid_env_key("FOO; rm -rf /"));
        assert!(!is_valid_env_key("FOO$(id)"));
        assert!(!is_valid_env_key("FOO-BAR"));
    }
}

#[cfg(test)]
mod scan_tests {
    use super::*;

    #[test]
    fn scan_marks_non_executable_scripts() {
        let dir = std::env::temp_dir().join("shshelf-scan-noexec");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("noexec.sh");
        std::fs::write(&p, "#!/usr/bin/env bash\necho hi\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();

        let entries = scan_script_dir(&dir);
        let e = entries.iter().find(|e| e.name == "noexec.sh").unwrap();
        assert!(!e.executable, "should be non-executable");
        assert!(
            e.health.not_executable,
            "health should flag it; got {:?}",
            e.health
        );
        assert!(e.health.warning().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
