//! The status pills at the bottom left of the document view: the word count, "N words", or "M of
//! N words" with a selection, as Word's status bar says it, whose click opens the Word count
//! dialog; and beside it Insert or Overtype, whose click switches between the two.

use gpui::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, div, px,
};
use gpui_component::tooltip::Tooltip;

use super::command::Command;
use super::menus::enabled;
use super::{ChromeState, EditorShell, WordCountStatus};
use crate::contract::EditorCommand;
use crate::i18n::{Arg, MessageKey, is_rtl, t, t_fmt};
use crate::theme::{ChromeTheme, size};

/// A count with a comma between each group of three digits, as Word writes counts in English.
pub fn grouped(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// The pill's English text.
#[cfg(test)]
pub fn pill_text(words: WordCountStatus) -> SharedString {
    let total = words.document.words;
    let noun = if total == 1 { "word" } else { "words" };
    match words.selection {
        Some(selection) => format!("{} of {} {noun}", grouped(selection.words), grouped(total)),
        None => format!("{} {noun}", grouped(total)),
    }
    .into()
}

/// The pill's localized text.
#[must_use]
pub fn pill_text_for(words: WordCountStatus, cx: &gpui::App) -> SharedString {
    let total = words.document.words;
    match words.selection {
        Some(selection) => t_fmt(
            cx,
            MessageKey::EditorPillWordsSelected,
            &[
                ("selected", Arg::Uint(selection.words)),
                ("total", Arg::Uint(total)),
            ],
        ),
        None => t_fmt(
            cx,
            MessageKey::EditorPillWords,
            &[("count", Arg::Uint(total))],
        ),
    }
}

impl EditorShell {
    /// The pills that the state and the chrome's configuration leave, in one row; none when
    /// neither shows.
    pub(super) fn render_status_pills(
        &self,
        state: &ChromeState,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let words = (state.view.show_word_count_pill).then(|| {
            let open = Command::Editor(EditorCommand::OpenWordCount);
            let text = pill_text_for(state.words, cx);
            self.status_pill("word-count-pill", text, open, cx)
                .into_any_element()
        });
        let typing = self.render_overtype_pill(state, cx);
        if words.is_none() && typing.is_none() {
            return None;
        }
        let row = div().absolute().bottom(px(16.0)).flex().items_center();
        let row = if is_rtl(cx) {
            row.right(px(16.0)).flex_row_reverse()
        } else {
            row.left(px(16.0)).flex_row()
        };
        Some(
            row.gap_2()
                .children(words)
                .children(typing)
                .into_any_element(),
        )
    }

    /// Whether the status pills stand below the undo toast.
    pub(super) fn shows_status_pills(&self, state: &ChromeState, cx: &App) -> bool {
        state.view.show_word_count_pill || self.shows_overtype(state, cx)
    }

    /// Whether the person can switch to Overtype: Viewing types nothing.
    fn shows_overtype(&self, state: &ChromeState, cx: &App) -> bool {
        let toggle = Command::Editor(EditorCommand::ToggleOvertype);
        self.available(&toggle, cx) && enabled(&toggle, state)
    }

    /// The pill that says Insert or Overtype, as Word's status bar does, filled in Overtype.
    fn render_overtype_pill(
        &self,
        state: &ChromeState,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.shows_overtype(state, cx) {
            return None;
        }
        let palette = ChromeTheme::palette(cx);
        let on = state.view.overtype;
        let says = if on {
            MessageKey::EditorPillOvertype
        } else {
            MessageKey::EditorPillInsert
        };
        let toggle = Command::Editor(EditorCommand::ToggleOvertype);
        let hint = t(cx, MessageKey::EditorPillOvertypeHint);
        let mut pill = self
            .status_pill("overtype-pill", t(cx, says), toggle, cx)
            .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx));
        if on {
            pill = pill
                .bg(palette.active.hsla())
                .border_color(palette.accent.hsla());
        }
        Some(pill.into_any_element())
    }

    /// A pill with `text`, whose click runs `command` where the chrome offers it. The page below
    /// it takes no press there.
    fn status_pill(
        &self,
        id: &'static str,
        text: SharedString,
        command: Command,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = ChromeTheme::palette(cx);
        let clickable = self.available(&command, cx);
        let mut pill = div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .occlude()
            .px_3()
            .py_1()
            .rounded(px(size::RADIUS))
            .border_1()
            .border_color(palette.line.hsla())
            .bg(palette.panel.hsla())
            .shadow(crate::theme::surface_shadow())
            .whitespace_nowrap()
            .text_size(px(size::LABEL_TEXT))
            .child(text);
        if clickable {
            pill = pill
                .cursor_pointer()
                .hover(|style| style.bg(palette.hover.hsla()))
                .on_click(cx.listener(move |shell, _, window, cx| {
                    shell.run(command.clone(), window, cx);
                    // The next key types, wherever the keyboard was.
                    if matches!(command, Command::Editor(EditorCommand::ToggleOvertype)) {
                        shell.focus_document(window, cx);
                    }
                }));
        }
        pill
    }
}

#[cfg(test)]
mod tests {
    use super::{WordCountStatus, grouped, pill_text};
    use crate::contract::WordCount;

    #[test]
    fn counts_group_their_digits_in_threes() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(1_234_567), "1,234,567");
    }

    #[test]
    fn the_pill_says_words_or_m_of_n_words() {
        let count = |words| {
            let mut count = WordCount::default();
            count.words = words;
            count
        };
        let document = WordCountStatus {
            document: count(1204),
            selection: None,
        };
        assert_eq!(pill_text(document).as_ref(), "1,204 words");
        let one = WordCountStatus {
            document: count(1),
            selection: None,
        };
        assert_eq!(pill_text(one).as_ref(), "1 word");
        let selected = WordCountStatus {
            document: count(1204),
            selection: Some(count(12)),
        };
        assert_eq!(pill_text(selected).as_ref(), "12 of 1,204 words");
    }
}
