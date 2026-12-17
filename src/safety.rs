//! Safety boundary.
//!
//! shshelf writes only inside directories it owns: the workspace root (state,
//! generated shell files, trash) and the project root (scripts the user asked it
//! to create). Everything else (shell rc files, system directories) is a
//! read-only input. This is enforced here rather than by convention, so a future
//! code path cannot accidentally edit the user's environment.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Guard {
    /// The only directory trees writes are allowed under. The first entry is the
    /// primary root (the workspace); `root()` reports it.
    roots: Vec<PathBuf>,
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
            "拒绝写入 {}: {}。shshelf 只修改工作空间和项目目录内的文件。",
            self.path.display(),
            self.reason
        )
    }
}

impl std::error::Error for Denied {}

impl Guard {
    /// A guard that permits writes only under one root.
    #[allow(dead_code)]
    pub fn new(root: PathBuf) -> Self {
        Self::multi([root])
    }

    /// A guard that permits writes under any of `roots`.
    ///
    /// Every root is canonicalized up front; a root that does not exist yet is
    /// kept as given and re-resolved on each check, so a workspace can be
    /// created through the same guard that protects it.
    pub fn multi<I, P>(roots: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: Into<PathBuf>,
    {
        let roots: Vec<PathBuf> = roots
            .into_iter()
            .map(|r| {
                let p: PathBuf = r.into();
                std::fs::canonicalize(&p).unwrap_or(p)
            })
            .collect();
        Self { roots }
    }

    /// The primary root.
    pub fn root(&self) -> &Path {
        &self.roots[0]
    }

    #[allow(dead_code)]
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    /// True when this guard permits more than the primary root. Lets callers
    /// report where an asset must live without knowing the root list.
    #[allow(dead_code)]
    pub fn is_multi_root(&self) -> bool {
        self.roots.len() > 1
    }

    /// Resolve the project root from the executable location, falling back to
    /// the current directory. Used only to locate the project's own `scripts/`
    /// tree and to find pre-workspace state for migration.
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

    /// True if `path` lies inside any permitted root after resolution.
    pub fn allows(&self, path: &Path) -> bool {
        let Some(resolved) = self.resolve(path) else {
            return false;
        };
        self.roots
            .iter()
            .any(|root| self.resolve(root).is_some_and(|r| resolved.starts_with(&r)))
    }

    /// Resolve symlinks in both the parent chain and the final path component
    /// so `..` and symlinks (including dangling ones) cannot escape.
    ///
    /// A relative path is first anchored at the current directory and
    /// lexically normalized, because `canonicalize` alone cannot resolve `..`
    /// when the intermediate directories do not exist.
    fn resolve(&self, path: &Path) -> Option<PathBuf> {
        self.resolve_inner(path, 0)
    }

    fn resolve_inner(&self, path: &Path, depth: u8) -> Option<PathBuf> {
        // Cap symlink recursion so cyclic links fail closed instead of looping.
        const MAX_SYMLINK_DEPTH: u8 = 32;
        if depth > MAX_SYMLINK_DEPTH {
            return None;
        }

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
        let out = lexical_normalize(&out);

        // If the leaf itself is a symlink, follow it so writes/chmod cannot
        // punch through a workspace link to an outside target (even if dangling).
        if let Ok(meta) = std::fs::symlink_metadata(&out) {
            if meta.file_type().is_symlink() {
                if let Ok(canon) = std::fs::canonicalize(&out) {
                    return Some(canon);
                }
                let target = std::fs::read_link(&out).ok()?;
                let next = if target.is_absolute() {
                    target
                } else {
                    out.parent().map(|p| p.join(&target)).unwrap_or(target)
                };
                return self.resolve_inner(&next, depth + 1);
            }
        }

        Some(out)
    }

    /// Anchor `path` to one of the permitted roots after resolution, returning
    /// `(resolved_root, relative_normal_components)`.
    #[cfg(unix)]
    fn anchor(&self, path: &Path) -> Result<(PathBuf, Vec<std::ffi::OsString>), Denied> {
        let Some(resolved) = self.resolve(path) else {
            return Err(Denied {
                path: path.to_path_buf(),
                reason: "路径无法安全解析",
            });
        };
        for root in &self.roots {
            if let Some(resolved_root) = self.resolve(root) {
                if let Ok(rel) = resolved.strip_prefix(&resolved_root) {
                    let mut parts = Vec::new();
                    for comp in rel.components() {
                        match comp {
                            std::path::Component::Normal(p) => parts.push(p.to_os_string()),
                            std::path::Component::CurDir => {}
                            _ => {
                                return Err(Denied {
                                    path: path.to_path_buf(),
                                    reason: "路径包含非法组件",
                                });
                            }
                        }
                    }
                    return Ok((resolved_root, parts));
                }
            }
        }
        Err(Denied {
            path: path.to_path_buf(),
            reason: "路径在工作空间之外",
        })
    }

    pub fn write(&self, path: &Path, contents: &[u8]) -> Result<(), Denied> {
        #[cfg(unix)]
        {
            let (root, parts) = self.anchor(path)?;
            unix_ops::write_file(&root, &parts, contents).map_err(|reason| Denied {
                path: path.to_path_buf(),
                reason,
            })
        }
        #[cfg(not(unix))]
        {
            // Non-Unix fallback: lacks POSIX `openat(O_NOFOLLOW)` directory fd
            // anchoring; relies on pre-check `allows(path)`.
            if !self.allows(path) {
                return Err(Denied {
                    path: path.to_path_buf(),
                    reason: "路径在工作空间之外",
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
    }

    /// Write via a sibling temporary file and `rename`, so a crash mid-write can
    /// never leave a truncated file behind. The temporary file is created next to
    /// the target, which keeps the rename atomic (same filesystem).
    #[allow(dead_code)]
    pub fn write_atomic(&self, path: &Path, contents: &[u8]) -> Result<(), Denied> {
        self.write_atomic_inner(path, contents, false)
    }

    /// Atomically write a file with owner-only permissions (`0600` on Unix)
    /// from creation, avoiding any window where sensitive data is world-readable.
    pub fn write_atomic_private(&self, path: &Path, contents: &[u8]) -> Result<(), Denied> {
        self.write_atomic_inner(path, contents, true)
    }

    fn write_atomic_inner(
        &self,
        path: &Path,
        contents: &[u8],
        private: bool,
    ) -> Result<(), Denied> {
        #[cfg(unix)]
        {
            let (root, parts) = self.anchor(path)?;
            unix_ops::write_atomic(&root, &parts, contents, private).map_err(|reason| Denied {
                path: path.to_path_buf(),
                reason,
            })
        }
        #[cfg(not(unix))]
        {
            if !self.allows(path) {
                return Err(Denied {
                    path: path.to_path_buf(),
                    reason: "路径在工作空间之外",
                });
            }
            let parent = path.parent().unwrap_or(Path::new("."));
            if let Err(_e) = std::fs::create_dir_all(parent) {
                return Err(Denied {
                    path: path.to_path_buf(),
                    reason: "无法创建父目录",
                });
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "store".to_string());
            static TMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let seq = TMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let tmp = parent.join(format!(".{name}.tmp-{}-{seq}", std::process::id()));

            let _ = private;
            let result = (|| -> std::io::Result<()> {
                use std::io::Write;
                let mut f = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&tmp)?;
                f.write_all(contents)?;
                f.sync_all()?;
                std::fs::rename(&tmp, path)
            })();
            if result.is_err() {
                let _ = std::fs::remove_file(&tmp);
                return Err(Denied {
                    path: path.to_path_buf(),
                    reason: "原子写入失败",
                });
            }
            Ok(())
        }
    }

    /// Add owner execute permission (`u+x`, `0o100`) without widening group or
    /// other read/write/execute bits. No-op when owner execute is already set.
    pub fn set_executable(&self, path: &Path) -> Result<(), Denied> {
        #[cfg(unix)]
        {
            let (root, parts) = self.anchor(path)?;
            unix_ops::set_executable(&root, &parts).map_err(|reason| Denied {
                path: path.to_path_buf(),
                reason,
            })
        }
        #[cfg(not(unix))]
        {
            if !self.allows(path) {
                return Err(Denied {
                    path: path.to_path_buf(),
                    reason: "路径在工作空间之外",
                });
            }
            Ok(())
        }
    }

    /// Create a directory tree inside the project.
    pub fn create_dir(&self, path: &Path) -> Result<(), Denied> {
        #[cfg(unix)]
        {
            let (root, parts) = self.anchor(path)?;
            unix_ops::create_dir(&root, &parts).map_err(|reason| Denied {
                path: path.to_path_buf(),
                reason,
            })
        }
        #[cfg(not(unix))]
        {
            if !self.allows(path) {
                return Err(Denied {
                    path: path.to_path_buf(),
                    reason: "路径在工作空间之外",
                });
            }
            std::fs::create_dir_all(path).map_err(|_| Denied {
                path: path.to_path_buf(),
                reason: "无法创建目录",
            })
        }
    }

    /// Remove a file or symlink we created. Both the link and its target
    /// directory must be inside the project.
    pub fn remove(&self, path: &Path) -> Result<(), Denied> {
        if !self.allows(path) {
            return Err(Denied {
                path: path.to_path_buf(),
                reason: "路径在工作空间之外",
            });
        }
        // Check symlink target too so a link pointing outside is refused outright.
        if let Ok(target) = std::fs::read_link(path) {
            let resolved = path.parent().map(|p| p.join(&target)).unwrap_or(target);
            if !self.allows(&resolved) {
                return Err(Denied {
                    path: path.to_path_buf(),
                    reason: "软链指向工作空间之外",
                });
            }
        }
        #[cfg(unix)]
        {
            // Anchor the link location itself (without following the leaf) so
            // `unlinkat` removes the link entry inside the permitted directory.
            let parent = path.parent().unwrap_or(Path::new("."));
            let Some(leaf) = path.file_name() else {
                return Err(Denied {
                    path: path.to_path_buf(),
                    reason: "路径无效",
                });
            };
            let (root, mut parts) = self.anchor(parent)?;
            parts.push(leaf.to_os_string());
            unix_ops::remove_entry(&root, &parts).map_err(|reason| Denied {
                path: path.to_path_buf(),
                reason,
            })
        }
        #[cfg(not(unix))]
        {
            match std::fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(_) => Err(Denied {
                    path: path.to_path_buf(),
                    reason: "删除失败",
                }),
            }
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
                reason: "链接位置在工作空间之外",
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
                reason: "链接目标在工作空间之外",
            });
        }
        #[cfg(unix)]
        {
            let parent = link.parent().unwrap_or(Path::new("."));
            let Some(leaf) = link.file_name() else {
                return Err(Denied {
                    path: link.to_path_buf(),
                    reason: "链接路径无效",
                });
            };
            let (root, mut parts) = self.anchor(parent)?;
            parts.push(leaf.to_os_string());
            unix_ops::create_symlink(&root, &parts, target).map_err(|reason| Denied {
                path: link.to_path_buf(),
                reason,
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

    /// Move a file between two permitted locations (trash, restore).
    ///
    /// Both ends are checked: moving a file *into* the workspace from outside
    /// would still let a caller pull arbitrary files in, and moving *out* would
    /// let it write anywhere.
    pub fn rename(&self, from: &Path, to: &Path) -> Result<(), Denied> {
        #[cfg(unix)]
        {
            let (src_root, src_parts) = self.anchor(from)?;
            let (dst_root, dst_parts) = self.anchor(to)?;
            unix_ops::rename_entry(&src_root, &src_parts, &dst_root, &dst_parts).map_err(|reason| {
                Denied {
                    path: to.to_path_buf(),
                    reason,
                }
            })
        }
        #[cfg(not(unix))]
        {
            for p in [from, to] {
                if !self.allows(p) {
                    return Err(Denied {
                        path: p.to_path_buf(),
                        reason: "路径在工作空间之外",
                    });
                }
            }
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(|_| Denied {
                    path: to.to_path_buf(),
                    reason: "无法创建父目录",
                })?;
            }
            std::fs::rename(from, to).map_err(|_| Denied {
                path: to.to_path_buf(),
                reason: "移动失败",
            })
        }
    }

    /// Copy a file between two permitted locations.
    pub fn copy(&self, from: &Path, to: &Path) -> Result<(), Denied> {
        #[cfg(unix)]
        {
            let (src_root, src_parts) = self.anchor(from)?;
            let (dst_root, dst_parts) = self.anchor(to)?;
            unix_ops::copy_file(&src_root, &src_parts, &dst_root, &dst_parts).map_err(|reason| {
                Denied {
                    path: to.to_path_buf(),
                    reason,
                }
            })
        }
        #[cfg(not(unix))]
        {
            for p in [from, to] {
                if !self.allows(p) {
                    return Err(Denied {
                        path: p.to_path_buf(),
                        reason: "路径在工作空间之外",
                    });
                }
            }
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(|_| Denied {
                    path: to.to_path_buf(),
                    reason: "无法创建父目录",
                })?;
            }
            std::fs::copy(from, to).map(|_| ()).map_err(|_| Denied {
                path: to.to_path_buf(),
                reason: "复制失败",
            })
        }
    }

    /// Remove a whole directory tree. Used to purge a trash entry.
    pub fn remove_tree(&self, path: &Path) -> Result<(), Denied> {
        if !self.allows(path) {
            return Err(Denied {
                path: path.to_path_buf(),
                reason: "路径在工作空间之外",
            });
        }
        #[cfg(unix)]
        {
            let (root, parts) = self.anchor(path)?;
            unix_ops::remove_tree(&root, &parts).map_err(|reason| Denied {
                path: path.to_path_buf(),
                reason,
            })
        }
        #[cfg(not(unix))]
        {
            if path.is_symlink() || path.is_file() {
                return self.remove(path);
            }
            match std::fs::remove_dir_all(path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(_) => Err(Denied {
                    path: path.to_path_buf(),
                    reason: "删除目录失败",
                }),
            }
        }
    }
}

/// Directory-fd-anchored filesystem operations for Unix (Linux & macOS).
///
/// Every operation opens the authorized root directory as a real file
/// descriptor and walks each intermediate component with
/// `openat(..., O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)`. Final operations use
/// `*at` syscalls (`openat(O_NOFOLLOW)`, `fchmod`, `unlinkat`, `renameat`,
/// `mkdirat`, `symlinkat`) on the resolved parent directory fd, eliminating
/// check-then-use path-swap TOCTOU races.
#[cfg(unix)]
mod unix_ops {
    use std::ffi::{CStr, CString, OsStr, OsString};
    use std::io::Write;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::io::{AsRawFd, FromRawFd, OwnedFd};
    use std::path::Path;

    fn to_cstring(s: &OsStr) -> Result<CString, &'static str> {
        CString::new(s.as_bytes()).map_err(|_| "路径包含空字节")
    }

    fn open_root(root: &Path, create_if_missing: bool) -> Result<OwnedFd, &'static str> {
        if create_if_missing && !root.exists() {
            std::fs::create_dir_all(root).map_err(|_| "无法创建工作空间根目录")?;
        }
        let c_root = to_cstring(root.as_os_str())?;
        // SAFETY: `c_root` is a valid NUL-terminated path.
        let fd = unsafe {
            libc::open(
                c_root.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err("无法打开授权根目录");
        }
        // SAFETY: `fd >= 0` is a newly opened descriptor owned by us.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    /// Walk `components` starting from `root_fd`, refusing any symlink
    /// component (`O_NOFOLLOW | O_DIRECTORY`).
    fn walk_dir(
        mut cur: OwnedFd,
        components: &[OsString],
        create_missing: bool,
    ) -> Result<OwnedFd, &'static str> {
        for comp in components {
            let c_name = to_cstring(comp)?;
            let mut fd = unsafe {
                libc::openat(
                    cur.as_raw_fd(),
                    c_name.as_ptr(),
                    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                )
            };
            if fd < 0 && create_missing {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::ENOENT) {
                    let mk = unsafe { libc::mkdirat(cur.as_raw_fd(), c_name.as_ptr(), 0o755) };
                    if mk == 0
                        || std::io::Error::last_os_error().raw_os_error() == Some(libc::EEXIST)
                    {
                        fd = unsafe {
                            libc::openat(
                                cur.as_raw_fd(),
                                c_name.as_ptr(),
                                libc::O_RDONLY
                                    | libc::O_DIRECTORY
                                    | libc::O_NOFOLLOW
                                    | libc::O_CLOEXEC,
                            )
                        };
                    }
                }
            }
            if fd < 0 {
                return Err("路径包含非法符号链接或目录不可访问");
            }
            cur = unsafe { OwnedFd::from_raw_fd(fd) };
        }
        Ok(cur)
    }

    fn open_parent(
        root: &Path,
        parts: &[OsString],
        create_parents: bool,
    ) -> Result<(OwnedFd, CString), &'static str> {
        let Some((leaf, parents)) = parts.split_last() else {
            return Err("不能直接对根目录执行该操作");
        };
        let root_fd = open_root(root, create_parents)?;
        let parent_fd = walk_dir(root_fd, parents, create_parents)?;
        let c_leaf = to_cstring(leaf)?;
        Ok((parent_fd, c_leaf))
    }

    pub fn create_dir(root: &Path, parts: &[OsString]) -> Result<(), &'static str> {
        let root_fd = open_root(root, true)?;
        let _ = walk_dir(root_fd, parts, true)?;
        Ok(())
    }

    pub fn write_file(
        root: &Path,
        parts: &[OsString],
        contents: &[u8],
    ) -> Result<(), &'static str> {
        let (parent_fd, c_leaf) = open_parent(root, parts, true)?;
        let fd = unsafe {
            libc::openat(
                parent_fd.as_raw_fd(),
                c_leaf.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                0o644 as libc::c_uint,
            )
        };
        if fd < 0 {
            return Err("写入失败（拒绝跟随符号链接）");
        }
        // SAFETY: `fd >= 0` is uniquely owned here.
        let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
        file.write_all(contents).map_err(|_| "写入失败")
    }

    pub fn write_atomic(
        root: &Path,
        parts: &[OsString],
        contents: &[u8],
        private: bool,
    ) -> Result<(), &'static str> {
        let (parent_fd, c_leaf) = open_parent(root, parts, true)?;
        let leaf_str = c_leaf.to_string_lossy();
        static TMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = TMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp_name = format!(".{leaf_str}.tmp-{}-{seq}", std::process::id());
        let c_tmp = CString::new(tmp_name).map_err(|_| "临时文件名无效")?;

        let mode: libc::mode_t = if private { 0o600 } else { 0o644 };
        let fd = unsafe {
            libc::openat(
                parent_fd.as_raw_fd(),
                c_tmp.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                mode as libc::c_uint,
            )
        };
        if fd < 0 {
            return Err("原子写入创建临时文件失败");
        }
        let mut file = unsafe { std::fs::File::from_raw_fd(fd) };

        let ok = (|| -> std::io::Result<()> {
            if private {
                let rc = unsafe { libc::fchmod(file.as_raw_fd(), 0o600) };
                if rc != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            file.write_all(contents)?;
            file.sync_all()?;
            Ok(())
        })();

        drop(file);
        if ok.is_err() {
            unsafe { libc::unlinkat(parent_fd.as_raw_fd(), c_tmp.as_ptr(), 0) };
            return Err("原子写入失败");
        }

        let rc = unsafe {
            libc::renameat(
                parent_fd.as_raw_fd(),
                c_tmp.as_ptr(),
                parent_fd.as_raw_fd(),
                c_leaf.as_ptr(),
            )
        };
        if rc != 0 {
            unsafe { libc::unlinkat(parent_fd.as_raw_fd(), c_tmp.as_ptr(), 0) };
            return Err("原子替换失败");
        }
        Ok(())
    }

    pub fn set_executable(root: &Path, parts: &[OsString]) -> Result<(), &'static str> {
        let (parent_fd, c_leaf) = open_parent(root, parts, false)?;
        let fd = unsafe {
            libc::openat(
                parent_fd.as_raw_fd(),
                c_leaf.as_ptr(),
                libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err("无法打开目标文件（拒绝跟随符号链接）");
        }
        let owned = unsafe { OwnedFd::from_raw_fd(fd) };

        let mut stat: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(owned.as_raw_fd(), &mut stat) } != 0 {
            return Err("无法读取文件权限");
        }
        if (stat.st_mode & libc::S_IFMT) != libc::S_IFREG {
            return Err("只能对普通文件设置可执行权限");
        }
        let current = stat.st_mode & 0o7777;
        let desired = current | 0o100;
        if desired == current {
            return Ok(());
        }
        if unsafe { libc::fchmod(owned.as_raw_fd(), desired) } != 0 {
            return Err("无法设置可执行权限");
        }
        Ok(())
    }

    pub fn remove_entry(root: &Path, parts: &[OsString]) -> Result<(), &'static str> {
        let (parent_fd, c_leaf) = match open_parent(root, parts, false) {
            Ok(v) => v,
            Err(_) => return Ok(()), // Parent doesn't exist -> nothing to remove.
        };
        let rc = unsafe { libc::unlinkat(parent_fd.as_raw_fd(), c_leaf.as_ptr(), 0) };
        if rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT) {
            Ok(())
        } else {
            Err("删除失败")
        }
    }

    pub fn create_symlink(
        root: &Path,
        parts: &[OsString],
        target: &Path,
    ) -> Result<(), &'static str> {
        let (parent_fd, c_leaf) = open_parent(root, parts, true)?;
        let c_target = to_cstring(target.as_os_str())?;

        let mut stat: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe {
            libc::fstatat(
                parent_fd.as_raw_fd(),
                c_leaf.as_ptr(),
                &mut stat,
                libc::AT_SYMLINK_NOFOLLOW,
            )
        } == 0
        {
            if (stat.st_mode & libc::S_IFMT) == libc::S_IFDIR {
                return Err("目标位置是一个目录");
            }
            let _ = unsafe { libc::unlinkat(parent_fd.as_raw_fd(), c_leaf.as_ptr(), 0) };
        }

        if unsafe { libc::symlinkat(c_target.as_ptr(), parent_fd.as_raw_fd(), c_leaf.as_ptr()) }
            != 0
        {
            return Err("无法创建软链");
        }
        Ok(())
    }

    pub fn rename_entry(
        src_root: &Path,
        src_parts: &[OsString],
        dst_root: &Path,
        dst_parts: &[OsString],
    ) -> Result<(), &'static str> {
        let (src_dir, src_leaf) = open_parent(src_root, src_parts, false)?;
        let (dst_dir, dst_leaf) = open_parent(dst_root, dst_parts, true)?;
        let rc = unsafe {
            libc::renameat(
                src_dir.as_raw_fd(),
                src_leaf.as_ptr(),
                dst_dir.as_raw_fd(),
                dst_leaf.as_ptr(),
            )
        };
        if rc != 0 {
            return Err("移动失败");
        }
        Ok(())
    }

    pub fn copy_file(
        src_root: &Path,
        src_parts: &[OsString],
        dst_root: &Path,
        dst_parts: &[OsString],
    ) -> Result<(), &'static str> {
        let (src_dir, src_leaf) = open_parent(src_root, src_parts, false)?;
        let (dst_dir, dst_leaf) = open_parent(dst_root, dst_parts, true)?;

        let sfd = unsafe {
            libc::openat(
                src_dir.as_raw_fd(),
                src_leaf.as_ptr(),
                libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if sfd < 0 {
            return Err("无法打开源文件");
        }
        let mut src_file = unsafe { std::fs::File::from_raw_fd(sfd) };

        let dfd = unsafe {
            libc::openat(
                dst_dir.as_raw_fd(),
                dst_leaf.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                0o644 as libc::c_uint,
            )
        };
        if dfd < 0 {
            return Err("无法创建目标文件");
        }
        let mut dst_file = unsafe { std::fs::File::from_raw_fd(dfd) };
        std::io::copy(&mut src_file, &mut dst_file).map_err(|_| "复制失败")?;
        Ok(())
    }

    pub fn remove_tree(root: &Path, parts: &[OsString]) -> Result<(), &'static str> {
        let (parent_fd, c_leaf) = match open_parent(root, parts, false) {
            Ok(v) => v,
            Err(_) => return Ok(()),
        };
        remove_tree_at(&parent_fd, &c_leaf)
    }

    fn remove_tree_at(parent_fd: &OwnedFd, c_leaf: &CStr) -> Result<(), &'static str> {
        let mut stat: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe {
            libc::fstatat(
                parent_fd.as_raw_fd(),
                c_leaf.as_ptr(),
                &mut stat,
                libc::AT_SYMLINK_NOFOLLOW,
            )
        } != 0
        {
            return if std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT) {
                Ok(())
            } else {
                Err("删除目录失败")
            };
        }

        if (stat.st_mode & libc::S_IFMT) != libc::S_IFDIR {
            let rc = unsafe { libc::unlinkat(parent_fd.as_raw_fd(), c_leaf.as_ptr(), 0) };
            return if rc == 0
                || std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT)
            {
                Ok(())
            } else {
                Err("删除失败")
            };
        }

        let dir_fd = unsafe {
            libc::openat(
                parent_fd.as_raw_fd(),
                c_leaf.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if dir_fd < 0 {
            return Err("删除目录失败");
        }
        // `fdopendir` takes ownership of `dir_fd`, so duplicate one fd for `*at` ops.
        let dup_fd = unsafe { libc::fcntl(dir_fd, libc::F_DUPFD_CLOEXEC, 0) };
        if dup_fd < 0 {
            unsafe { libc::close(dir_fd) };
            return Err("删除目录失败");
        }
        let child_parent = unsafe { OwnedFd::from_raw_fd(dup_fd) };
        let dirp = unsafe { libc::fdopendir(dir_fd) };
        if dirp.is_null() {
            unsafe { libc::close(dir_fd) };
            return Err("删除目录失败");
        }

        let mut names: Vec<CString> = Vec::new();
        loop {
            let ent = unsafe { libc::readdir(dirp) };
            if ent.is_null() {
                break;
            }
            let c_name = unsafe { CStr::from_ptr((*ent).d_name.as_ptr()) };
            let bytes = c_name.to_bytes();
            if bytes == b"." || bytes == b".." {
                continue;
            }
            if let Ok(owned) = CString::new(bytes) {
                names.push(owned);
            }
        }
        unsafe { libc::closedir(dirp) };

        for child in names {
            remove_tree_at(&child_parent, &child)?;
        }
        drop(child_parent);

        let rc =
            unsafe { libc::unlinkat(parent_fd.as_raw_fd(), c_leaf.as_ptr(), libc::AT_REMOVEDIR) };
        if rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT) {
            Ok(())
        } else {
            Err("删除目录失败")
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

    #[test]
    fn multi_root_allows_every_root() {
        let a = tmp_root("multi-a");
        let b = tmp_root("multi-b");
        let g = Guard::multi([a.to_path_buf(), b.to_path_buf()]);
        assert!(g.allows(&a.join("store.json")));
        assert!(g.allows(&b.join("scripts/x.sh")));
        assert_eq!(g.root(), a.as_path());
        assert_eq!(g.roots().len(), 2);
        assert!(!g.allows(Path::new("/etc/passwd")));
    }

    #[test]
    fn multi_root_still_denies_escapes() {
        let a = tmp_root("multi-esc");
        let g = Guard::multi([a.clone(), tmp_root("multi-esc2").to_path_buf()]);
        assert!(!g.allows(&a.join("..").join("elsewhere")));
        let err = g.write(&a.join("..").join("x.txt"), b"x");
        assert!(err.is_err());
    }

    #[test]
    fn atomic_write_replaces_contents_and_leaves_no_temp() {
        let root = tmp_root("atomic");
        let g = Guard::new(root.clone());
        let target = root.join("store.json");
        g.write_atomic(&target, b"one").unwrap();
        g.write_atomic(&target, b"two").unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "two");

        let leftovers: Vec<_> = std::fs::read_dir(root.as_path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "temp files left: {leftovers:?}");
    }

    #[test]
    fn atomic_write_outside_is_denied() {
        let root = tmp_root("atomic-out");
        let g = Guard::new(root.to_path_buf());
        let err = g.write_atomic(Path::new("/tmp/shshelf-atomic-should-not-exist"), b"x");
        assert!(err.is_err());
        assert!(!Path::new("/tmp/shshelf-atomic-should-not-exist").exists());
        assert!(
            g.write_atomic_private(Path::new("/tmp/shshelf-atomic-priv-nope"), b"x")
                .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn atomic_private_write_sets_0600_mode() {
        use std::os::unix::fs::PermissionsExt;
        let root = tmp_root("atomic-priv");
        let g = Guard::new(root.to_path_buf());
        let p = root.join("store/assets.json");
        g.write_atomic_private(&p, b"{}").unwrap();
        let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn set_executable_only_adds_owner_exec_bit_without_widening() {
        use std::os::unix::fs::PermissionsExt;
        let root = tmp_root("chmod-owner");
        let g = Guard::new(root.to_path_buf());

        // 0600 -> 0700 (must NOT become 0755)
        let private_script = root.join("private.sh");
        g.write_atomic_private(&private_script, b"#!/bin/sh\n")
            .unwrap();
        g.set_executable(&private_script).unwrap();
        let m1 = std::fs::metadata(&private_script)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(m1, 0o700);

        // 0640 -> 0740 (group read preserved, other stays 0)
        let group_script = root.join("group.sh");
        g.write(&group_script, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&group_script, std::fs::Permissions::from_mode(0o640)).unwrap();
        g.set_executable(&group_script).unwrap();
        let m2 = std::fs::metadata(&group_script)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(m2, 0o740);

        // Already executable 0700 stays 0700
        g.set_executable(&private_script).unwrap();
        let m3 = std::fs::metadata(&private_script)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(m3, 0o700);

        // Out-of-root path is still rejected
        assert!(g.set_executable(Path::new("/etc/hosts")).is_err());
    }

    #[test]
    fn rename_rejects_a_destination_outside() {
        let root = tmp_root("rename-out");
        let g = Guard::new(root.clone());
        let src = root.join("a.sh");
        std::fs::write(&src, "x").unwrap();
        let err = g.rename(&src, Path::new("/tmp/shshelf-renamed.sh"));
        assert!(err.is_err());
        assert!(src.exists(), "source must be untouched");
    }

    #[test]
    fn rename_and_copy_inside_work() {
        let root = tmp_root("rename-in");
        let g = Guard::new(root.clone());
        let src = root.join("scripts/a.sh");
        std::fs::create_dir_all(src.parent().unwrap()).unwrap();
        std::fs::write(&src, "body").unwrap();

        let moved = root.join("trash/1/a.sh");
        g.rename(&src, &moved).unwrap();
        assert!(!src.exists());
        assert_eq!(std::fs::read_to_string(&moved).unwrap(), "body");

        let copied = root.join("restore/a.sh");
        g.copy(&moved, &copied).unwrap();
        assert_eq!(std::fs::read_to_string(&copied).unwrap(), "body");

        g.remove_tree(&root.join("trash")).unwrap();
        assert!(!root.join("trash").exists());
    }

    #[test]
    fn remove_tree_outside_is_denied() {
        let root = tmp_root("rmtree-out");
        let g = Guard::new(root.to_path_buf());
        let err = g.remove_tree(Path::new("/tmp"));
        assert!(err.is_err());
    }

    #[cfg(unix)]
    #[test]
    fn write_through_external_symlink_is_denied() {
        let root = tmp_root("sym-escape-write");
        let outside = tmp_root("sym-escape-outside");
        let target = outside.join("secret.txt");
        std::fs::write(&target, "original").unwrap();

        let link = root.join("sneaky.txt");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        let g = Guard::new(root.to_path_buf());
        assert!(!g.allows(&link));
        assert!(g.write(&link, b"pwned").is_err());
        assert!(g.write_atomic(&link, b"pwned").is_err());
        assert!(g.set_executable(&link).is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "original");
    }

    #[cfg(unix)]
    #[test]
    fn write_through_dangling_external_symlink_is_denied() {
        let root = tmp_root("sym-dangling-write");
        let outside = tmp_root("sym-dangling-outside");
        let target = outside.join("should-not-be-created.txt");

        let link = root.join("dangling.txt");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        let g = Guard::new(root.to_path_buf());
        assert!(!g.allows(&link));
        assert!(g.write(&link, b"pwned").is_err());
        assert!(!target.exists());
    }

    #[cfg(unix)]
    #[test]
    fn cyclic_symlink_fails_closed() {
        let root = tmp_root("sym-cycle");
        let a = root.join("a");
        let b = root.join("b");
        std::os::unix::fs::symlink(&b, &a).unwrap();
        std::os::unix::fs::symlink(&a, &b).unwrap();

        let g = Guard::new(root.to_path_buf());
        assert!(!g.allows(&a));
        assert!(g.write(&a, b"x").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn allows_uncreated_root_under_symlinked_ancestor() {
        let base = tmp_root("sym-ancestor-base");
        let real_parent = base.join("real");
        std::fs::create_dir_all(&real_parent).unwrap();
        let sym_parent = base.join("alias");
        std::os::unix::fs::symlink(&real_parent, &sym_parent).unwrap();

        // The root itself does not exist yet, and lives under a symlinked
        // ancestor (the same situation as /var -> /private/var on macOS).
        let uncreated_root = sym_parent.join("workspace");
        let g = Guard::new(uncreated_root.clone());
        let child = uncreated_root.join("store");
        assert!(g.allows(&child));
        g.create_dir(&child).unwrap();
        assert!(child.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn intermediate_dir_symlink_escape_is_denied() {
        let root = tmp_root("mid-sym");
        let outside = tmp_root("mid-sym-out");
        let link_dir = root.join("sub");
        std::os::unix::fs::symlink(outside.as_path(), &link_dir).unwrap();

        let g = Guard::new(root.to_path_buf());
        let escaped = link_dir.join("evil.txt");
        assert!(g.write(&escaped, b"pwned").is_err());
        assert!(g.write_atomic_private(&escaped, b"pwned").is_err());
        assert!(!outside.join("evil.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn set_executable_through_symlink_is_denied() {
        use std::os::unix::fs::PermissionsExt;
        let root = tmp_root("chmod-sym");
        let outside = tmp_root("chmod-sym-out");
        let victim = outside.join("victim.txt");
        std::fs::write(&victim, b"secret").unwrap();
        std::fs::set_permissions(&victim, std::fs::Permissions::from_mode(0o600)).unwrap();

        let link = root.join("link.sh");
        std::os::unix::fs::symlink(&victim, &link).unwrap();

        let g = Guard::new(root.to_path_buf());
        assert!(g.set_executable(&link).is_err());
        let mode = std::fs::metadata(&victim).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "outside victim permissions must not change");
    }

    /// Concurrently swap a path inside the root between a real file and a
    /// symlink pointing outside while `Guard` executes writes and chmods.
    /// The external victim file must never be modified or have its mode altered.
    #[cfg(unix)]
    #[test]
    fn concurrent_symlink_swap_never_modifies_outside_target() {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };

        let root = tmp_root("toctou");
        let outside = tmp_root("toctou-out");
        let victim = outside.join("victim.txt");
        std::fs::write(&victim, b"ORIGINAL_CONTENT").unwrap();
        std::fs::set_permissions(&victim, std::fs::Permissions::from_mode(0o600)).unwrap();

        let target = root.join("race.sh");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let target_bg = target.clone();
        let victim_bg = victim.clone();

        let attacker = std::thread::spawn(move || {
            let mut i = 0u32;
            while !stop_bg.load(Ordering::Relaxed) {
                let _ = std::fs::remove_file(&target_bg);
                if i % 2 == 0 {
                    let _ = std::os::unix::fs::symlink(&victim_bg, &target_bg);
                } else {
                    let _ = std::fs::write(&target_bg, b"benign");
                }
                i = i.wrapping_add(1);
            }
        });

        let g = Guard::new(root.to_path_buf());
        for _ in 0..300 {
            let _ = g.write(&target, b"OVERWRITTEN");
            let _ = g.write_atomic_private(&target, b"OVERWRITTEN_ATOMIC");
            let _ = g.set_executable(&target);
        }

        stop.store(true, Ordering::Relaxed);
        attacker.join().unwrap();

        assert_eq!(
            std::fs::read(&victim).unwrap(),
            b"ORIGINAL_CONTENT",
            "TOCTOU race must never overwrite outside victim"
        );
        let mode = std::fs::metadata(&victim).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            mode, 0o600,
            "TOCTOU race must never alter outside victim permissions"
        );
    }

    /// REL-01: atomic write into a read-only directory must fail cleanly
    /// without corrupting an existing file or leaving `.tmp-*` files behind.
    #[cfg(unix)]
    #[test]
    fn atomic_write_in_readonly_dir_preserves_existing_file_and_leaves_no_tmp() {
        use std::os::unix::fs::PermissionsExt;
        let root = tmp_root("ro-dir");
        let dir = root.join("store");
        let file = dir.join("assets.json");
        let g = Guard::new(root.to_path_buf());
        g.write_atomic_private(&file, b"{\"ok\":true}").unwrap();

        // Make parent read-only (0500) so creating a sibling temp file fails.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
        let res = g.write_atomic_private(&file, b"{\"corrupted\":true}");
        // Restore write permission immediately so TempRoot::drop can clean up.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();

        if unsafe { libc::geteuid() } != 0 {
            assert!(res.is_err(), "write into 0500 dir must fail for non-root");
            assert_eq!(std::fs::read(&file).unwrap(), b"{\"ok\":true}");
        }
        let entries: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["assets.json"]);
    }

    /// REL-01: concurrent atomic writers + readers always observe complete,
    /// valid JSON payloads (never torn or truncated writes).
    #[cfg(unix)]
    #[test]
    fn concurrent_atomic_writes_never_expose_truncated_json() {
        let root = tmp_root("concurrent-atomic");
        let file = root.join("store/assets.json");
        let g = Guard::new(root.to_path_buf());
        let payload_a = format!("{{\"v\":\"{}\"}}", "A".repeat(4096));
        let payload_b = format!("{{\"v\":\"{}\"}}", "B".repeat(4096));
        g.write_atomic_private(&file, payload_a.as_bytes()).unwrap();

        let file_r = file.clone();
        let root_w = root.to_path_buf();
        let payload_b_clone = payload_b.clone();
        let writer = std::thread::spawn(move || {
            let gw = Guard::new(root_w);
            for i in 0..80 {
                let data = if i % 2 == 0 {
                    payload_a.as_bytes()
                } else {
                    payload_b_clone.as_bytes()
                };
                gw.write_atomic_private(&file, data).unwrap();
            }
        });

        for _ in 0..160 {
            let raw = std::fs::read_to_string(&file_r).unwrap();
            let parsed: serde_json::Value =
                serde_json::from_str(&raw).expect("atomic write must never be torn");
            let v = parsed["v"].as_str().unwrap();
            assert_eq!(v.len(), 4096);
        }
        writer.join().unwrap();
    }

    /// P1-01: concurrently swap an intermediate subdirectory between a real
    /// directory and a symlink pointing outside the workspace while `Guard`
    /// writes/removes nested files. The outside directory must never be written
    /// to or have files removed.
    #[cfg(unix)]
    #[test]
    fn concurrent_intermediate_dir_swap_never_modifies_outside_target() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };

        let root = tmp_root("dir-race");
        let outside = tmp_root("dir-race-out");
        let outside_victim = outside.join("victim.txt");
        std::fs::write(&outside_victim, b"OUTSIDE_UNTOUCHED").unwrap();

        let sub = root.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let nested_target = sub.join("victim.txt");

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let sub_bg = sub.clone();
        let outside_bg = outside.to_path_buf();

        let attacker = std::thread::spawn(move || {
            let mut i = 0u32;
            while !stop_bg.load(Ordering::Relaxed) {
                let _ = std::fs::remove_dir_all(&sub_bg);
                let _ = std::fs::remove_file(&sub_bg);
                if i % 2 == 0 {
                    let _ = std::os::unix::fs::symlink(&outside_bg, &sub_bg);
                } else {
                    let _ = std::fs::create_dir_all(&sub_bg);
                }
                i = i.wrapping_add(1);
            }
        });

        let g = Guard::new(root.to_path_buf());
        for _ in 0..300 {
            let _ = g.write(&nested_target, b"ATTACKED");
            let _ = g.write_atomic_private(&nested_target, b"ATTACKED_ATOMIC");
            let _ = g.remove(&nested_target);
        }

        stop.store(true, Ordering::Relaxed);
        attacker.join().unwrap();

        assert_eq!(
            std::fs::read(&outside_victim).unwrap(),
            b"OUTSIDE_UNTOUCHED",
            "intermediate dir swap race must never modify or delete outside victim"
        );
    }
}
