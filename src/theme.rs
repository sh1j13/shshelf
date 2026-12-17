//! Built-in TUI color themes.
//!
//! Resolution order:
//! 1. `$SHSHELF_THEME` environment variable
//! 2. `WorkspaceData::theme` persisted in `store/assets.json`
//! 3. `tokyo-night` (default)

use ratatui::style::Color;

/// Environment variable that overrides the persisted theme.
pub const THEME_ENV: &str = "SHSHELF_THEME";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub id: &'static str,
    pub label: &'static str,
    pub accent: Color,
    pub accent_dim: Color,
    pub fg: Color,
    pub muted: Color,
    pub bg_panel: Color,
    pub bg_sel: Color,
    pub ok: Color,
    pub warn: Color,
    pub err: Color,
    pub fav: Color,
}

pub const TOKYO_NIGHT: Theme = Theme {
    id: "tokyo-night",
    label: "Tokyo Night",
    accent: Color::Rgb(0x7a, 0xa2, 0xf7),
    accent_dim: Color::Rgb(0x4c, 0x6a, 0xa3),
    fg: Color::Rgb(0xc0, 0xca, 0xf5),
    muted: Color::Rgb(0x6c, 0x70, 0x86),
    bg_panel: Color::Rgb(0x1e, 0x1e, 0x2e),
    bg_sel: Color::Rgb(0x2a, 0x2e, 0x4a),
    ok: Color::Rgb(0x9c, 0xcf, 0xd8),
    warn: Color::Rgb(0xe0, 0xaf, 0x68),
    err: Color::Rgb(0xf7, 0x76, 0x8e),
    fav: Color::Rgb(0xe0, 0xaf, 0x68),
};

pub const CATPPUCCIN_MOCHA: Theme = Theme {
    id: "catppuccin-mocha",
    label: "Catppuccin Mocha",
    accent: Color::Rgb(0x89, 0xb4, 0xfa),
    accent_dim: Color::Rgb(0x58, 0x5b, 0x70),
    fg: Color::Rgb(0xcd, 0xd6, 0xf4),
    muted: Color::Rgb(0x7f, 0x84, 0x9c),
    bg_panel: Color::Rgb(0x1e, 0x1e, 0x2e),
    bg_sel: Color::Rgb(0x31, 0x32, 0x44),
    ok: Color::Rgb(0xa6, 0xe3, 0xa1),
    warn: Color::Rgb(0xf9, 0xe2, 0xaf),
    err: Color::Rgb(0xf3, 0x8b, 0xa8),
    fav: Color::Rgb(0xfa, 0xb3, 0x87),
};

pub const GRUVBOX_DARK: Theme = Theme {
    id: "gruvbox-dark",
    label: "Gruvbox Dark",
    accent: Color::Rgb(0xfe, 0x80, 0x19),
    accent_dim: Color::Rgb(0x7c, 0x6f, 0x64),
    fg: Color::Rgb(0xeb, 0xdb, 0xb2),
    muted: Color::Rgb(0x92, 0x83, 0x74),
    bg_panel: Color::Rgb(0x28, 0x28, 0x28),
    bg_sel: Color::Rgb(0x3c, 0x38, 0x36),
    ok: Color::Rgb(0xb8, 0xbb, 0x26),
    warn: Color::Rgb(0xfa, 0xbd, 0x2f),
    err: Color::Rgb(0xfb, 0x49, 0x34),
    fav: Color::Rgb(0xfa, 0xbd, 0x2f),
};

pub const NORD: Theme = Theme {
    id: "nord",
    label: "Nord",
    accent: Color::Rgb(0x88, 0xc0, 0xd0),
    accent_dim: Color::Rgb(0x4c, 0x56, 0x6a),
    fg: Color::Rgb(0xec, 0xef, 0xf4),
    muted: Color::Rgb(0x81, 0xa1, 0xc1),
    bg_panel: Color::Rgb(0x2e, 0x34, 0x40),
    bg_sel: Color::Rgb(0x3b, 0x42, 0x52),
    ok: Color::Rgb(0xa3, 0xbe, 0x8c),
    warn: Color::Rgb(0xeb, 0xcb, 0x8b),
    err: Color::Rgb(0xbf, 0x61, 0x6a),
    fav: Color::Rgb(0xeb, 0xcb, 0x8b),
};

pub const DRACULA: Theme = Theme {
    id: "dracula",
    label: "Dracula",
    accent: Color::Rgb(0xbd, 0x93, 0xf9),
    accent_dim: Color::Rgb(0x62, 0x72, 0xa4),
    fg: Color::Rgb(0xf8, 0xf8, 0xf2),
    muted: Color::Rgb(0x62, 0x72, 0xa4),
    bg_panel: Color::Rgb(0x28, 0x2a, 0x36),
    bg_sel: Color::Rgb(0x44, 0x47, 0x5a),
    ok: Color::Rgb(0x50, 0xfa, 0x7b),
    warn: Color::Rgb(0xf1, 0xfa, 0x8c),
    err: Color::Rgb(0xff, 0x55, 0x55),
    fav: Color::Rgb(0xff, 0xb8, 0x6c),
};

pub const SOLARIZED_LIGHT: Theme = Theme {
    id: "solarized-light",
    label: "Solarized Light",
    accent: Color::Rgb(0x26, 0x8b, 0xd2),
    accent_dim: Color::Rgb(0x93, 0xa1, 0xa1),
    fg: Color::Rgb(0x07, 0x36, 0x42),
    muted: Color::Rgb(0x58, 0x6e, 0x75),
    bg_panel: Color::Rgb(0xfd, 0xf6, 0xe3),
    bg_sel: Color::Rgb(0xee, 0xe8, 0xd5),
    ok: Color::Rgb(0x2a, 0xa1, 0x98),
    warn: Color::Rgb(0xb5, 0x89, 0x00),
    err: Color::Rgb(0xdc, 0x32, 0x2f),
    fav: Color::Rgb(0xcb, 0x4b, 0x16),
};

pub const ALL: [Theme; 6] = [
    TOKYO_NIGHT,
    CATPPUCCIN_MOCHA,
    GRUVBOX_DARK,
    NORD,
    DRACULA,
    SOLARIZED_LIGHT,
];

impl Theme {
    /// Look up a built-in theme by id or common shorthand.
    pub fn by_name(raw: &str) -> Option<Theme> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "tokyo-night" | "tokyo" | "default" => Some(TOKYO_NIGHT),
            "catppuccin-mocha" | "catppuccin" | "mocha" => Some(CATPPUCCIN_MOCHA),
            "gruvbox-dark" | "gruvbox" => Some(GRUVBOX_DARK),
            "nord" => Some(NORD),
            "dracula" => Some(DRACULA),
            "solarized-light" | "solarized" | "light" => Some(SOLARIZED_LIGHT),
            _ => None,
        }
    }

    /// Resolve the active theme from `$SHSHELF_THEME`, then `saved`, falling
    /// back to `TOKYO_NIGHT`.
    pub fn resolve(saved: &str) -> Theme {
        if let Ok(env_val) = std::env::var(THEME_ENV) {
            if let Some(t) = Self::by_name(&env_val) {
                return t;
            }
        }
        Self::by_name(saved).unwrap_or(TOKYO_NIGHT)
    }

    /// Return the next theme in [`ALL`] after `current_id`.
    pub fn next(current_id: &str) -> Theme {
        let idx = ALL.iter().position(|t| t.id == current_id).unwrap_or(0);
        ALL[(idx + 1) % ALL.len()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_all_builtin_themes_and_cycles() {
        for t in ALL {
            assert_eq!(Theme::by_name(t.id), Some(t));
        }
        assert_eq!(Theme::by_name("mocha"), Some(CATPPUCCIN_MOCHA));
        assert_eq!(Theme::by_name("light"), Some(SOLARIZED_LIGHT));
        assert_eq!(Theme::by_name("nonexistent"), None);

        let mut cur = TOKYO_NIGHT;
        for _ in 0..ALL.len() {
            cur = Theme::next(cur.id);
        }
        assert_eq!(cur, TOKYO_NIGHT);
    }
}
