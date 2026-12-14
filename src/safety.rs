//! Safety boundary.
//!
//! Everything shshelf writes must live inside the project directory. Files outside
//! it (shell rc files, ~/.config, anything else) are read-only inputs. This is
//! enforced here rather than by convention, so a future code path cannot
//! accidentally edit the user's environment.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Guard {
    /// The only directory tree writes are allowed under.
    root: PathBuf,
}

#[derive(Debug)]
pub struct Denied {
    pub path: PathBuf,
    pub reason: &'static str,
}

impl std::fmt::Display for Denied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "拒绝写入 {}: {}。shshelf 只修改项目目录内的文件。",
            self.path.display(),
            self.reason
        )
    }
}

impl std::error::Error for Denied {}

impl Guard {
    pub fn new(root: PathBuf) -> Self {
        let root = std::fs::canonicalize(&root).unwrap_or(root);
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolve the project root from the executable location, falling back to
    /// the current directory.
    pub fn detect_project_root() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|exe| {
                let mut p = exe.as_path();
                while let Some(parent) = p.parent() {
                    if parent.join("Cargo.toml").is_file() {
                        return Some(parent.to_path_buf());
                    }
                    p = parent;
                }
                None
            })
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    /// True if `path` lies inside the project root after resolution.
    pub fn allows(&self, path: &Path) -> bool {
        let resolved = self.resolve(path);
        resolved.starts_with(&self.root)
    }

    /// Resolve symlinks in the parent chain so `..` and links cannot escape.
    ///
    /// A relative path is first anchored at the current directory and
    /// lexically normalized, because `canonicalize` alone cannot resolve `..`
    /// when the intermediate directories do not exist.
    fn resolve(&self, path: &Path) -> PathBuf {
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        };
        let normalized = lexical_normalize(&absolute);
        let parent = normalized.parent().unwrap_or(&normalized);
        let file = normalized.file_name().map(|f| f.to_owned());

        // Canonicalize the deepest existing ancestor to resolve real symlinks.
        let mut cur = parent.to_path_buf();
        let mut tail = Vec::new();
        while !cur.exists() {
            if let Some(name) = cur.file_name() {
                tail.push(name.to_owned());
            }
            match cur.parent() {
                Some(p) => cur = p.to_path_buf(),
                None => break,
            }
        }
        let mut out = std::fs::canonicalize(&cur).unwrap_or(cur);
        for part in tail.into_iter().rev() {
            out.push(part);
        }
        if let Some(f) = file {
            out.push(f);
        }
        // Final lexical pass catches any `..` introduced by the join above.
        lexical_normalize(&out)
    }

    pub fn write(&self, path: &Path, contents: &[u8]) -> Result<(), Denied> {
        if !self.allows(path) {
            return Err(Denied {
                path: path.to_path_buf(),
                reason: "路径在项目目录之外",
            });
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|_| Denied {
                path: path.to_path_buf(),
                reason: "无法创建父目录",
            })?;
        }
        std::fs::write(path, contents).map_err(|_| Denied {
            path: path.to_path_buf(),
            reason: "写入失败",
        })
    }

    pub fn set_executable(&self, path: &Path) -> Result<(), Denied> {
        if !self.allows(path) {
            return Err(Denied {
                path: path.to_path_buf(),
                reason: "路径在项目目录之外",
            });
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let meta = std::fs::metadata(path).map_err(|_| Denied {
                path: path.to_path_buf(),
                reason: "无法读取文件权限",
            })?;
            let mut perms = meta.permissions();
            perms.set_mode(perms.mode() | 0o755);
            std::fs::set_permissions(path, perms).map_err(|_| Denied {
                path: path.to_path_buf(),
                reason: "无法设置可执行权限",
            })?;
        }
        Ok(())
    }

    /// Create a directory tree inside the project.
    pub fn create_dir(&self, path: &Path) -> Result<(), Denied> {
        if !self.allows(path) {
            return Err(Denied {
                path: path.to_path_buf(),
                reason: "路径在项目目录之外",
            });
        }
        std::fs::create_dir_all(path).map_err(|_| Denied {
            path: path.to_path_buf(),
            reason: "无法创建目录",
        })
    }

    /// Remove a file or symlink we created. Both the link and its target
    /// directory must be inside the project.
    pub fn remove(&self, path: &Path) -> Result<(), Denied> {
        if !self.allows(path) {
            return Err(Denied {
                path: path.to_path_buf(),
                reason: "路径在项目目录之外",
            });
        }
        // `remove_file` on a symlink removes the link, never the target, but
        // check the target too so a link pointing outside is refused outright.
        if let Ok(target) = std::fs::read_link(path) {
            let resolved = path.parent().map(|p| p.join(&target)).unwrap_or(target);
            if !self.allows(&resolved) {
                return Err(Denied {
                    path: path.to_path_buf(),
                    reason: "软链指向项目目录之外",
                });
            }
        }
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(Denied {
                path: path.to_path_buf(),
                reason: "删除失败",
            }),
        }
    }

    /// Create (or replace) a symlink inside the project.
    ///
    /// `target` may be relative to the link's directory; it is resolved that
    /// way before the boundary check, so a `../scripts/x.sh` target is allowed
    /// as long as it lands inside the project.
    pub fn symlink(&self, link: &Path, target: &Path) -> Result<(), Denied> {
        if !self.allows(link) {
            return Err(Denied {
                path: link.to_path_buf(),
                reason: "链接位置在项目目录之外",
            });
        }
        // Resolve a relative target against the link's parent before checking.
        let resolved_target = if target.is_absolute() {
            target.to_path_buf()
        } else {
            link.parent()
                .map(|p| p.join(target))
                .unwrap_or_else(|| target.to_path_buf())
        };
        if !self.allows(&resolved_target) {
            return Err(Denied {
                path: resolved_target.clone(),
                reason: "链接目标在项目目录之外",
            });
        }
        if let Some(parent) = link.parent() {
            std::fs::create_dir_all(parent).map_err(|_| Denied {
                path: link.to_path_buf(),
                reason: "无法创建父目录",
            })?;
        }
        // Replace an existing link only if it is a file/link, never a real directory.
        if let Ok(meta) = std::fs::symlink_metadata(link) {
            if meta.is_dir() && !meta.file_type().is_symlink() {
                return Err(Denied {
                    path: link.to_path_buf(),
                    reason: "目标位置是一个目录",
                });
            }
            self.remove(link)?;
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link).map_err(|_| Denied {
                path: link.to_path_buf(),
                reason: "无法创建软链",
            })
        }
        #[cfg(not(unix))]
        {
            let _ = (link, target);
            Err(Denied {
                path: link.to_path_buf(),
                reason: "当前平台不支持软链",
            })
        }
    }
}

/// Resolve `.` and `..` lexically, without touching the filesystem.
///
/// The result is still absolute when the input is; this only removes redundant
/// components so a `../..` chain cannot sneak past a `starts_with` check.
fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out: Vec<std::path::Component> = Vec::new();
    for comp in path.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                // Pop a normal component; never pop above the root/prefix.
                match out.last() {
                    Some(std::path::Component::Normal(_)) => {
                        out.pop();
                    }
                    Some(std::path::Component::RootDir) | Some(std::path::Component::Prefix(_)) => {
                    }
                    _ => out.push(comp),
                }
            }
            other => out.push(other),
        }
    }
    out.iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A temp directory that deletes itself on drop, so running the suite does
    /// not leave `shshelf-*` directories behind in /tmp.
    struct TempRoot(PathBuf);

    impl TempRoot {
        fn new(name: &str) -> Self {
            let p = std::env::temp_dir().join(format!("shshelf-guard-{name}"));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(std::fs::canonicalize(&p).unwrap())
        }
    }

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
        TempRoot::new(name)
    }

    #[test]
    fn allows_inside_root() {
        let root = tmp_root("inside");
        let g = Guard::new(root.clone());
        assert!(g.allows(&root.join(".shshelf/store.json")));
        assert!(g.allows(&root.join("scripts/a.sh")));
    }

    #[test]
    fn denies_outside_root() {
        let root = tmp_root("outside");
        let g = Guard::new(root.to_path_buf());
        assert!(!g.allows(Path::new("/home/someone/.zshrc")));
        assert!(!g.allows(Path::new("/etc/passwd")));
    }

    #[test]
    fn denies_dotdot_escape() {
        let root = tmp_root("dotdot");
        let g = Guard::new(root.clone());
        let escape = root.join("..").join("elsewhere.txt");
        assert!(!g.allows(&escape));
    }

    #[test]
    fn write_outside_is_rejected() {
        let root = tmp_root("write");
        let g = Guard::new(root.to_path_buf());
        let err = g.write(Path::new("/tmp/shshelf-should-not-exist"), b"x");
        assert!(err.is_err());
        assert!(!Path::new("/tmp/shshelf-should-not-exist").exists());
    }

    #[test]
    fn symlink_target_outside_is_denied() {
        let root = tmp_root("symlink-out");
        let g = Guard::new(root.clone());
        let link = root.join(".shshelf/bin/evil");
        let err = g.symlink(&link, Path::new("/etc/passwd"));
        assert!(err.is_err());
        assert!(!link.exists());
    }

    #[test]
    fn symlink_relative_escape_is_denied() {
        let root = tmp_root("symlink-rel");
        let g = Guard::new(root.clone());
        let link = root.join(".shshelf/bin/escape");
        // ../../../etc/passwd from .shshelf/bin lands outside the project.
        let err = g.symlink(&link, Path::new("../../../etc/passwd"));
        assert!(err.is_err());
        assert!(!link.exists());
    }

    #[test]
    fn symlink_inside_is_allowed() {
        let root = tmp_root("symlink-in");
        let g = Guard::new(root.clone());
        std::fs::create_dir_all(root.join("scripts")).unwrap();
        std::fs::write(root.join("scripts/a.sh"), "#!/bin/sh\n").unwrap();
        let link = root.join(".shshelf/bin/a");
        g.symlink(&link, Path::new("../../scripts/a.sh")).unwrap();
        assert!(link.exists());
    }

    #[test]
    fn write_inside_works() {
        let root = tmp_root("writein");
        let g = Guard::new(root.clone());
        let target = root.join(".shshelf/store.json");
        g.write(&target, b"{\"ok\":true}").unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "{\"ok\":true}");
    }
}
