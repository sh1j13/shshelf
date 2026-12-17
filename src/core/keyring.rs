//! Optional OS keyring integration via native CLI tools (`secret-tool` on Linux
//! for GNOME Keyring / KDE Wallet, and `security` on macOS).
//!
//! Using the system CLI tools keeps `shshelf` free of C/DBus link dependencies
//! so static musl releases continue to cross-compile cleanly, while still
//! providing real OS-level credential storage when available.

use std::io::Write;
use std::process::{Command, Stdio};

const SERVICE_NAME: &str = "shshelf";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyringBackend {
    /// Linux `secret-tool` (libsecret / GNOME Keyring / KWallet).
    SecretTool,
    /// macOS Keychain via `security`.
    MacSecurity,
    /// No keyring tool detected (e.g. headless container or minimal server).
    Unavailable,
}

impl KeyringBackend {
    pub fn label(self) -> &'static str {
        match self {
            KeyringBackend::SecretTool => "Linux Secret Service (secret-tool)",
            KeyringBackend::MacSecurity => "macOS Keychain (security)",
            KeyringBackend::Unavailable => "不可用（未检测到 secret-tool 或 security）",
        }
    }

    pub fn is_available(self) -> bool {
        !matches!(self, KeyringBackend::Unavailable)
    }
}

/// Detect an available OS keyring CLI backend on the current host.
pub fn detect_backend() -> KeyringBackend {
    if cfg!(target_os = "macos") && crate::model::command_exists("security") {
        return KeyringBackend::MacSecurity;
    }
    if crate::model::command_exists("secret-tool") {
        return KeyringBackend::SecretTool;
    }
    KeyringBackend::Unavailable
}

/// Format the stable account identifier used inside the OS keyring.
pub fn account_key(profile: &str, key: &str) -> String {
    format!("{}:{}", profile.trim(), key.trim())
}

/// Store a secret in the OS keyring.
///
/// For `secret-tool`, the secret value is piped over stdin so it never appears
/// in process argv or `ps` output.
pub fn store_secret(
    backend: KeyringBackend,
    profile: &str,
    key: &str,
    value: &str,
) -> anyhow::Result<()> {
    let account = account_key(profile, key);
    match backend {
        KeyringBackend::SecretTool => {
            let mut child = Command::new("secret-tool")
                .args([
                    "store",
                    &format!("--label=shshelf {account}"),
                    "service",
                    SERVICE_NAME,
                    "account",
                    &account,
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| anyhow::anyhow!("启动 secret-tool 失败: {e}"))?;
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(value.as_bytes())?;
            }
            let out = child.wait_with_output()?;
            if !out.status.success() {
                anyhow::bail!("写入系统密钥环失败（请确认密钥环守护进程已解锁）");
            }
            Ok(())
        }
        KeyringBackend::MacSecurity => {
            let status = Command::new("security")
                .args([
                    "add-generic-password",
                    "-U",
                    "-s",
                    SERVICE_NAME,
                    "-a",
                    &account,
                    "-w",
                    value,
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map_err(|e| anyhow::anyhow!("启动 security 失败: {e}"))?;
            if !status.success() {
                anyhow::bail!("写入 macOS Keychain 失败");
            }
            Ok(())
        }
        KeyringBackend::Unavailable => {
            anyhow::bail!(
                "当前环境未检测到系统密钥环（Linux 请安装 libsecret-tools / secret-tool）"
            )
        }
    }
}

/// Retrieve a secret from the OS keyring.
pub fn get_secret(backend: KeyringBackend, profile: &str, key: &str) -> anyhow::Result<String> {
    let account = account_key(profile, key);
    match backend {
        KeyringBackend::SecretTool => {
            let out = Command::new("secret-tool")
                .args(["lookup", "service", SERVICE_NAME, "account", &account])
                .output()
                .map_err(|e| anyhow::anyhow!("执行 secret-tool 失败: {e}"))?;
            if !out.status.success() {
                anyhow::bail!("密钥环中未找到凭据: {account}");
            }
            Ok(String::from_utf8_lossy(&out.stdout)
                .trim_end_matches(&['\r', '\n'][..])
                .to_string())
        }
        KeyringBackend::MacSecurity => {
            let out = Command::new("security")
                .args([
                    "find-generic-password",
                    "-w",
                    "-s",
                    SERVICE_NAME,
                    "-a",
                    &account,
                ])
                .output()
                .map_err(|e| anyhow::anyhow!("执行 security 失败: {e}"))?;
            if !out.status.success() {
                anyhow::bail!("Keychain 中未找到凭据: {account}");
            }
            Ok(String::from_utf8_lossy(&out.stdout)
                .trim_end_matches(&['\r', '\n'][..])
                .to_string())
        }
        KeyringBackend::Unavailable => {
            anyhow::bail!("当前环境未检测到系统密钥环")
        }
    }
}

/// Delete a secret from the OS keyring.
pub fn delete_secret(backend: KeyringBackend, profile: &str, key: &str) -> anyhow::Result<()> {
    let account = account_key(profile, key);
    match backend {
        KeyringBackend::SecretTool => {
            let status = Command::new("secret-tool")
                .args(["clear", "service", SERVICE_NAME, "account", &account])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map_err(|e| anyhow::anyhow!("执行 secret-tool 失败: {e}"))?;
            if !status.success() {
                anyhow::bail!("删除密钥环凭据失败: {account}");
            }
            Ok(())
        }
        KeyringBackend::MacSecurity => {
            let status = Command::new("security")
                .args([
                    "delete-generic-password",
                    "-s",
                    SERVICE_NAME,
                    "-a",
                    &account,
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map_err(|e| anyhow::anyhow!("执行 security 失败: {e}"))?;
            if !status.success() {
                anyhow::bail!("删除 Keychain 凭据失败: {account}");
            }
            Ok(())
        }
        KeyringBackend::Unavailable => {
            anyhow::bail!("当前环境未检测到系统密钥环")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_key_and_unavailable_backend_behave_cleanly() {
        assert_eq!(account_key("prod", "DB_PASS"), "prod:DB_PASS");
        assert!(!KeyringBackend::Unavailable.is_available());
        assert!(store_secret(KeyringBackend::Unavailable, "prod", "K", "V").is_err());
        assert!(get_secret(KeyringBackend::Unavailable, "prod", "K").is_err());
        assert!(delete_secret(KeyringBackend::Unavailable, "prod", "K").is_err());
    }
}
