//! Field names match the original `themes/*.lua` keys 1:1 so you can
//! copy hex values straight across. Each value is 0xAARRGGBB.

use crate::settings::Theme;

pub struct ThemeColors {
    pub bg: u32,
    pub status_bg: u32,
    pub status_text: u32,
    pub status_off: u32,
    pub header_top: u32,
    pub header_bot: u32,
    pub header_hilite: u32,
    pub header_shadow: u32,
    pub header_text: u32,
    pub item_text: u32,
    pub selected: u32,
    pub art_frame: u32,
    pub nowplay_bg: u32,
    pub nowplay_text: u32,
    pub nowplay_dim: u32,
    pub progress_bg: u32,
    pub progress_fg: u32,
    pub battery: u32,
    pub placeholder_colors: &'static [u32],
}

pub const GRAY_DARK: ThemeColors = ThemeColors {
    bg: 0xFF222222,
    status_bg: 0xFF111111,
    status_text: 0xFFAAAAAA,
    status_off: 0xFF555555,
    header_top: 0xFF636363,
    header_bot: 0xFF4A4A4A,
    header_hilite: 0xFF7A7A7A,
    header_shadow: 0xFF2E2E2E,
    header_text: 0xFFFFFFFF,
    item_text: 0xFFFFFFFF,
    selected: 0xFF444444,
    art_frame: 0xFF3A3A3A,
    nowplay_bg: 0xFF181818,
    nowplay_text: 0xFFFFFFFF,
    nowplay_dim: 0xFF999999,
    progress_bg: 0xFF333333,
    progress_fg: 0xFFFFFFFF,
    battery: 0xFF88CC66,
    placeholder_colors: &[
        0xFF6A4C93, 0xFF1982C4, 0xFF8AC926, 0xFFFF924C, 0xFFFF595E, 0xFF2EC4B6,
    ],
};

pub const SIMPLE_LIGHT: ThemeColors = ThemeColors {
    bg: 0xFFF0F0F0,
    status_bg: 0xFFE4E4E4,
    status_text: 0xFF5A5A5A,
    status_off: 0xFFB0B0B0,
    header_top: 0xFFDCDCDC,
    header_bot: 0xFFC2C2C2,
    header_hilite: 0xFFEEEEEE,
    header_shadow: 0xFFA8A8A8,
    header_text: 0xFF1A1A1A,
    item_text: 0xFF1A1A1A,
    selected: 0xFFC8D4E0,
    art_frame: 0xFFB8B8B8,
    nowplay_bg: 0xFFE8E8E8,
    nowplay_text: 0xFF1A1A1A,
    nowplay_dim: 0xFF707070,
    progress_bg: 0xFFC8C8C8,
    progress_fg: 0xFF2A5A8A,
    battery: 0xFF4A9A4A,
    placeholder_colors: &[
        0xFFA0B8D0, 0xFFA0D0A0, 0xFFD0D0A0, 0xFFD0A0A0, 0xFFA0A0D0, 0xFFA0D0D0,
    ],
};

pub const PINK_LIGHT: ThemeColors = ThemeColors {
    bg: 0xFFFFF5F8,
    status_bg: 0xFFFCE4EC,
    status_text: 0xFF9C4A6E,
    status_off: 0xFFDCB8C8,
    header_top: 0xFFFACFD9,
    header_bot: 0xFFF5A7C0,
    header_hilite: 0xFFFCE4EC,
    header_shadow: 0xFFE89CB0,
    header_text: 0xFF4A1B35,
    item_text: 0xFF3D1428,
    selected: 0xFFFCE4EC,
    art_frame: 0xFFE1BEE7,
    nowplay_bg: 0xFFFCE4EC,
    nowplay_text: 0xFF4A1B35,
    nowplay_dim: 0xFFAD7090,
    progress_bg: 0xFFF8BBD0,
    progress_fg: 0xFFE91E63,
    battery: 0xFFE91E63,
    placeholder_colors: &[
        0xFFF8BBD0, 0xFFF48FB1, 0xFFCE93D8, 0xFFFFAB91, 0xFFFFCDD2, 0xFFB39DDB,
    ],
};

pub const BLUE_DARK: ThemeColors = ThemeColors {
    bg: 0xFF1A2332,
    status_bg: 0xFF0F1620,
    status_text: 0xFF8BA3BE,
    status_off: 0xFF4A5A6E,
    header_top: 0xFF364962,
    header_bot: 0xFF212E3E,
    header_hilite: 0xFF4A5F7A,
    header_shadow: 0xFF131C28,
    header_text: 0xFFE0E8F0,
    item_text: 0xFFE0E8F0,
    selected: 0xFF2A3A50,
    art_frame: 0xFF3A4A60,
    nowplay_bg: 0xFF14202E,
    nowplay_text: 0xFFE0E8F0,
    nowplay_dim: 0xFF8098B0,
    progress_bg: 0xFF243040,
    progress_fg: 0xFF5AA0E0,
    battery: 0xFF6DD68A,
    placeholder_colors: &[
        0xFF3E5570, 0xFF2A6090, 0xFF4A7AB0, 0xFF6A9AC8, 0xFF88B8E0, 0xFF506070,
    ],
};

pub fn colors(theme: Theme) -> &'static ThemeColors {
    match theme {
        Theme::GrayDark => &GRAY_DARK,
        Theme::SimpleLight => &SIMPLE_LIGHT,
        Theme::PinkLight => &PINK_LIGHT,
        Theme::BlueDark => &BLUE_DARK,
    }
}
