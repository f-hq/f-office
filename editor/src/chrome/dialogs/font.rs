//! Word's Font dialog: the font, its style and size, the underline style and the effects of the
//! text that the selection formats. A field that the text holds more than one value of shows
//! empty, and a box of such an effect shows mixed; an apply sets only the formats that the
//! person changed, in one undo step, as Word's dialog leaves a format that the person did not
//! touch.

use gpui::{
    App, Context, Entity, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, Window, div, px,
};
use gpui_component::{
    Sizable as _,
    checkbox::Checkbox,
    input::{Input, InputState},
};

use super::{changed, choice_list, field, focus_field, labeled, set_text, text_of};
use crate::chrome::toolbar::{parse_size, size_text};
use crate::chrome::{ChromeState, EditorShell, tagged};
use crate::contract::{
    EditorCommand, FontChanges, SelectionFormat, Strike, TriState, Underline, VerticalAlign,
};
use crate::i18n::{MessageKey, t};
use crate::theme::ChromeTheme;

/// A choice of the Font style list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontStyle {
    /// Neither bold nor italic.
    Regular,
    /// Italic.
    Italic,
    /// Bold.
    Bold,
    /// Bold and italic.
    BoldItalic,
}

impl FontStyle {
    const ALL: [FontStyle; 4] = [
        FontStyle::Regular,
        FontStyle::Italic,
        FontStyle::Bold,
        FontStyle::BoldItalic,
    ];

    fn label_for(self, cx: &App) -> SharedString {
        let key = match self {
            FontStyle::Regular => MessageKey::EditorDialogFontRegular,
            FontStyle::Italic => MessageKey::EditorCmdItalic,
            FontStyle::Bold => MessageKey::EditorCmdBold,
            FontStyle::BoldItalic => MessageKey::EditorDialogFontBoldItalic,
        };
        t(cx, key)
    }

    /// The style of text whose bold and italic are `bold` and `italic`; none when either is
    /// mixed.
    #[must_use]
    pub fn of(bold: TriState, italic: TriState) -> Option<FontStyle> {
        if bold == TriState::Mixed || italic == TriState::Mixed {
            return None;
        }
        Some(match (bold == TriState::On, italic == TriState::On) {
            (false, false) => FontStyle::Regular,
            (false, true) => FontStyle::Italic,
            (true, false) => FontStyle::Bold,
            (true, true) => FontStyle::BoldItalic,
        })
    }

    const fn bold(self) -> bool {
        matches!(self, FontStyle::Bold | FontStyle::BoldItalic)
    }

    const fn italic(self) -> bool {
        matches!(self, FontStyle::Italic | FontStyle::BoldItalic)
    }
}

/// The kinds of underline of the Underline style list, in Word's order, with their names.
const UNDERLINES: [(Underline, MessageKey); 18] = [
    (Underline::None, MessageKey::CommonNone),
    (Underline::Words, MessageKey::EditorDialogFontUnderlineWords),
    (
        Underline::Single,
        MessageKey::EditorDialogFontUnderlineSingle,
    ),
    (
        Underline::Double,
        MessageKey::EditorDialogFontUnderlineDouble,
    ),
    (Underline::Thick, MessageKey::EditorDialogFontUnderlineThick),
    (
        Underline::Dotted,
        MessageKey::EditorDialogFontUnderlineDotted,
    ),
    (
        Underline::DottedHeavy,
        MessageKey::EditorDialogFontUnderlineDottedHeavy,
    ),
    (Underline::Dash, MessageKey::EditorDialogFontUnderlineDash),
    (
        Underline::DashedHeavy,
        MessageKey::EditorDialogFontUnderlineDashedHeavy,
    ),
    (
        Underline::DashLong,
        MessageKey::EditorDialogFontUnderlineDashLong,
    ),
    (
        Underline::DashLongHeavy,
        MessageKey::EditorDialogFontUnderlineDashLongHeavy,
    ),
    (
        Underline::DotDash,
        MessageKey::EditorDialogFontUnderlineDotDash,
    ),
    (
        Underline::DashDotHeavy,
        MessageKey::EditorDialogFontUnderlineDashDotHeavy,
    ),
    (
        Underline::DotDotDash,
        MessageKey::EditorDialogFontUnderlineDotDotDash,
    ),
    (
        Underline::DashDotDotHeavy,
        MessageKey::EditorDialogFontUnderlineDashDotDotHeavy,
    ),
    (Underline::Wave, MessageKey::EditorDialogFontUnderlineWave),
    (
        Underline::WavyHeavy,
        MessageKey::EditorDialogFontUnderlineWavyHeavy,
    ),
    (
        Underline::WavyDouble,
        MessageKey::EditorDialogFontUnderlineWavyDouble,
    ),
];

/// The formats of the dialog's lists and boxes, each `None` while the text holds more than one
/// value of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct FontFormats {
    style: Option<FontStyle>,
    underline: Option<Underline>,
    strike: Option<Strike>,
    vertical: Option<VerticalAlign>,
    small_caps: Option<bool>,
    caps: Option<bool>,
    hidden: Option<bool>,
}

impl FontFormats {
    /// The formats that the selection format shows.
    fn of(format: &SelectionFormat) -> FontFormats {
        let on = |state: TriState| (state != TriState::Mixed).then_some(state == TriState::On);
        FontFormats {
            style: FontStyle::of(format.bold, format.italic),
            underline: format.underline_kind,
            strike: format.strike_kind,
            vertical: format.vertical_align,
            small_caps: on(format.small_caps),
            caps: on(format.caps),
            hidden: on(format.hidden),
        }
    }
}

/// A box of the dialog's Effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// One line through the text.
    Strikethrough,
    /// Two lines through the text.
    DoubleStrikethrough,
    /// Raised and smaller text.
    Superscript,
    /// Lowered and smaller text.
    Subscript,
    /// Small capitals.
    SmallCaps,
    /// All capitals.
    AllCaps,
    /// Hidden text.
    Hidden,
}

impl Effect {
    /// The boxes of the dialog's two columns of effects, in Word's order.
    const COLUMNS: [&'static [Effect]; 2] = [
        &[
            Effect::Strikethrough,
            Effect::DoubleStrikethrough,
            Effect::Superscript,
            Effect::Subscript,
        ],
        &[Effect::SmallCaps, Effect::AllCaps, Effect::Hidden],
    ];

    /// The box's test name.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Effect::Strikethrough => "font-strikethrough",
            Effect::DoubleStrikethrough => "font-double-strikethrough",
            Effect::Superscript => "font-superscript",
            Effect::Subscript => "font-subscript",
            Effect::SmallCaps => "font-small-caps",
            Effect::AllCaps => "font-all-caps",
            Effect::Hidden => "font-hidden",
        }
    }

    fn label_for(self, cx: &App) -> SharedString {
        let key = match self {
            Effect::Strikethrough => MessageKey::EditorCmdStrikethrough,
            Effect::DoubleStrikethrough => MessageKey::EditorDialogFontDoubleStrikethrough,
            Effect::Superscript => MessageKey::EditorCmdSuperscript,
            Effect::Subscript => MessageKey::EditorCmdSubscript,
            Effect::SmallCaps => MessageKey::EditorDialogFontSmallCaps,
            Effect::AllCaps => MessageKey::EditorDialogFontAllCaps,
            Effect::Hidden => MessageKey::EditorDialogFontHidden,
        };
        t(cx, key)
    }

    /// Whether the box is checked in `formats`; none when the text is mixed.
    fn checked(self, formats: &FontFormats) -> Option<bool> {
        match self {
            Effect::Strikethrough => formats.strike.map(|strike| strike == Strike::Single),
            Effect::DoubleStrikethrough => formats.strike.map(|strike| strike == Strike::Double),
            Effect::Superscript => formats
                .vertical
                .map(|place| place == VerticalAlign::Superscript),
            Effect::Subscript => formats
                .vertical
                .map(|place| place == VerticalAlign::Subscript),
            Effect::SmallCaps => formats.small_caps,
            Effect::AllCaps => formats.caps,
            Effect::Hidden => formats.hidden,
        }
    }

    /// Checks the box, or for `on` of `false` clears it. As in Word, the two strikethroughs,
    /// superscript and subscript, and small caps and all caps each exclude the other: checking
    /// one clears its pair.
    fn set(self, formats: &mut FontFormats, on: bool) {
        let place = |place| if on { place } else { VerticalAlign::Baseline };
        let strike = |strike| if on { strike } else { Strike::None };
        match self {
            Effect::Strikethrough => formats.strike = Some(strike(Strike::Single)),
            Effect::DoubleStrikethrough => formats.strike = Some(strike(Strike::Double)),
            Effect::Superscript => formats.vertical = Some(place(VerticalAlign::Superscript)),
            Effect::Subscript => formats.vertical = Some(place(VerticalAlign::Subscript)),
            Effect::SmallCaps => {
                formats.small_caps = Some(on);
                if on {
                    formats.caps = Some(false);
                }
            }
            Effect::AllCaps => {
                formats.caps = Some(on);
                if on {
                    formats.small_caps = Some(false);
                }
            }
            Effect::Hidden => formats.hidden = Some(on),
        }
    }
}

/// The Font dialog's fields.
pub(super) struct FontForm {
    /// The formats that the dialog opened with, which an apply keeps unless the person changed
    /// them.
    opened: FontFormats,
    /// The formats that the dialog shows.
    shown: FontFormats,
    family: Entity<InputState>,
    /// The family's text when the dialog opened.
    opened_family: SharedString,
    size: Entity<InputState>,
    /// The size's text when the dialog opened.
    opened_size: SharedString,
}

impl FontForm {
    pub(super) fn new(window: &mut Window, cx: &mut Context<EditorShell>) -> FontForm {
        FontForm {
            opened: FontFormats::default(),
            shown: FontFormats::default(),
            family: field(window, cx),
            opened_family: SharedString::default(),
            size: field(window, cx),
            opened_size: SharedString::default(),
        }
    }

    /// The changes of the person in the dialog; an error for a size that Word does not take.
    fn changes(&self, cx: &App) -> Result<FontChanges, ()> {
        let mut changes = FontChanges::default();
        let family = text_of(&self.family, cx);
        if family != self.opened_family && !family.trim().is_empty() {
            changes.family = Some(family.trim().to_owned());
        }
        let size = text_of(&self.size, cx);
        if size != self.opened_size {
            changes.size_half_pt = Some(parse_size(&size).ok_or(())?);
        }
        let (opened, shown) = (self.opened, self.shown);
        if let Some(style) = changed(opened.style, shown.style) {
            let before = opened.style;
            changes.bold =
                (before.map(FontStyle::bold) != Some(style.bold())).then_some(style.bold());
            changes.italic =
                (before.map(FontStyle::italic) != Some(style.italic())).then_some(style.italic());
        }
        changes.underline = changed(opened.underline, shown.underline);
        // The two strikethroughs are two properties of the file, each written only when its
        // box changed.
        let checked = |effect: Effect| changed(effect.checked(&opened), effect.checked(&shown));
        changes.strike = checked(Effect::Strikethrough);
        changes.double_strike = checked(Effect::DoubleStrikethrough);
        changes.vertical_align = changed(opened.vertical, shown.vertical);
        changes.small_caps = changed(opened.small_caps, shown.small_caps);
        changes.caps = changed(opened.caps, shown.caps);
        changes.hidden = changed(opened.hidden, shown.hidden);
        Ok(changes)
    }
}

impl EditorShell {
    pub(super) fn open_font(
        &mut self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let format = &state.format;
        let form = &mut self.dialogs.font;
        form.opened = FontFormats::of(format);
        form.shown = form.opened;
        form.opened_family = format.font_family.clone().unwrap_or_default().into();
        form.opened_size = size_text(format.font_size_half_pt);
        set_text(&form.family, form.opened_family.clone(), window, cx);
        set_text(&form.size, form.opened_size.clone(), window, cx);
        focus_field(&form.family, window, cx);
    }

    pub(super) fn apply_font(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(changes) = self.dialogs.font.changes(cx) else {
            self.dialog_message(t(cx, MessageKey::EditorDialogFontSizeRange), cx);
            return;
        };
        if changes == FontChanges::default() {
            self.close_dialog(window, cx);
            return;
        }
        self.apply_from_dialog(EditorCommand::ChangeFont(changes), window, cx);
    }

    pub(super) fn render_font(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let shown = self.dialogs.font.shown;
        let style_list = choice_list(
            "font-style",
            FontStyle::ALL
                .iter()
                .map(|style| (*style, style.label_for(cx)))
                .collect(),
            shown.style,
            shown
                .style
                .map_or_else(SharedString::default, |style| style.label_for(cx)),
            |shell, style, _, _| shell.dialogs.font.shown.style = Some(style),
            cx,
        );
        let underline_name = UNDERLINES
            .iter()
            .find(|(line, _)| Some(*line) == shown.underline)
            .map_or_else(SharedString::default, |(_, key)| t(cx, *key));
        let underline_list = choice_list(
            "font-underline",
            UNDERLINES
                .iter()
                .map(|(line, key)| (*line, t(cx, *key)))
                .collect(),
            shown.underline,
            underline_name,
            |shell, line, _, _| shell.dialogs.font.shown.underline = Some(line),
            cx,
        );
        let mut columns = div().flex().flex_row().gap_6();
        for column in Effect::COLUMNS {
            let mut boxes = div().flex().flex_col().gap_2();
            for effect in column {
                boxes = boxes.child(self.effect_box(*effect, &shown, cx));
            }
            columns = columns.child(boxes);
        }
        let form = &self.dialogs.font;
        let text_field = |id: &'static str, input: &Entity<InputState>, width: f32| {
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .w(px(width))
                .child(Input::new(input).small())
        };
        let muted = ChromeTheme::palette(cx).muted.hsla();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(labeled(
                t(cx, MessageKey::EditorToolbarFont),
                text_field("font-family", &form.family, 200.0),
                cx,
            ))
            .child(labeled(
                t(cx, MessageKey::EditorDialogFontStyle),
                style_list,
                cx,
            ))
            .child(labeled(
                t(cx, MessageKey::EditorMenuSize),
                text_field("font-size", &form.size, 96.0),
                cx,
            ))
            .child(labeled(
                t(cx, MessageKey::EditorDialogFontUnderlineStyle),
                underline_list,
                cx,
            ))
            .child(
                div()
                    .text_color(muted)
                    .child(t(cx, MessageKey::EditorDialogFontEffects)),
            )
            .child(columns)
            .into_any_element()
    }

    /// The box of `effect`, checked as `shown` has it, or mixed.
    fn effect_box(&self, effect: Effect, shown: &FontFormats, cx: &mut Context<Self>) -> gpui::Div {
        let checked = effect.checked(shown);
        tagged(
            effect.id(),
            Checkbox::new(effect.id())
                .label(effect.label_for(cx))
                .checked(checked == Some(true))
                .indeterminate(checked.is_none())
                .on_click(cx.listener(move |shell, on: &bool, _, cx| {
                    effect.set(&mut shell.dialogs.font.shown, *on);
                    cx.notify();
                })),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Effect, FontFormats, FontStyle};
    use crate::contract::{Strike, TriState, VerticalAlign};

    #[test]
    fn bold_and_italic_give_the_font_style() {
        assert_eq!(
            FontStyle::of(TriState::Off, TriState::Off),
            Some(FontStyle::Regular)
        );
        assert_eq!(
            FontStyle::of(TriState::On, TriState::On),
            Some(FontStyle::BoldItalic)
        );
        assert_eq!(FontStyle::of(TriState::Mixed, TriState::On), None);
    }

    #[test]
    fn an_effect_clears_its_pair_as_in_word() {
        let mut formats = FontFormats::default();
        Effect::DoubleStrikethrough.set(&mut formats, true);
        Effect::Strikethrough.set(&mut formats, true);
        assert_eq!(formats.strike, Some(Strike::Single));
        Effect::Subscript.set(&mut formats, true);
        assert_eq!(formats.vertical, Some(VerticalAlign::Subscript));
        Effect::Subscript.set(&mut formats, false);
        assert_eq!(formats.vertical, Some(VerticalAlign::Baseline));
        Effect::AllCaps.set(&mut formats, true);
        Effect::SmallCaps.set(&mut formats, true);
        assert_eq!(
            (formats.small_caps, formats.caps),
            (Some(true), Some(false))
        );
    }
}
