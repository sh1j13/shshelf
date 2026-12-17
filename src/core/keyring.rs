//! Optional OS keyring integration via native CLI tools (`secret-tool` on Linux
//! for GNOME Keyring / KDE Wallet, and `security` on macOS).
//!
//! Using the system CLI tools keeps `shshelf` free of C/DBus link dependencies
//! so static musl releases continue to cross-compile cleanly, while still
//! providing real OS-level credential storage when available.

use std::io::{BufRead, IsTerminal, Write};
use std::process::{Command, Stdio};

use crate::core::secret::SecretString;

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

/// Read a single secret line from any buffered reader (stdin pipe or tests),
/// stripping trailing CR/LF and rejecting empty values.
pub fn read_secret_from_reader(reader: &mut dyn BufRead) -> anyhow::Result<SecretString> {
    let mut raw = String::new();
    reader
        .read_line(&mut raw)
        .map_err(|e| anyhow::anyhow!("读取 Secret 输入失败: {e}"))?;
    let trimmed = raw.trim_end_matches(&['\r', '\n'][..]).to_string();
    // Scrub the temporary raw buffer immediately.
    // SAFETY: zero bytes are valid UTF-8.
    crate::core::secret::zeroize_bytes(unsafe { raw.as_bytes_mut() });
    if trimmed.is_empty() {
        anyhow::bail!("Secret 值不能为空");
    }
    Ok(SecretString::new(trimmed))
}

/// Read a secret from stdin: when attached to an interactive terminal, disable
/// echo on Unix (`stty -echo` with Drop restore) and prompt on stderr; when
/// piped, read directly from stdin without echoing.
///
/// Fails closed if terminal echo cannot be disabled so secrets are never typed
/// in plaintext onto the terminal.
pub fn read_secret_interactive(prompt: &str) -> anyhow::Result<SecretString> {
    let stdin = std::io::stdin();
    if !stdin.is_terminal() {
        let mut locked = stdin.lock();
        return read_secret_from_reader(&mut locked);
    }

    #[cfg(unix)]
    let _echo_guard = EchoGuard::disable()?;

    eprint!("{prompt}");
    let _ = std::io::stderr().flush();

    let mut locked = stdin.lock();
    let res = read_secret_from_reader(&mut locked);
    eprintln!();
    res
}

#[cfg(unix)]
struct EchoGuard {
    program: String,
    saved_state: Option<String>,
}

#[cfg(unix)]
impl EchoGuard {
    fn disable() -> anyhow::Result<Self> {
        Self::disable_with_program("stty")
    }

    fn disable_with_program(program: &str) -> anyhow::Result<Self> {
        // Save full terminal mode when supported so Drop restores exact flags.
        let saved_state = Command::new(program)
            .arg("-g")
            .stdin(Stdio::inherit())
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty());

        let status = Command::new(program)
            .arg("-echo")
            .stdin(Stdio::inherit())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| {
                anyhow::anyhow!(
                    "无法关闭终端回显（调用 {program} 失败: {e}）；为避免明文泄露已中止，请改用 --stdin 传入"
                )
            })?;

        if !status.success() {
            anyhow::bail!(
                "无法关闭终端回显（{program} -echo 失败）；为避免明文泄露已中止，请检查终端环境或改用 --stdin 传入"
            );
        }

        Ok(Self {
            program: program.to_string(),
            saved_state,
        })
    }
}

#[cfg(unix)]
impl Drop for EchoGuard {
    fn drop(&mut self) {
        let restore_arg = self.saved_state.as_deref().unwrap_or("echo");
        let _ = Command::new(&self.program)
            .arg(restore_arg)
            .stdin(Stdio::inherit())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Format the command sent to `security -i` over stdin so the secret value
/// never appears in the `security` subprocess argv.
pub fn build_mac_security_stdin_cmd(account: &str, value: &str) -> anyhow::Result<SecretString> {
    if account.chars().any(|c| c.is_control()) {
        anyhow::bail!("密钥环账号名不能包含控制字符");
    }
    if value.chars().any(|c| matches!(c, '\n' | '\r' | '\0')) {
        anyhow::bail!("macOS Keychain 批处理模式不支持包含换行符或空字节的 Secret");
    }
    let esc_acc = escape_security_arg(account);
    let esc_val = escape_security_arg(value);
    let cmd = format!(
        "add-generic-password -U -s \"{SERVICE_NAME}\" -a \"{esc_acc}\" -w \"{esc_val}\"\n"
    );
    Ok(SecretString::new(cmd))
}

fn escape_security_arg(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c => out.push(c),
        }
    }
    out
}

/// Store a secret in the OS keyring.
///
/// Both Linux (`secret-tool store`) and macOS (`security -i`) receive the
/// secret exclusively over stdin so plaintext never appears in process argv.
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
            let stdin_cmd = build_mac_security_stdin_cmd(&account, value)?;
            let mut child = Command::new("security")
                .arg("-i")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| anyhow::anyhow!("启动 security 失败: {e}"))?;
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(stdin_cmd.expose().as_bytes())?;
            }
            let status = child.wait()?;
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

    #[test]
    fn reads_secret_from_reader_and_rejects_empty() {
        let mut cursor = std::io::Cursor::new(b"my-secret-value\r\n");
        let secret = read_secret_from_reader(&mut cursor).unwrap();
        assert_eq!(secret.expose(), "my-secret-value");

        let mut empty = std::io::Cursor::new(b"\n");
        assert!(read_secret_from_reader(&mut empty).is_err());
    }

    #[test]
    fn mac_security_stdin_cmd_escapes_quotes_and_rejects_newlines() {
        let cmd = build_mac_security_stdin_cmd("prod:API_KEY", r#"p"a\ss"#).unwrap();
        assert_eq!(
            cmd.expose(),
            "add-generic-password -U -s \"shshelf\" -a \"prod:API_KEY\" -w \"p\\\"a\\\\ss\"\n"
        );
        assert!(build_mac_security_stdin_cmd("prod:API_KEY", "line1\nline2").is_err());
        assert!(build_mac_security_stdin_cmd("prod:\nKEY", "ok").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn echo_guard_fails_closed_when_stty_fails_or_missing() {
        let missing = EchoGuard::disable_with_program("shshelf-nonexistent-stty-bin");
        assert!(missing.is_err());

        let failing = EchoGuard::disable_with_program("false");
        assert!(failing.is_err());
    }
}
