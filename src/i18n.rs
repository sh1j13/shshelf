//! Built-in UI localization (`zh` Simplified Chinese default, `en` English).
//!
//! Resolution order:
//! 1. `$SHSHELF_LANG` environment variable
//! 2. `WorkspaceData::lang` persisted in `store/assets.json`
//! 3. `Lang::Zh` (default)

/// Environment variable that overrides the persisted language.
pub const LANG_ENV: &str = "SHSHELF_LANG";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    Zh,
    En,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::Zh, Lang::En];

    pub fn id(self) -> &'static str {
        match self {
            Lang::Zh => "zh",
            Lang::En => "en",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Lang::Zh => "简体中文",
            Lang::En => "English",
        }
    }

    /// Parse a language code or common alias.
    pub fn by_name(raw: &str) -> Option<Lang> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "zh" | "zh-cn" | "zh_cn" | "cn" | "chinese" | "中文" => Some(Lang::Zh),
            "en" | "en-us" | "en_us" | "english" | "英文" => Some(Lang::En),
            _ => None,
        }
    }

    /// Resolve active language from `$SHSHELF_LANG`, then `saved`, defaulting to Chinese.
    pub fn resolve(saved: &str) -> Lang {
        if let Ok(env_val) = std::env::var(LANG_ENV) {
            if let Some(l) = Self::by_name(&env_val) {
                return l;
            }
        }
        Self::by_name(saved).unwrap_or(Lang::Zh)
    }

    pub fn next(self) -> Lang {
        match self {
            Lang::Zh => Lang::En,
            Lang::En => Lang::Zh,
        }
    }

    /// Pick the localized static string for the active language.
    #[inline]
    pub fn t(self, zh: &'static str, en: &'static str) -> &'static str {
        match self {
            Lang::Zh => zh,
            Lang::En => en,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_aliases_and_cycles_languages() {
        assert_eq!(Lang::by_name("zh"), Some(Lang::Zh));
        assert_eq!(Lang::by_name("zh-CN"), Some(Lang::Zh));
        assert_eq!(Lang::by_name("en"), Some(Lang::En));
        assert_eq!(Lang::by_name("English"), Some(Lang::En));
        assert_eq!(Lang::by_name("fr"), None);

        assert_eq!(Lang::Zh.next(), Lang::En);
        assert_eq!(Lang::En.next(), Lang::Zh);
        assert_eq!(Lang::Zh.t("中文", "English"), "中文");
        assert_eq!(Lang::En.t("中文", "English"), "English");
    }
}
