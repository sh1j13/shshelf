//! Lightweight Unix-style executable plugin discovery and runner.
//!
//! Discovers executable `shshelf-<name>` binaries/scripts under:
//! 1. `<workspace>/plugins/` (highest priority)
//! 2. Directories on `$PATH`
//!
//! Plugins receive `SHSHELF_WORKSPACE` and `SHSHELF_VERSION` in their
//! environment so extensions can interact with shshelf without ABI coupling.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::model::is_executable;
use crate::storage::Workspace;

const PLUGIN_PREFIX: &str = "shshelf-";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginInfo {
    pub name: String,
    pub path: PathBuf,
    pub source: &'static str,
}

/// Discover all executable `shshelf-*` plugins in `<workspace>/plugins/` and `$PATH`.
pub fn list_plugins(workspace: &Workspace) -> Vec<PluginInfo> {
    let mut dirs: Vec<(PathBuf, &'static str)> = vec![(workspace.plugins_dir(), "workspace")];
    if let Some(raw) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&raw) {
            dirs.push((dir, "PATH"));
        }
    }
    discover_plugins_in(&dirs)
}

/// Discover plugins from explicit `(dir, source_label)` pairs (testable in isolation).
pub fn discover_plugins_in(dirs: &[(PathBuf, &'static str)]) -> Vec<PluginInfo> {
    let mut found: BTreeMap<String, PluginInfo> = BTreeMap::new();
    for (dir, source) in dirs {
        let Ok(read) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in read.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if !meta.is_file() || !is_executable(&meta) {
                continue;
            }
            let file_name = entry.file_name().to_string_lossy().into_owned();
            let Some(name) = file_name.strip_prefix(PLUGIN_PREFIX) else {
                continue;
            };
            if !is_valid_plugin_name(name) {
                continue;
            }
            // Earlier directories (workspace/plugins) win over later ($PATH) ones.
            found.entry(name.to_string()).or_insert_with(|| PluginInfo {
                name: name.to_string(),
                path,
                source,
            });
        }
    }
    found.into_values().collect()
}

/// Execute a named plugin with `args`, passing `SHSHELF_WORKSPACE` and
/// `SHSHELF_VERSION` in the environment. Returns the exit code.
pub fn run_plugin(workspace: &Workspace, name: &str, args: &[String]) -> anyhow::Result<i32> {
    if !is_valid_plugin_name(name) {
        anyhow::bail!("无效的插件名称: {name}");
    }
    let plugin = list_plugins(workspace)
        .into_iter()
        .find(|p| p.name == name)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "找不到插件 '{name}'（请将可执行文件 {PLUGIN_PREFIX}{name} 放入 {} 或 PATH）",
                workspace.plugins_dir().display()
            )
        })?;
    run_plugin_path(workspace, &plugin.path, args)
}

pub fn run_plugin_path(workspace: &Workspace, path: &Path, args: &[String]) -> anyhow::Result<i32> {
    let status = Command::new(path)
        .args(args)
        .env(crate::storage::workspace::WORKSPACE_ENV, workspace.root())
        .env("SHSHELF_VERSION", env!("CARGO_PKG_VERSION"))
        .status()
        .map_err(|e| anyhow::anyhow!("执行插件 {} 失败: {e}", path.display()))?;
    Ok(status.code().unwrap_or(1))
}

pub fn is_valid_plugin_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    struct TempPluginEnv {
        ws: Workspace,
    }

    impl TempPluginEnv {
        fn new(name: &str) -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir()
                .join(format!("shshelf-plug-{name}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let ws = Workspace::at(root);
            ws.init().unwrap();
            Self { ws }
        }
    }

    impl Drop for TempPluginEnv {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.ws.root());
        }
    }

    #[cfg(unix)]
    #[test]
    fn discovers_and_executes_workspace_plugin_with_env_injection() {
        let env = TempPluginEnv::new("run");
        let plugin_path = env.ws.plugins_dir().join("shshelf-ping");
        env.ws
            .guard()
            .write(
                &plugin_path,
                b"#!/bin/sh\ntest -n \"$SHSHELF_WORKSPACE\" && test \"$1\" = \"pong\"\n",
            )
            .unwrap();
        env.ws.guard().set_executable(&plugin_path).unwrap();

        let list = discover_plugins_in(&[(env.ws.plugins_dir(), "workspace")]);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "ping");

        let code = run_plugin_path(&env.ws, &plugin_path, &["pong".into()]).unwrap();
        assert_eq!(code, 0);

        assert!(!is_valid_plugin_name("../evil"));
        assert!(!is_valid_plugin_name(""));
    }
}
