//! The words of a review card for a tracked change of formatting: what it sets or takes away, as
//! the toolbar and the menus name it, such as `Format: Bold` and `Format: Heading 1, Center`.

use gpui::{App, SharedString};

use super::command::style_label_for;
use crate::contract::{Alignment, BuiltInStyle, FormatChange, VerticalAlign};
use crate::i18n::{Arg, MessageKey, t, t_fmt};

/// The words of a card for a change of formatting that changed `formats`: the names of what it
/// changed after `Format:`, or `Format` alone where none of it has a name.
pub(super) fn format_words(formats: &[FormatChange], cx: &App) -> SharedString {
    let names: Vec<String> = formats
        .iter()
        .filter_map(|format| format_name(format, cx))
        .collect();
    if names.is_empty() {
        return t(cx, MessageKey::EditorReviewFormat);
    }
    let text = names.join(", ");
    t_fmt(
        cx,
        MessageKey::EditorReviewFormatOf,
        &[("text", Arg::Str(&text))],
    )
}

/// The name of what `format` changed; none for a property without a name in the editor.
fn format_name(format: &FormatChange, cx: &App) -> Option<String> {
    let name = |key: MessageKey| t(cx, key).to_string();
    let switched = |key: MessageKey, on: bool| {
        if on { name(key) } else { off(&name(key), cx) }
    };
    let with = |key: MessageKey, value: Option<String>| match value {
        Some(value) => format!("{} {value}", name(key)),
        None => name(key),
    };
    Some(match format {
        FormatChange::Bold(on) => switched(MessageKey::EditorCmdBold, *on),
        FormatChange::Italic(on) => switched(MessageKey::EditorCmdItalic, *on),
        FormatChange::Underline(on) => switched(MessageKey::EditorCmdUnderline, *on),
        FormatChange::Strikethrough(on) => switched(MessageKey::EditorCmdStrikethrough, *on),
        FormatChange::VerticalAlign(VerticalAlign::Superscript) => {
            name(MessageKey::EditorCmdSuperscript)
        }
        FormatChange::VerticalAlign(VerticalAlign::Subscript) => {
            name(MessageKey::EditorCmdSubscript)
        }
        FormatChange::VerticalAlign(_) => off(
            &format!(
                "{}/{}",
                name(MessageKey::EditorCmdSuperscript),
                name(MessageKey::EditorCmdSubscript)
            ),
            cx,
        ),
        FormatChange::Font(font) => with(MessageKey::EditorToolbarFont, font.clone()),
        FormatChange::FontSize(size) => with(MessageKey::EditorToolbarFontSize, size.map(points)),
        FormatChange::TextColor => name(MessageKey::EditorToolbarTextColor),
        FormatChange::Highlight => name(MessageKey::EditorToolbarHighlightColor),
        FormatChange::Style(style) => style_words(style.as_deref(), cx),
        FormatChange::Alignment(alignment) => alignment_words((*alignment)?, cx),
        FormatChange::Spacing => name(MessageKey::EditorMenuLineSpacing),
        FormatChange::Indents => name(MessageKey::EditorReviewFormatIndentation),
        FormatChange::List(on) => switched(MessageKey::EditorReviewFormatList, *on),
        FormatChange::Borders => name(MessageKey::EditorMenuBorders),
        FormatChange::TabStops => name(MessageKey::EditorRulerTabStop),
        _ => return None,
    })
}

/// The words for the switch `name` turned off.
fn off(name: &str, cx: &App) -> String {
    t_fmt(
        cx,
        MessageKey::EditorReviewFormatOff,
        &[("text", Arg::Str(name))],
    )
    .to_string()
}

/// The size of `half_points` half points in points.
fn points(half_points: u32) -> String {
    let whole = half_points / 2;
    if half_points.is_multiple_of(2) {
        whole.to_string()
    } else {
        format!("{whole}.5")
    }
}

/// The name of the paragraph style of the ID `style`, or of the default one: a built-in style's
/// as the styles menu shows it, and another's ID.
fn style_words(style: Option<&str>, cx: &App) -> String {
    let Some(style) = style else {
        return style_label_for(BuiltInStyle::Normal, cx).to_string();
    };
    (1..=9)
        .map(BuiltInStyle::Heading)
        .chain([
            BuiltInStyle::Normal,
            BuiltInStyle::Title,
            BuiltInStyle::Subtitle,
            BuiltInStyle::ListBullet,
        ])
        .find(|known| known.id().as_deref() == Some(style))
        .map_or_else(
            || style.to_owned(),
            |known| style_label_for(known, cx).to_string(),
        )
}

/// The name of the alignment `alignment`.
fn alignment_words(alignment: Alignment, cx: &App) -> String {
    let key = match alignment {
        Alignment::Start => MessageKey::EditorAlignLeft,
        Alignment::Center => MessageKey::EditorAlignCenter,
        Alignment::End => MessageKey::EditorAlignRight,
        Alignment::Both => MessageKey::EditorAlignJustified,
        Alignment::ThaiDistribute => MessageKey::EditorAlignThaiDistribute,
    };
    t(cx, key).to_string()
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::format_words;
    use crate::contract::{Alignment, FormatChange, VerticalAlign};

    #[gpui::test]
    fn a_card_names_what_a_change_of_formatting_changed(cx: &mut TestAppContext) {
        let cases = [
            (vec![FormatChange::Bold(true)], "Format: Bold"),
            (vec![FormatChange::Italic(false)], "Format: Italic off"),
            (
                vec![FormatChange::Bold(true), FormatChange::Underline(true)],
                "Format: Bold, Underline",
            ),
            (
                vec![
                    FormatChange::Font(Some("Georgia".to_owned())),
                    FormatChange::FontSize(Some(21)),
                ],
                "Format: Font Georgia, Font size 10.5",
            ),
            (
                vec![FormatChange::VerticalAlign(VerticalAlign::Superscript)],
                "Format: Superscript",
            ),
            (
                vec![
                    FormatChange::Style(Some("Heading2".to_owned())),
                    FormatChange::Alignment(Some(Alignment::Center)),
                ],
                "Format: Heading 2, Center",
            ),
            (
                vec![FormatChange::Style(Some("Clause".to_owned()))],
                "Format: Clause",
            ),
            (vec![FormatChange::Style(None)], "Format: Normal text"),
            (vec![FormatChange::List(true)], "Format: List"),
            (vec![FormatChange::Other], "Format"),
        ];
        cx.update(|cx| {
            for (formats, words) in cases {
                assert_eq!(format_words(&formats, cx).as_ref(), words, "{formats:?}");
            }
        });
    }
}
