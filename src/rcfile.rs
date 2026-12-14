//! Read-only parsing of shell rc files.
//!
//! shshelf never edits these files. The parser exists so the UI can *show* you
//! which variables and aliases you defined and where, which is the whole point
//! of "I forgot what I put in my zshrc". Writing is deliberately not
//! implemented: see [`crate::safety`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{Entry, Kind, Source};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RcFile {
    pub path: PathBuf,
    pub defs: Vec<DefRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DefRecord {
    pub line_no: usize,
    pub kind: Kind,
    pub name: String,
    pub value: String,
    pub raw: String,
}

pub fn default_rc_files() -> Vec<PathBuf> {
    let home = crate::model::user_home();
    let mut out = Vec::new();
    for name in [".zshrc", ".bashrc", ".bash_profile", ".profile"] {
        let p = home.join(name);
        if p.is_file() {
            out.push(p);
        }
    }
    let drop = home.join(".bashrc.d");
    if let Ok(read) = std::fs::read_dir(&drop) {
        for dent in read.flatten() {
            let p = dent.path();
            if p.extension().map(|e| e == "sh").unwrap_or(false) {
                out.push(p);
            }
        }
    }
    out
}

/// Parse one rc file into top-level definitions. Read-only.
pub fn parse(path: &Path) -> std::io::Result<RcFile> {
    let text = std::fs::read_to_string(path)?;
    Ok(parse_text(path, &text))
}

pub fn parse_text(path: &Path, text: &str) -> RcFile {
    let mut defs = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let no = i + 1;
        // Skip indented lines (inside functions / if blocks / loops) to avoid
        // mistaking local variables for top-level environment definitions.
        if line.starts_with(' ') || line.starts_with('\t') {
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((kind, name, value)) = parse_def(trimmed) {
            defs.push(DefRecord {
                line_no: no,
                kind,
                name,
                value,
                raw: line.to_string(),
            });
        }
    }
    RcFile {
        path: path.to_path_buf(),
        defs,
    }
}

fn parse_def(line: &str) -> Option<(Kind, String, String)> {
    if let Some(rest) = line.strip_prefix("alias ") {
        let rest = rest.trim();
        let (name, value) = rest.split_once('=')?;
        let name = name.trim();
        if name.is_empty() || name.contains(char::is_whitespace) {
            return None;
        }
        let value = strip_quotes(value.trim());
        return Some((Kind::Alias, name.to_string(), value));
    }
    if let Some(rest) = line
        .strip_prefix("export ")
        .or_else(|| line.strip_prefix("typeset -x "))
    {
        let rest = rest.trim();
        if let Some((name, value)) = rest.split_once('=') {
            let name = name.trim();
            if !is_ident(name) {
                return None;
            }
            let value = strip_quotes(value.trim());
            return Some((Kind::Variable, name.to_string(), value));
        } else if is_ident(rest) {
            return Some((Kind::Variable, rest.to_string(), String::new()));
        }
        return None;
    }
    // Top-level bare assignment: only treat ALL_CAPS_ENV=... without spaces around `=`
    // as an environment variable (avoids `if [ "$a" = "b" ]` and lowercase temp vars).
    if let Some((name, value)) = line.split_once('=') {
        if !name.ends_with(char::is_whitespace) && is_env_ident(name) && !value.starts_with('=') {
            let value = strip_quotes(value.trim());
            return Some((Kind::Variable, name.to_string(), value));
        }
    }
    None
}

fn strip_quotes(s: &str) -> String {
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_env_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_uppercase() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// Build entries for env vars and aliases using stable IDs (by file + kind + name,
/// NOT line number, so editing an rc file does not orphan saved notes/tags).
pub fn entries_from_rc(files: &[RcFile]) -> Vec<Entry> {
    let mut out = Vec::new();
    for f in files {
        let mut counts: HashMap<(Kind, String), usize> = HashMap::new();
        for d in &f.defs {
            let count = counts.entry((d.kind, d.name.clone())).or_insert(0);
            *count += 1;
            let suffix = if *count > 1 {
                format!("#{count}")
            } else {
                String::new()
            };
            let id = format!(
                "rc:{}:{}:{}{}",
                f.path.display(),
                d.kind.label(),
                d.name,
                suffix
            );
            let path = definition_path(&d.kind, &d.name, &d.value);
            out.push(Entry {
                id,
                name: d.name.clone(),
                kind: d.kind,
                path,
                origin: Some(f.path.clone()),
                executable: false,
                in_path: d.name == "PATH",
                size: d.raw.len() as u64,
                modified: file_mtime(&f.path),
                path_dir: None,
                source: Source::Rc(f.path.clone()),
                auto_note: None,
                line_no: Some(d.line_no),
                raw_def: Some(d.raw.clone()),
                health: Default::default(),
            });
        }
    }
    out
}

fn definition_path(kind: &Kind, name: &str, value: &str) -> PathBuf {
    match kind {
        Kind::Alias => PathBuf::from(value),
        Kind::Variable if name == "PATH" => {
            let first = value.split(':').next().unwrap_or(value);
            PathBuf::from(expand(first))
        }
        _ => PathBuf::from(value),
    }
}

pub fn expand(s: &str) -> String {
    let home = crate::model::user_home();
    let mut out = s.to_string();
    out = out.replace("${HOME}", &home.display().to_string());
    out = out.replace("$HOME", &home.display().to_string());
    out
}

fn file_mtime(path: &Path) -> Option<i64> {
    std::fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_top_level_and_ignores_indented_or_conditionals() {
        let sample = r#"
# comment
export GOPATH="$HOME/go"
alias ll='ls -la'
EDITOR=vim
if [ "$FOO" = "bar" ]; then
    local_var=123
    export INNER=should_ignore
fi
"#;
        let rc = parse_text(Path::new("/tmp/.zshrc"), sample);
        assert_eq!(rc.defs.len(), 3);
        assert_eq!(rc.defs[0].name, "GOPATH");
        assert_eq!(rc.defs[1].name, "ll");
        assert_eq!(rc.defs[1].kind, Kind::Alias);
        assert_eq!(rc.defs[2].name, "EDITOR");
    }

    #[test]
    fn stable_ids_survive_line_shifts() {
        let rc1 = parse_text(Path::new("/tmp/.zshrc"), "export FOO=1\n");
        let rc2 = parse_text(
            Path::new("/tmp/.zshrc"),
            "# new line\n# another\nexport FOO=1\n",
        );
        let e1 = entries_from_rc(&[rc1]);
        let e2 = entries_from_rc(&[rc2]);
        assert_eq!(e1[0].id, e2[0].id);
        assert_eq!(e1[0].line_no, Some(1));
        assert_eq!(e2[0].line_no, Some(3));
    }
}
