//! The global workspace: where shshelf keeps state, managed assets and backups.
//!
//! One workspace serves every directory the user runs shshelf from, so notes and
//! tags do not disappear when the current directory changes. The default root is
//! a sibling of the project, `../shshelf-workspace`; `SHSHELF_WORKSPACE`
//! overrides it (tests rely on that to stay isolated).

use std::path::{Path, PathBuf};

use crate::safety::Guard;

/// Name of the default workspace directory, created next to the project.
pub const DEFAULT_DIR_NAME: &str = "shshelf-workspace";

/// Environment variable that overrides the workspace location entirely.
pub const WORKSPACE_ENV: &str = "SHSHELF_WORKSPACE";

#[derive(Debug, Clone)]
pub struct Workspace {
    root: PathBuf,
}

impl Workspace {
    /// Resolve the workspace in this order:
    ///
    /// 1. `$SHSHELF_WORKSPACE`
    /// 2. `<parent of project root>/shshelf-workspace`
    /// 3. `$HOME/shshelf-workspace`
    ///
    /// Resolution does not touch the filesystem; call [`Workspace::init`] to
    /// create the directory tree.
    pub fn resolve() -> Self {
        if let Some(p) = std::env::var_os(WORKSPACE_ENV) {
            return Self {
                root: PathBuf::from(p),
            };
        }
        let project = Guard::detect_project_root();
        if let Some(parent) = project.parent() {
            return Self {
                root: parent.join(DEFAULT_DIR_NAME),
            };
        }
        Self {
            root: crate::model::user_home().join(DEFAULT_DIR_NAME),
        }
    }

    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Create the workspace tree. Idempotent.
    pub fn init(&self) -> anyhow::Result<()> {
        let guard = self.guard();
        for dir in [
            self.store_dir(),
            self.scripts_dir(),
            self.compose_dir(),
            self.trash_dir(),
            self.backups_dir(),
            self.logs_dir(),
            self.plugins_dir(),
        ] {
            guard
                .create_dir(&dir)
                .map_err(|d| anyhow::anyhow!("创建工作空间失败: {d}"))?;
        }
        Ok(())
    }

    /// A guard that permits writes anywhere in the workspace *and* in the
    /// project, because `scripts/` is still created under the project during the
    /// migration (Sprint 04 moves it into the workspace).
    pub fn guard(&self) -> Guard {
        Guard::multi([self.root.clone(), Guard::detect_project_root()])
    }

    pub fn store_dir(&self) -> PathBuf {
        self.root.join("store")
    }

    pub fn assets_file(&self) -> PathBuf {
        self.store_dir().join("assets.json")
    }

    /// Lightweight metadata index rebuilt automatically on every save.
    pub fn index_file(&self) -> PathBuf {
        self.store_dir().join("index.json")
    }

    /// The generated shell snippet the user can `source`.
    pub fn env_sh_file(&self) -> PathBuf {
        self.root.join("env.sh")
    }

    /// Fish-compatible environment snippet (`source env.fish`).
    pub fn env_fish_file(&self) -> PathBuf {
        self.root.join("env.fish")
    }

    /// The generated shell alias file the user can `source`.
    pub fn aliases_sh_file(&self) -> PathBuf {
        self.root.join("aliases.sh")
    }

    /// Fish-compatible alias file (`source aliases.fish`).
    pub fn aliases_fish_file(&self) -> PathBuf {
        self.root.join("aliases.fish")
    }

    /// Unified bash/zsh loader (`source init.sh`).
    pub fn init_sh_file(&self) -> PathBuf {
        self.root.join("init.sh")
    }

    /// Unified Fish loader (`source init.fish`).
    pub fn init_fish_file(&self) -> PathBuf {
        self.root.join("init.fish")
    }

    /// Directory for executable plugins (`shshelf-*`).
    pub fn plugins_dir(&self) -> PathBuf {
        self.root.join("plugins")
    }

    /// The link farm: one extension-less symlink per script, added to PATH.
    pub fn bin_dir(&self) -> PathBuf {
        self.root.join("bin")
    }

    pub fn history_file(&self) -> PathBuf {
        self.store_dir().join("history.json")
    }

    pub fn scripts_dir(&self) -> PathBuf {
        self.root.join("assets/scripts")
    }

    pub fn compose_dir(&self) -> PathBuf {
        self.root.join("assets/compose")
    }

    pub fn trash_dir(&self) -> PathBuf {
        self.root.join("trash")
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.root.join("backups")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.root.join("logs")
    }

    /// Human-readable location for status messages.
    pub fn display(&self) -> String {
        self.root.display().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deletes the workspace on drop; never touches a real workspace.
    struct TempWorkspace(Workspace);

    impl TempWorkspace {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("shshelf-ws-{name}"));
            let _ = std::fs::remove_dir_all(&root);
            let ws = Workspace::at(root);
            ws.init().unwrap();
            Self(ws)
        }
    }

    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0.root);
        }
    }

    #[test]
    fn init_creates_the_tree() {
        let ws = TempWorkspace::new("tree");
        for p in [
            ws.0.store_dir(),
            ws.0.scripts_dir(),
            ws.0.compose_dir(),
            ws.0.trash_dir(),
            ws.0.backups_dir(),
            ws.0.logs_dir(),
        ] {
            assert!(p.is_dir(), "{} missing", p.display());
        }
    }

    #[test]
    fn init_is_idempotent() {
        let ws = TempWorkspace::new("idem");
        ws.0.init().unwrap();
        ws.0.init().unwrap();
    }

    #[test]
    fn guard_allows_workspace_and_project() {
        let ws = TempWorkspace::new("guard");
        let g = ws.0.guard();
        assert!(g.allows(&ws.0.assets_file()));
        assert!(g.allows(&ws.0.trash_dir().join("x/file.sh")));
        assert!(g.allows(&Guard::detect_project_root().join("scripts/new.sh")));
        assert!(!g.allows(Path::new("/etc/passwd")));
    }

    #[test]
    fn env_var_overrides_location() {
        // Not using the shared env mutator: reads the variable directly.
        let saved = std::env::var_os(WORKSPACE_ENV);
        // SAFETY: this test does not spawn threads that read the variable.
        unsafe { std::env::set_var(WORKSPACE_ENV, "/tmp/shshelf-ws-override") };
        assert_eq!(
            Workspace::resolve().root(),
            Path::new("/tmp/shshelf-ws-override")
        );
        match saved {
            Some(v) => unsafe { std::env::set_var(WORKSPACE_ENV, v) },
            None => unsafe { std::env::remove_var(WORKSPACE_ENV) },
        }
    }
}
