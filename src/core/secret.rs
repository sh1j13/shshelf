//! Secret handling helpers: masking for display, redaction for logs/errors,
//! and heuristic detection of likely secret environment variable names.
//!
//! Note: hiding values in the UI and tightening file permissions (`0600`)
//! reduces shoulder-surfing and local multi-user exposure, but is **not**
//! encryption at rest. OS keyring integration is planned for Post-1.0.

/// Prefix marking an environment variable value as an OS keyring reference
/// (e.g. `secret://API_KEY` or `secret://prod:API_KEY`).
pub const SECRET_REF_PREFIX: &str = "secret://";

/// Parse a `secret://<key>` or `secret://<profile>:<key>` reference into
/// `(profile, key)`. Returns `None` for ordinary non-reference values.
pub fn parse_secret_ref(value: &str, default_profile: &str) -> Option<(String, String)> {
    let rest = value.trim().strip_prefix(SECRET_REF_PREFIX)?;
    if rest.is_empty() {
        return None;
    }
    if let Some((prof, key)) = rest.split_once(':') {
        let prof = prof.trim();
        let key = key.trim();
        if !prof.is_empty() && !key.is_empty() {
            return Some((prof.to_string(), key.to_string()));
        }
        return None;
    }
    let key = rest.trim();
    if key.is_empty() {
        None
    } else {
        Some((default_profile.to_string(), key.to_string()))
    }
}

/// Resolve any `secret://` references in `vars` using `lookup(profile, key)`.
///
/// Fails explicitly if any referenced secret cannot be retrieved — never
/// silently substitutes an empty string.
pub fn resolve_secret_vars<F>(
    vars: &[(String, String)],
    default_profile: &str,
    mut lookup: F,
) -> anyhow::Result<Vec<(String, String)>>
where
    F: FnMut(&str, &str) -> anyhow::Result<String>,
{
    let mut out = Vec::with_capacity(vars.len());
    for (k, v) in vars {
        if let Some((prof, secret_key)) = parse_secret_ref(v, default_profile) {
            let resolved = lookup(&prof, &secret_key).map_err(|e| {
                anyhow::anyhow!(
                    "解析环境变量 {k} 的密钥引用 secret://{prof}:{secret_key} 失败: {e}"
                )
            })?;
            if resolved.is_empty() {
                anyhow::bail!("环境变量 {k} 引用的密钥 secret://{prof}:{secret_key} 返回了空值");
            }
            out.push((k.clone(), resolved));
        } else {
            out.push((k.clone(), v.clone()));
        }
    }
    Ok(out)
}

/// Placeholder displayed in place of secret values when not explicitly revealed.
pub const MASK: &str = "••••••••";

/// Overwrite a byte slice with zeros using volatile writes and a compiler fence
/// so the optimizer cannot elide scrubbing of secret buffers.
pub fn zeroize_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        // SAFETY: `b` is a valid, aligned mutable reference to a `u8`.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Owned string holding a secret value that zeroes its heap buffer on drop and
/// never exposes its contents via `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(String);

impl SecretString {
    pub fn new(value: String) -> Self {
        Self(value)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for SecretString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl Drop for SecretString {
    fn drop(&mut self) {
        // SAFETY: replacing UTF-8 bytes with 0x00 keeps valid UTF-8.
        let bytes = unsafe { self.0.as_bytes_mut() };
        zeroize_bytes(bytes);
        self.0.clear();
    }
}

/// Return `MASK` when `secret && !reveal`, otherwise the original value.
pub fn mask_if_secret(value: &str, secret: bool, reveal: bool) -> &str {
    if secret && !reveal { MASK } else { value }
}

/// Replace any non-empty secret value occurrences in `text` with `MASK` so
/// error messages and logs never leak credential values.
pub fn redact_text<'a>(text: &str, secrets: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = text.to_string();
    for s in secrets {
        if !s.is_empty() && out.contains(s) {
            out = out.replace(s, MASK);
        }
    }
    out
}

/// Heuristic check for environment variable names that commonly hold secrets.
pub fn is_likely_secret_key(key: &str) -> bool {
    let upper = key.trim().to_ascii_uppercase();
    if upper.is_empty() {
        return false;
    }
    const MARKERS: [&str; 10] = [
        "PASSWORD",
        "PASSWD",
        "SECRET",
        "TOKEN",
        "API_KEY",
        "APIKEY",
        "PRIVATE_KEY",
        "CREDENTIAL",
        "ACCESS_KEY",
        "AUTH_KEY",
    ];
    MARKERS.iter().any(|m| upper.contains(m))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_only_when_secret_and_not_revealed() {
        assert_eq!(mask_if_secret("hunter2", true, false), MASK);
        assert_eq!(mask_if_secret("hunter2", true, true), "hunter2");
        assert_eq!(mask_if_secret("public", false, false), "public");
    }

    #[test]
    fn redacts_secrets_from_log_text() {
        let msg = "failed to connect with token=abc123 and pass=xyz789";
        let clean = redact_text(msg, ["abc123", "", "xyz789"]);
        assert!(!clean.contains("abc123"));
        assert!(!clean.contains("xyz789"));
        assert!(clean.contains(MASK));
    }

    #[test]
    fn detects_common_secret_variable_names() {
        assert!(is_likely_secret_key("DB_PASSWORD"));
        assert!(is_likely_secret_key("github_token"));
        assert!(is_likely_secret_key("OPENAI_API_KEY"));
        assert!(!is_likely_secret_key("RUST_LOG"));
        assert!(!is_likely_secret_key("PORT"));
    }

    #[test]
    fn secret_string_redacts_debug_and_zeroizes_bytes() {
        let s = SecretString::new("top-secret".into());
        assert_eq!(format!("{s:?}"), "[REDACTED]");
        assert!(!format!("{s:?}").contains("top-secret"));
        assert_eq!(s.expose(), "top-secret");

        let mut buf = b"sensitive-bytes".to_vec();
        zeroize_bytes(&mut buf);
        assert!(buf.iter().all(|&b| b == 0));
    }

    #[test]
    fn parses_and_resolves_secret_refs_without_silent_empty_fallback() {
        assert_eq!(
            parse_secret_ref("secret://API_KEY", "prod"),
            Some(("prod".into(), "API_KEY".into()))
        );
        assert_eq!(
            parse_secret_ref("secret://staging:DB_URL", "prod"),
            Some(("staging".into(), "DB_URL".into()))
        );
        assert_eq!(parse_secret_ref("plain-value", "prod"), None);

        let vars = vec![
            ("APP_ENV".into(), "prod".into()),
            ("API_KEY".into(), "secret://API_KEY".into()),
        ];
        let ok = resolve_secret_vars(&vars, "prod", |p, k| {
            assert_eq!((p, k), ("prod", "API_KEY"));
            Ok("resolved-secret".into())
        })
        .unwrap();
        assert_eq!(ok[1], ("API_KEY".into(), "resolved-secret".into()));

        // Missing secret must error explicitly, never return empty string.
        let err =
            resolve_secret_vars(&vars, "prod", |_, _| anyhow::bail!("not found")).unwrap_err();
        assert!(err.to_string().contains("secret://prod:API_KEY"));
    }
}
