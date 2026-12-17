//! Lightweight Unix-style executable plugin discovery, trust verification,
//! and runner.
//!
//! Discovers executable `shshelf-<name>` binaries/scripts under:
//! 1. `<workspace>/plugins/` (highest priority)
//! 2. Directories on `$PATH`
//!
//! Security model: plugins execute with the current user's full privileges.
//! First-time execution — or any change to a plugin's canonical path or SHA-256
//! content digest — requires explicit user confirmation before running.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::model::is_executable;
use crate::storage::Workspace;
use crate::storage::repository::{PluginRunRecord, TrustedPlugin, WorkspaceData};

const PLUGIN_PREFIX: &str = "shshelf-";
const MAX_PLUGIN_HISTORY: usize = 50;

/// Execution privilege mode for running a plugin.
///
/// Trust (`TrustStatus`) and isolation (`ExecutionMode`) are orthogonal:
/// a trusted plugin can still be executed in `Restricted` mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionMode {
    /// Execute directly with the current user's normal privileges.
    Normal,
    /// Execute inside an OS-enforced restricted sandbox (Linux `bwrap` prototype).
    /// Fails closed if the sandbox backend is unavailable; never silently
    /// downgrades to `Normal`.
    Restricted,
}

/// Optional companion metadata stored next to a plugin at
/// `<plugin_file>.manifest.json`.
///
/// NOTE: Manifest metadata is purely informational and is NEVER treated as a
/// cryptographic signature.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub minimum_shshelf_version: String,
    #[serde(default)]
    pub required_permissions: Vec<String>,
}

/// Load optional companion `<plugin_file>.manifest.json` if present.
pub fn load_plugin_manifest(plugin_path: &Path) -> Option<PluginManifest> {
    let mut os = plugin_path.as_os_str().to_os_string();
    os.push(".manifest.json");
    let manifest_path = PathBuf::from(os);
    let raw = std::fs::read_to_string(manifest_path).ok()?;
    serde_json::from_str::<PluginManifest>(&raw).ok()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginInfo {
    pub name: String,
    pub path: PathBuf,
    pub canonical_path: PathBuf,
    pub source: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustStatus {
    Trusted,
    Untrusted,
    Changed {
        prev_path: PathBuf,
        prev_sha256: String,
    },
}

impl TrustStatus {
    pub fn label(&self) -> &'static str {
        match self {
            TrustStatus::Trusted => "✓ 已信任",
            TrustStatus::Untrusted => "- 未信任",
            TrustStatus::Changed { .. } => "⚠ 已变更",
        }
    }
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
            let canonical_path = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            // Earlier directories (workspace/plugins) win over later ($PATH) ones.
            found.entry(name.to_string()).or_insert_with(|| PluginInfo {
                name: name.to_string(),
                path,
                canonical_path,
                source,
            });
        }
    }
    found.into_values().collect()
}

/// Find a plugin by name across `<workspace>/plugins/` and `$PATH`.
pub fn find_plugin(workspace: &Workspace, name: &str) -> anyhow::Result<PluginInfo> {
    if !is_valid_plugin_name(name) {
        anyhow::bail!("无效的插件名称: {name}");
    }
    list_plugins(workspace)
        .into_iter()
        .find(|p| p.name == name)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "找不到插件 '{name}'（请将可执行文件 {PLUGIN_PREFIX}{name} 放入 {} 或 PATH）",
                workspace.plugins_dir().display()
            )
        })
}

/// Compute SHA-256 hex digest of a plugin file's contents.
pub fn file_sha256_hex(path: &Path) -> anyhow::Result<String> {
    let bytes = std::fs::read(path)
        .map_err(|e| anyhow::anyhow!("读取插件文件 {} 失败: {e}", path.display()))?;
    Ok(sha256_hex(&bytes))
}

/// Evaluate whether `plugin` (with digest `current_sha256`) is trusted.
pub fn check_trust(data: &WorkspaceData, plugin: &PluginInfo, current_sha256: &str) -> TrustStatus {
    match data.trusted_plugins.get(&plugin.name) {
        None => TrustStatus::Untrusted,
        Some(rec) => {
            if rec.canonical_path == plugin.canonical_path && rec.sha256 == current_sha256 {
                TrustStatus::Trusted
            } else {
                TrustStatus::Changed {
                    prev_path: rec.canonical_path.clone(),
                    prev_sha256: rec.sha256.clone(),
                }
            }
        }
    }
}

/// Persist trust for `plugin` with its verified canonical path and SHA-256 digest.
pub fn record_trust(data: &mut WorkspaceData, plugin: &PluginInfo, sha256: &str) {
    data.trusted_plugins.insert(
        plugin.name.clone(),
        TrustedPlugin {
            canonical_path: plugin.canonical_path.clone(),
            source: plugin.source.to_string(),
            sha256: sha256.to_string(),
            trusted_at: now_unix(),
        },
    );
}

/// Revoke persisted trust for plugin `name`. Returns `true` if a trust record existed.
pub fn revoke_trust(data: &mut WorkspaceData, name: &str) -> bool {
    data.trusted_plugins.remove(name).is_some()
}

/// Record a plugin execution into `WorkspaceData::plugin_history` (newest first).
pub fn record_run(data: &mut WorkspaceData, record: PluginRunRecord) {
    data.plugin_history.insert(0, record);
    data.plugin_history.truncate(MAX_PLUGIN_HISTORY);
}

/// Check whether a plugin file is world-writable on Unix (`o+w`), which would
/// allow other local users to tamper with the executable.
pub fn is_world_writable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|m| (m.permissions().mode() & 0o002) != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

/// Build the argv for Linux Bubblewrap (`bwrap`) restricted plugin execution.
///
/// Fails closed if `bwrap_available` is false or on non-Linux targets — never
/// silently downgrades to normal user-privilege execution.
pub fn build_restricted_argv_with(
    bwrap_available: bool,
    is_linux: bool,
    plugin_path: &Path,
    args: &[String],
) -> anyhow::Result<(String, Vec<String>)> {
    if !is_linux {
        anyhow::bail!(
            "当前平台暂不支持 --restricted 插件沙箱原型（仅 Linux 支持 Bubblewrap）；为避免静默降级为普通权限已中止"
        );
    }
    if !bwrap_available {
        anyhow::bail!(
            "未检测到 Bubblewrap (`bwrap`)，无法启用 --restricted 受限执行模式；为避免静默降级为普通权限已中止（请安装 bubblewrap 或移除 --restricted）"
        );
    }
    let mut bwrap_args = vec![
        "--ro-bind".to_string(),
        "/".to_string(),
        "/".to_string(),
        "--dev".to_string(),
        "/dev".to_string(),
        "--proc".to_string(),
        "/proc".to_string(),
        "--tmpfs".to_string(),
        "/tmp".to_string(),
        "--unshare-net".to_string(),
        "--die-with-parent".to_string(),
        "--".to_string(),
        plugin_path.display().to_string(),
    ];
    bwrap_args.extend(args.iter().cloned());
    Ok(("bwrap".to_string(), bwrap_args))
}

/// Execute a verified plugin by canonical path after fd-anchored SHA-256
/// verification and file-identity checks.
#[cfg(test)]
pub fn run_verified_plugin(
    workspace: &Workspace,
    plugin: &PluginInfo,
    expected_sha256: &str,
    args: &[String],
) -> anyhow::Result<PluginRunRecord> {
    run_verified_plugin_with_mode(
        workspace,
        plugin,
        expected_sha256,
        args,
        ExecutionMode::Normal,
    )
}

/// Execute a verified plugin in the requested [`ExecutionMode`].
///
/// Security checks performed before spawning:
/// 1. Re-canonicalize `plugin.path` and verify it still matches `plugin.canonical_path`.
/// 2. Open the canonical path once, verify regular file & non-world-writable mode
///    (`fstat` on the open fd), and compute SHA-256 directly from that fd.
/// 3. On Unix, re-verify `(st_dev, st_ino)` matches immediately before spawning.
/// 4. If `ExecutionMode::Restricted` is requested, enforce sandbox backend or fail closed.
pub fn run_verified_plugin_with_mode(
    workspace: &Workspace,
    plugin: &PluginInfo,
    expected_sha256: &str,
    args: &[String],
    mode: ExecutionMode,
) -> anyhow::Result<PluginRunRecord> {
    let recheck_canon = std::fs::canonicalize(&plugin.path)
        .map_err(|e| anyhow::anyhow!("插件路径已不可访问: {e}"))?;
    if recheck_canon != plugin.canonical_path {
        anyhow::bail!(
            "安全中止：插件 '{}' 的规范路径在执行前发生变化 ({} -> {})",
            plugin.name,
            plugin.canonical_path.display(),
            recheck_canon.display()
        );
    }

    let mut file = std::fs::File::open(&recheck_canon)
        .map_err(|e| anyhow::anyhow!("打开插件文件 {} 失败: {e}", recheck_canon.display()))?;
    let meta = file
        .metadata()
        .map_err(|e| anyhow::anyhow!("读取插件元数据失败: {e}"))?;
    if !meta.is_file() {
        anyhow::bail!("安全中止：插件 '{}' 不是普通文件", plugin.name);
    }
    #[cfg(unix)]
    let expected_identity = {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if (meta.permissions().mode() & 0o002) != 0 {
            anyhow::bail!(
                "安全中止：插件 '{}' 具有全局可写权限（o+w），存在本地篡改风险（请先执行 chmod o-w）",
                plugin.name
            );
        }
        (meta.dev(), meta.ino())
    };

    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|e| anyhow::anyhow!("读取插件内容失败: {e}"))?;
    let recheck_hash = sha256_hex(&bytes);
    if recheck_hash != expected_sha256 {
        anyhow::bail!(
            "安全中止：插件 '{}' 的内容校验和在执行前发生变化",
            plugin.name
        );
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let pre_spawn_meta = std::fs::metadata(&recheck_canon)
            .map_err(|e| anyhow::anyhow!("执行前核验插件文件身份失败: {e}"))?;
        if (pre_spawn_meta.dev(), pre_spawn_meta.ino()) != expected_identity {
            anyhow::bail!(
                "安全中止：插件 '{}' 的底层文件身份（dev/inode）在校验后发生变化",
                plugin.name
            );
        }
    }

    let started = Instant::now();
    let at = now_unix();
    let status = match mode {
        ExecutionMode::Normal => Command::new(&recheck_canon)
            .args(args)
            .env(crate::storage::workspace::WORKSPACE_ENV, workspace.root())
            .env("SHSHELF_VERSION", env!("CARGO_PKG_VERSION"))
            .status()
            .map_err(|e| anyhow::anyhow!("执行插件 {} 失败: {e}", recheck_canon.display()))?,
        ExecutionMode::Restricted => {
            let (prog, bwrap_args) = build_restricted_argv_with(
                crate::model::command_exists("bwrap"),
                cfg!(target_os = "linux"),
                &recheck_canon,
                args,
            )?;
            Command::new(&prog)
                .args(&bwrap_args)
                .env(crate::storage::workspace::WORKSPACE_ENV, workspace.root())
                .env("SHSHELF_VERSION", env!("CARGO_PKG_VERSION"))
                .status()
                .map_err(|e| anyhow::anyhow!("以受限模式执行插件 {} 失败: {e}", plugin.name))?
        }
    };

    Ok(PluginRunRecord {
        plugin: plugin.name.clone(),
        path: recheck_canon,
        source: plugin.source.to_string(),
        args: args.to_vec(),
        at,
        duration_ms: started.elapsed().as_millis() as u64,
        exit_code: status.code().unwrap_or(1),
    })
}

pub fn is_valid_plugin_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Pure-Rust FIPS 180-4 SHA-256 hex digest (zero external dependencies).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, slot) in w.iter_mut().take(16).enumerate() {
            let j = i * 4;
            *slot = u32::from_be_bytes([chunk[j], chunk[j + 1], chunk[j + 2], chunk[j + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut hex = String::with_capacity(64);
    for word in h {
        hex.push_str(&format!("{word:08x}"));
    }
    hex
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

    #[test]
    fn sha256_matches_nist_standard_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[cfg(unix)]
    #[test]
    fn trust_check_detects_untrusted_trusted_and_tampered_plugins() {
        let env = TempPluginEnv::new("trust");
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
        let p = &list[0];
        let hash1 = file_sha256_hex(&p.canonical_path).unwrap();

        let mut data = WorkspaceData::new();
        assert_eq!(check_trust(&data, p, &hash1), TrustStatus::Untrusted);

        record_trust(&mut data, p, &hash1);
        assert_eq!(check_trust(&data, p, &hash1), TrustStatus::Trusted);

        let rec = run_verified_plugin(&env.ws, p, &hash1, &["pong".into()]).unwrap();
        assert_eq!(rec.exit_code, 0);
        record_run(&mut data, rec);
        assert_eq!(data.plugin_history.len(), 1);

        // Tamper with plugin contents: trust status becomes Changed and verified run refuses old hash.
        env.ws
            .guard()
            .write(&plugin_path, b"#!/bin/sh\necho tampered\n")
            .unwrap();
        let hash2 = file_sha256_hex(&p.canonical_path).unwrap();
        assert!(matches!(
            check_trust(&data, p, &hash2),
            TrustStatus::Changed { .. }
        ));
        assert!(run_verified_plugin(&env.ws, p, &hash1, &[]).is_err());

        // Revoking trust returns the plugin to Untrusted.
        assert!(revoke_trust(&mut data, &p.name));
        assert!(!revoke_trust(&mut data, &p.name));
        assert_eq!(check_trust(&data, p, &hash2), TrustStatus::Untrusted);

        assert!(!is_valid_plugin_name("../evil"));
        assert!(!is_valid_plugin_name(""));
    }

    #[cfg(unix)]
    #[test]
    fn world_writable_and_symlink_replaced_plugins_are_rejected() {
        use std::os::unix::fs::PermissionsExt;
        let env = TempPluginEnv::new("sec-checks");
        let plugin_path = env.ws.plugins_dir().join("shshelf-ww");
        env.ws
            .guard()
            .write(&plugin_path, b"#!/bin/sh\necho ok\n")
            .unwrap();
        std::fs::set_permissions(&plugin_path, std::fs::Permissions::from_mode(0o777)).unwrap();

        let list = discover_plugins_in(&[(env.ws.plugins_dir(), "workspace")]);
        let p = &list[0];
        let hash = file_sha256_hex(&p.canonical_path).unwrap();
        assert!(is_world_writable(&p.canonical_path));
        let err = run_verified_plugin(&env.ws, p, &hash, &[]).unwrap_err();
        assert!(err.to_string().contains("全局可写"));

        // Fix permissions, then replace the plugin path with a symlink to another file.
        std::fs::set_permissions(&plugin_path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let other = env.ws.plugins_dir().join("other-bin");
        env.ws
            .guard()
            .write(&other, b"#!/bin/sh\necho ok\n")
            .unwrap();
        std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::remove_file(&plugin_path).unwrap();
        std::os::unix::fs::symlink(&other, &plugin_path).unwrap();

        // Even with identical content hash, canonical path mismatch must abort.
        let sym_err = run_verified_plugin(&env.ws, p, &hash, &[]).unwrap_err();
        assert!(sym_err.to_string().contains("规范路径"));
    }

    #[test]
    fn restricted_mode_fails_closed_without_bwrap_or_linux_and_loads_manifest() {
        let p = Path::new("/tmp/shshelf-demo");
        // Missing bwrap on Linux -> must fail closed.
        assert!(build_restricted_argv_with(false, true, p, &[]).is_err());
        // Non-Linux -> must fail closed even if bwrap were true.
        assert!(build_restricted_argv_with(true, false, p, &[]).is_err());
        // Linux + bwrap -> produces read-only root + unshare-net argv.
        let (prog, argv) =
            build_restricted_argv_with(true, true, p, &["--flag".to_string()]).unwrap();
        assert_eq!(prog, "bwrap");
        assert!(argv.contains(&"--unshare-net".to_string()));
        assert!(argv.contains(&"--ro-bind".to_string()));
        assert_eq!(argv.last().map(String::as_str), Some("--flag"));

        // Companion manifest loads cleanly when present.
        let env = TempPluginEnv::new("manifest");
        let plug = env.ws.plugins_dir().join("shshelf-meta");
        env.ws.guard().write(&plug, b"#!/bin/sh\n").unwrap();
        let manifest_path = env.ws.plugins_dir().join("shshelf-meta.manifest.json");
        env.ws
            .guard()
            .write(
                &manifest_path,
                br#"{"name":"meta","version":"1.0.0","author":"tester","required_permissions":["filesystem-read"]}"#,
            )
            .unwrap();
        let m = load_plugin_manifest(&plug).expect("manifest should load");
        assert_eq!(m.version, "1.0.0");
        assert_eq!(m.author, "tester");
        assert_eq!(m.required_permissions, vec!["filesystem-read"]);
    }
}
