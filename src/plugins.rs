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
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use crate::model::is_executable;
use crate::storage::Workspace;
use crate::storage::repository::{PluginRunRecord, TrustedPlugin, WorkspaceData};

const PLUGIN_PREFIX: &str = "shshelf-";
const MAX_PLUGIN_HISTORY: usize = 50;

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

/// Execute a verified plugin by canonical path after re-checking its SHA-256
/// digest right before spawning to narrow path/content swap races.
pub fn run_verified_plugin(
    workspace: &Workspace,
    plugin: &PluginInfo,
    expected_sha256: &str,
    args: &[String],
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
    let recheck_hash = file_sha256_hex(&recheck_canon)?;
    if recheck_hash != expected_sha256 {
        anyhow::bail!(
            "安全中止：插件 '{}' 的内容校验和在执行前发生变化",
            plugin.name
        );
    }

    let started = Instant::now();
    let at = now_unix();
    let status = Command::new(&recheck_canon)
        .args(args)
        .env(crate::storage::workspace::WORKSPACE_ENV, workspace.root())
        .env("SHSHELF_VERSION", env!("CARGO_PKG_VERSION"))
        .status()
        .map_err(|e| anyhow::anyhow!("执行插件 {} 失败: {e}", recheck_canon.display()))?;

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
}
