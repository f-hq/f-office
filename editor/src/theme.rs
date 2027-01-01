//! The design tokens of the F-Office design system (`docs/design-system/`) in light and dark, and
//! their place in the component kit's theme. A dark window leaves the pages' paper and ink as
//! they are.
//!
//! The editor's window follows the theme that the user chose: Light, Dark, or System, which
//! follows the system's appearance and changes with it.

use gpui::{App, BoxShadow, Global, Hsla, Rgba, WindowAppearance, point, px};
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
    ink: Token::solid(0x0f0e0d),
    muted: Token::solid(0x6a6967),
    accent: Token::solid(0xb23a22),
    active: Token::solid(0xfae9e4),
    hover: Token::solid(0xe7e6e4),
    panel: Token::solid(0xffffff),
    bar: Token::solid(0xfafaf9),
    bg: Token::solid(0xf1f0ef),
    line: Token::solid(0xdfdedc),
    positive: Token::solid(0x28633f),
    negative: Token::solid(0xa4113b),
    tone: Token::solid(0xa9341e),
    wash: Token::solid(0xf8ded6),
    warm: Token::solid(0x865515),
    warm_fill: Token::solid(0xf8e6c6),
    outline: Token::solid(0x393633),
    paper: Token::solid(0xffffff),
    action: Token::solid(0x0f0e0d),
    action_ink: Token::solid(0xfafaf9),
    action_hover: Token::solid(0x32312f),
};

/// The dark theme.
pub const DARK: Palette = Palette {
    ink: Token::solid(0xfafaf9),
    muted: Token::solid(0xa3a2a0),
    accent: Token::solid(0xe8775c),
    active: Token::solid(0x39221c),
    hover: Token::solid(0x242322),
    panel: Token::solid(0x1a1918),
    bar: Token::solid(0x161514),
    bg: Token::solid(0x0f0e0d),
    line: Token::solid(0x32312f),
    positive: Token::solid(0x85cc96),
    negative: Token::solid(0xff8da3),
    tone: Token::solid(0xf38a71),
    wash: Token::solid(0x48251c),
    warm: Token::solid(0xeeb66c),
    warm_fill: Token::solid(0x493117),
    outline: Token::solid(0xdedbd7),
    paper: Token::solid(0x1a1918),
    action: Token::solid(0xfafaf9),
    action_ink: Token::solid(0x0f0e0d),
    action_hover: Token::solid(0xdfdedc),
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

/// The sizes of the chrome, in logical pixels, from `sizePx` and `type` of
/// `docs/design-system/tokens.json` where it has them.
pub mod size {
    /// The radius of a small surface, such as a tag (`small-radius`).
    pub const SMALL_RADIUS: f32 = 3.0;
    /// The radius of a control (`button-radius`).
    pub const RADIUS_CONTROL: f32 = 5.0;
    /// The radius of a toolbar, a menu, a popover or a dialog (`surface-radius`).
    pub const RADIUS: f32 = 8.0;
    /// The height of the title row: the mark, the title, the command search and the document's
    /// state. On the desktop it is the window's title bar.
    pub const TITLE_ROW: f32 = 32.0;
    /// The height of the row under it: the menus, the comments and the editing mode.
    pub const MENU_ROW: f32 = 26.0;
    /// The height of both rows.
    pub const HEADER: f32 = TITLE_ROW + MENU_ROW;
    /// The space at each end of the header and of the toolbar's strip.
    pub const EDGE: f32 = 12.0;
    /// The height of a control in the title row and of the command search.
    pub const TITLE_BUTTON: f32 = 26.0;
    /// The height of a bordered button at the end of the menu row.
    pub const PILL: f32 = 22.0;
    /// The side of the F-Office mark.
    pub const MARK: f32 = 22.0;
    /// The height of the toolbar's strip (`tool-height`).
    pub const TOOLBAR: f32 = 40.0;
    /// The height of the horizontal ruler, and the width of the vertical ruler.
    pub const RULER: f32 = 24.0;
    /// The side of a button of the toolbar (`tool-target`).
    pub const BUTTON: f32 = 30.0;
    /// The height of an item of a list that a button opens (`menu-height`).
    pub const MENU_ITEM: f32 = 32.0;
    /// The side of an icon of the toolbar (`tool-icon`).
    pub const ICON: f32 = 18.0;
    /// The side of an icon in the header, a menu or a pane (`small-icon`).
    pub const SMALL_ICON: f32 = 16.0;
    /// The side of an icon in two flat colors (`large-icon`).
    pub const LARGE_ICON: f32 = 32.0;
    /// The side of the arrow of a button that opens a list.
    pub const ARROW_ICON: f32 = 12.0;
    /// The text size of a control (`control`).
    pub const TEXT: f32 = 13.0;
    /// The text size of a label (`label`).
    pub const LABEL_TEXT: f32 = 12.0;
    /// The text size of a caption (`caption`).
    pub const CAPTION_TEXT: f32 = 11.0;
    /// The text size of the rulers' numbers.
    pub const TEXT_SMALL: f32 = 10.0;
    /// The opacity of a control that is off.
    pub const OFF: f32 = 0.42;
}

/// The shadow under a menu, a popover or a dialog, as the design system's `.popover` has it.
#[must_use]
pub fn surface_shadow() -> Vec<BoxShadow> {
    let shadow = |color: u32, y: f32, blur: f32| BoxShadow {
        color: gpui::rgba(color).into(),
        offset: point(px(0.0), px(y)),
        blur_radius: px(blur),
        spread_radius: px(0.0),
        inset: false,
    };
    // GPUI blurs by a deviation, which is half of CSS's blur radius: 28 and 3 pixels there.
    vec![
        shadow(0x0f0e_0d26, 8.0, 14.0),
        shadow(0x0000_0011, 1.0, 1.5),
    ]
}

/// The shade over the window behind a dialog.
#[must_use]
pub fn backdrop() -> Hsla {
    gpui::rgba(0x0f0e_0d55).into()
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
