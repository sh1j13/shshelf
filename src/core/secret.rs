//! Secret handling helpers: masking for display, redaction for logs/errors,
//! and heuristic detection of likely secret environment variable names.
//!
//! Note: hiding values in the UI and tightening file permissions (`0600`)
//! reduces shoulder-surfing and local multi-user exposure, but is **not**
//! encryption at rest. OS keyring integration is planned for Post-1.0.

/// Placeholder displayed in place of secret values when not explicitly revealed.
pub const MASK: &str = "••••••••";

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
}
