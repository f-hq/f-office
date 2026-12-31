//! The design tokens of the F-Office design system (`docs/design-system/`) in light and dark, and
//! their place in the component kit's theme. A dark window leaves the pages' paper and ink as
//! they are.
//!
//! The editor's window follows the theme that the user chose: Light, Dark, or System, which
//! follows the system's appearance and changes with it.

use gpui::{App, Global, Hsla, Rgba, WindowAppearance, px};
use gpui_component::theme::{Theme, ThemeMode as KitMode};

use crate::contract::ThemeMode;

/// One color token: an RGB color and its opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Token {
    rgb: u32,
    alpha: f32,
}

impl Token {
    /// An opaque color.
    pub const fn solid(rgb: u32) -> Token {
        Token { rgb, alpha: 1.0 }
    }

    /// A color with an opacity from 0 to 1.
    pub const fn translucent(rgb: u32, alpha: f32) -> Token {
        Token { rgb, alpha }
    }

    /// The color for GPUI.
    pub fn hsla(self) -> Hsla {
        let color = gpui::rgb(self.rgb);
        Rgba {
            a: self.alpha,
            ..color
        }
        .into()
    }
}

/// The colors of one theme, named and valued as `docs/design-system/tokens.json` names them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// Text and icons.
    pub ink: Token,
    /// Secondary text and icons.
    pub muted: Token,
    /// A selected action, a link and the focus ring.
    pub accent: Token,
    /// The fill of a selected or pressed control.
    pub active: Token,
    /// The fill of a control under the pointer.
    pub hover: Token,
    /// Tool surfaces: the toolbar, menus, popovers, dialogs and panes.
    pub panel: Token,
    /// The quiet surface behind the title, the menu bar and the toolbar.
    pub bar: Token,
    /// The window's background, around the pages.
    pub bg: Token,
    /// Lines between groups and around surfaces.
    pub line: Token,
    /// A success.
    pub positive: Token,
    /// An error, or an action that destroys.
    pub negative: Token,
    /// The accent line of a large icon.
    pub tone: Token,
    /// The accent fill of a large icon.
    pub wash: Token,
    /// The second accent line of a large icon.
    pub warm: Token,
    /// The second accent fill of a large icon.
    pub warm_fill: Token,
    /// The outline of a large icon.
    pub outline: Token,
    /// The paper inside a large icon. The pages of a document are white in both themes.
    pub paper: Token,
    /// The fill of a primary button.
    pub action: Token,
    /// Text on a primary button.
    pub action_ink: Token,
    /// The fill of a primary button under the pointer.
    pub action_hover: Token,
}

/// The light theme.
pub const LIGHT: Palette = Palette {
    ink: Token::solid(0x252a32),
    muted: Token::solid(0x505863),
    accent: Token::solid(0x205cbf),
    active: Token::solid(0xe1edff),
    hover: Token::solid(0xe9eef6),
    panel: Token::solid(0xffffff),
    bar: Token::solid(0xf2f4f8),
    bg: Token::solid(0xe9edf3),
    line: Token::solid(0xd6dae1),
    positive: Token::solid(0x197858),
    negative: Token::solid(0xad4146),
    tone: Token::solid(0x245fb9),
    wash: Token::solid(0xdae9fc),
    warm: Token::solid(0xaa5b20),
    warm_fill: Token::solid(0xffe2b7),
    outline: Token::solid(0x384454),
    paper: Token::solid(0xffffff),
    action: Token::solid(0x205cbf),
    action_ink: Token::solid(0xffffff),
    action_hover: Token::solid(0x194895),
};

/// The dark theme.
pub const DARK: Palette = Palette {
    ink: Token::solid(0xf2f5fc),
    muted: Token::solid(0xb9c5d8),
    accent: Token::solid(0x92bbff),
    active: Token::solid(0x294468),
    hover: Token::solid(0x353e4e),
    panel: Token::solid(0x292f39),
    bar: Token::solid(0x20242b),
    bg: Token::solid(0x191d24),
    line: Token::solid(0x444b57),
    positive: Token::solid(0x69d9b1),
    negative: Token::solid(0xff9797),
    tone: Token::solid(0x92befa),
    wash: Token::solid(0x254068),
    warm: Token::solid(0xffba7d),
    warm_fill: Token::solid(0x683d27),
    outline: Token::solid(0xdae4ee),
    paper: Token::solid(0x292f39),
    action: Token::solid(0x92bbff),
    action_ink: Token::solid(0x102444),
    action_hover: Token::solid(0xb4d0ff),
};

/// Family name of the embedded 19-glyph Mac keycap symbol fallback font
/// (`editor/assets/fonts/kbd-symbols.ttf`, subsetted from JetBrains Mono Regular v2.304 under
/// SIL OFL 1.1 and renamed per OFL Section 3 so it never shadows any installed font).
pub const KBD_SYMBOLS_FONT_FAMILY: &str = "F-Office Kbd Symbols";

/// Raw TTF bytes (3,104 bytes) for [`KBD_SYMBOLS_FONT_FAMILY`], covering every macOS/iOS shortcut
/// symbol (`⌘ ⇧ ⌥ ⌃ ⌫ ⌦ ⎋ ⏎ ↩ ⇥ ␣ ← → ↑ ↓ ⇞ ⇟ ↖ ↘`) plus `'m'` (`U+006D`, required by GPUI's
/// `CosmicTextSystem::load_family` acceptance check). Registered only into GPUI's UI
/// `TextSystem`, never into `FontDb` or the document font picker.
pub const KBD_SYMBOLS_FONT_BYTES: &[u8] = include_bytes!("../assets/fonts/kbd-symbols.ttf");

/// All 19 macOS/iOS shortcut keycap symbols carried by [`KBD_SYMBOLS_FONT_BYTES`].
pub const KBD_SYMBOL_CHARS: [char; 19] = [
    '⌘', '⇧', '⌥', '⌃', '⌫', '⌦', '⎋', '⏎', '↩', '⇥', '␣', '←', '→', '↑', '↓', '⇞', '⇟', '↖', '↘',
];

/// UI font fallback chain placing [`KBD_SYMBOLS_FONT_FAMILY`] behind the primary UI font so
/// GPUI resolves Mac keycap symbols cleanly on `wasm32` where no OS system fonts exist.
#[must_use]
pub fn ui_font_fallbacks() -> gpui::FontFallbacks {
    ui_font_fallbacks_with(&[])
}

/// UI font fallback chain placing any active script fallback families from [`crate::i18n::Catalog`]
/// ahead of [`KBD_SYMBOLS_FONT_FAMILY`].
#[must_use]
pub fn ui_font_fallbacks_for(cx: &App) -> gpui::FontFallbacks {
    ui_font_fallbacks_with(crate::i18n::Catalog::global(cx).ui_font_fallbacks())
}

/// Builds a UI font fallback chain with `extra` script fallback families ahead of
/// [`KBD_SYMBOLS_FONT_FAMILY`], deduplicating any repeated family name.
#[must_use]
pub fn ui_font_fallbacks_with(extra: &[String]) -> gpui::FontFallbacks {
    let mut fonts = Vec::with_capacity(extra.len() + 1);
    for family in extra {
        if !family.is_empty()
            && !family.eq_ignore_ascii_case(KBD_SYMBOLS_FONT_FAMILY)
            && !fonts.iter().any(|seen: &String| seen == family)
        {
            fonts.push(family.clone());
        }
    }
    fonts.push(KBD_SYMBOLS_FONT_FAMILY.to_owned());
    gpui::FontFallbacks::from_fonts(fonts)
}

/// Registers UI-only font buffers (for example lazy CJK, Thai, or Arabic UI fallback fonts) into
/// GPUI's `text_system()` ONLY. Never adds them to `FontDb` or the document font picker.
///
/// # Errors
///
/// Returns an error if GPUI's text system rejects the font bytes.
pub fn register_ui_fonts(
    cx: &gpui::App,
    fonts: Vec<std::borrow::Cow<'static, [u8]>>,
) -> anyhow::Result<()> {
    if fonts.is_empty() {
        return Ok(());
    }
    cx.text_system().add_fonts(fonts)
}

/// Registers [`KBD_SYMBOLS_FONT_BYTES`] into GPUI's UI text system once (idempotent).
/// Never adds the font to `FontDb` or the document font picker.
///
/// # Errors
///
/// Returns an error if GPUI's text system rejects the embedded font bytes.
pub fn register_kbd_symbol_font(cx: &gpui::App) -> anyhow::Result<()> {
    if cx
        .text_system()
        .all_font_names()
        .iter()
        .any(|name| name == KBD_SYMBOLS_FONT_FAMILY)
    {
        return Ok(());
    }
    cx.text_system()
        .add_fonts(vec![std::borrow::Cow::Borrowed(KBD_SYMBOLS_FONT_BYTES)])
}

/// The sizes of the chrome, in logical pixels.
pub mod size {
    /// The radius of a card or a popover.
    pub const RADIUS: f32 = 12.0;
    /// The radius of a control.
    pub const RADIUS_CONTROL: f32 = 8.0;
    /// The height of the header row: f-office.org's title row and menu bar (from 6 to 56 pixels)
    /// with 2 pixels under the menu bar's row, so that the toolbar's pill starts 8 pixels under
    /// the menu bar's text. The 40-pixel mark and buttons lie in its middle, from 9 to 49 pixels.
    pub const HEADER: f32 = 58.0;
    /// The height of the unified desktop title bar row (traffic lights / window controls, compact
    /// mark, document title, Save/Print, local AutoSave toggle, Local pill, Files, Theme).
    pub const UNIFIED_TITLEBAR: f32 = 40.0;
    /// The side of the compact F-Office mark inside the unified desktop title bar.
    pub const UNIFIED_MARK: f32 = 22.0;
    /// The text size of the document title inside the unified desktop title bar.
    pub const UNIFIED_TITLE: f32 = 14.0;
    /// The height of the document title field inside the unified desktop title bar.
    pub const UNIFIED_TITLE_ROW: f32 = 26.0;
    /// The side of action icons inside the unified desktop title bar.
    pub const UNIFIED_ICON: f32 = 18.0;
    /// The side of the sync status icon inside the unified desktop title bar.
    pub const UNIFIED_SYNC_ICON: f32 = 16.0;
    /// The space between the slim Linux menu bar row and the toolbar pill below it.
    pub const UNIFIED_MENU_GAP: f32 = 4.0;
    /// The space at each end of the header and between its controls: that of f-office.org's
    /// header on a window wider than 640 pixels (`px-4`, `gap-3`).
    pub const HEADER_GAP: f32 = 12.0;
    /// The padding at each end of the header.
    pub const HEADER_PADDING: f32 = 16.0;
    /// The side of the header's round buttons, such as the theme button (`size-10`).
    pub const HEADER_BUTTON: f32 = 40.0;
    /// The side of the F-Office mark in its 40-pixel box (`size-10` with `p-1`).
    pub const MARK: f32 = 32.0;
    /// The side of the theme button's sun or moon (`size-5`).
    pub const HEADER_ICON: f32 = 20.0;
    /// The text size of the document's title (`text-lg`).
    pub const TITLE: f32 = 18.0;
    /// The height of the header's title row (`text-lg` with `py-0.5`).
    pub const TITLE_ROW: f32 = 28.0;
    /// The height of the menu bar's row under the title (`text-sm` with `py-0.5`).
    pub const MENU_ROW: f32 = 24.0;
    /// The height of the header's pill buttons and of the sync indicator (`h-9`).
    pub const PILL: f32 = 36.0;
    /// The height of the toolbar.
    pub const TOOLBAR: f32 = 40.0;
    /// The height of the horizontal ruler, and the width of the vertical ruler.
    pub const RULER: f32 = 24.0;
    /// The side of an icon button.
    pub const BUTTON: f32 = 28.0;
    /// The side of an icon.
    pub const ICON: f32 = 18.0;
    /// The text size of the controls.
    pub const TEXT: f32 = 14.0;
    /// The text size of the rulers' numbers.
    pub const TEXT_SMALL: f32 = 10.0;
}

/// The theme of the window: what the user chose, and whether the window is dark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChromeTheme {
    /// The user's choice.
    pub mode: ThemeMode,
    /// Whether the window draws the dark theme.
    pub dark: bool,
}

impl Global for ChromeTheme {}

impl ChromeTheme {
    /// The window's theme, or the light theme before any was applied.
    pub fn global(cx: &App) -> ChromeTheme {
        cx.try_global::<ChromeTheme>()
            .copied()
            .unwrap_or(ChromeTheme {
                mode: ThemeMode::System,
                dark: false,
            })
    }

    /// The palette of the window's theme.
    pub fn palette(cx: &App) -> &'static Palette {
        if ChromeTheme::global(cx).dark {
            &DARK
        } else {
            &LIGHT
        }
    }
}

/// Whether a theme choice draws dark on a system with the given appearance.
pub fn is_dark(mode: ThemeMode, appearance: WindowAppearance) -> bool {
    match mode {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::System => match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => true,
            WindowAppearance::Light | WindowAppearance::VibrantLight => false,
        },
    }
}

/// Applies a theme choice: sets the component kit's theme to the editor's colors and sizes, and
/// keeps the choice for the chrome.
pub fn apply(mode: ThemeMode, appearance: WindowAppearance, cx: &mut App) {
    let dark = is_dark(mode, appearance);
    let palette = if dark { &DARK } else { &LIGHT };
    Theme::change(if dark { KitMode::Dark } else { KitMode::Light }, None, cx);
    Theme::update(cx, |theme| paint_kit(theme, palette));
    cx.set_global(ChromeTheme { mode, dark });
}

/// Writes a palette into the component kit's theme.
fn paint_kit(theme: &mut Theme, palette: &Palette) {
    let p = palette;
    let colors = &mut theme.colors;
    colors.background = p.panel.hsla();
    colors.foreground = p.ink.hsla();
    colors.border = p.line.hsla();
    colors.input = p.muted.hsla();
    colors.ring = p.accent.hsla();
    colors.caret = p.ink.hsla();
    colors.selection = p.accent.hsla().opacity(TEXT_SELECTION);
    colors.primary = p.action.hsla();
    colors.primary_hover = p.action_hover.hsla();
    colors.primary_active = p.action_hover.hsla();
    colors.primary_foreground = p.action_ink.hsla();
    colors.secondary = p.panel.hsla();
    colors.secondary_hover = p.hover.hsla();
    colors.secondary_active = p.active.hsla();
    colors.secondary_foreground = p.ink.hsla();
    colors.muted = p.hover.hsla();
    colors.muted_foreground = p.muted.hsla();
    colors.accent = p.hover.hsla();
    colors.accent_foreground = p.ink.hsla();
    colors.popover = p.panel.hsla();
    colors.popover_foreground = p.ink.hsla();
    colors.list_active = p.active.hsla();
    colors.list_active_border = p.accent.hsla();
    colors.list_hover = p.hover.hsla();
    colors.link = p.accent.hsla();
    colors.link_hover = p.accent.hsla();
    colors.link_active = p.accent.hsla();
    colors.danger = p.negative.hsla();
    colors.drop_target = p.active.hsla();
    colors.title_bar = p.bar.hsla();
    colors.title_bar_border = p.line.hsla();
    colors.button_primary = p.action.hsla();
    colors.button_primary_hover = p.action_hover.hsla();
    colors.button_primary_active = p.action_hover.hsla();
    colors.button_primary_foreground = p.action_ink.hsla();
    theme.radius = px(size::RADIUS_CONTROL);
    theme.radius_lg = px(size::RADIUS);
    theme.font_size = px(size::TEXT);
}

/// The opacity of the accent behind the selected text of a field.
const TEXT_SELECTION: f32 = 0.28;

#[cfg(test)]
mod tests {
    use super::is_dark;
    use crate::contract::ThemeMode;
    use gpui::WindowAppearance;

    #[test]
    fn system_follows_the_appearance_and_the_others_do_not() {
        assert!(is_dark(ThemeMode::System, WindowAppearance::Dark));
        assert!(is_dark(ThemeMode::System, WindowAppearance::VibrantDark));
        assert!(!is_dark(ThemeMode::System, WindowAppearance::Light));
        assert!(!is_dark(ThemeMode::Light, WindowAppearance::Dark));
        assert!(is_dark(ThemeMode::Dark, WindowAppearance::Light));
    }
}
