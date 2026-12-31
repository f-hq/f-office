//! Which rows the chrome draws above the document, and how high they are.
//!
//! The title row and the menu row are the header; the command area under them holds the commands
//! in one of the layouts of [`CommandLayout`].

use super::{ChromeConfig, ChromeState};
use crate::theme::size;

/// The space under the command area.
const SPACE_BELOW: f32 = 6.0;

/// The space over the toolbar's strip when no menu row lies over it.
const SPACE_ABOVE_ALONE: f32 = 6.0;

/// The space between the title row and a popover that a button of the row opens.
const POPOVER_GAP: f32 = 4.0;

/// How the command area shows the commands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum CommandLayout {
    /// One strip of controls.
    #[default]
    Toolbar,
}

impl CommandLayout {
    /// The height of the layout's own surface.
    const fn height(self) -> f32 {
        match self {
            CommandLayout::Toolbar => size::TOOLBAR,
        }
    }
}

/// The rows above the document.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TopRows {
    /// The title row, which is the window's title bar in the desktop app.
    pub(super) title: bool,
    /// The menu row with the comments and the editing mode at its end.
    pub(super) menus: bool,
    /// The header's area under a header that the page draws, with the menu bar alone in it.
    pub(super) embedded: bool,
    /// The layout of the command area.
    pub(super) commands: CommandLayout,
}

impl TopRows {
    /// The rows that a configuration and a state draw. Hide the menus takes the whole header
    /// away, or in the desktop app the menu row alone, because its title row is the window's.
    pub(super) fn of(config: &ChromeConfig, state: &ChromeState) -> TopRows {
        let compact = state.view.compact_chrome;
        let title = config.unified_titlebar || (config.header && !compact);
        TopRows {
            title,
            menus: title && config.menu_bar && !compact,
            embedded: !title && !config.header && config.menu_bar && !compact,
            commands: CommandLayout::default(),
        }
    }

    /// Whether the chrome draws a header at all.
    pub(super) fn has_header(self) -> bool {
        self.title || self.embedded
    }

    /// The height of the header.
    pub(super) fn header_height(self) -> f32 {
        if self.embedded {
            return size::HEADER;
        }
        let title = if self.title { size::TITLE_ROW } else { 0.0 };
        let menus = if self.menus { size::MENU_ROW } else { 0.0 };
        title + menus
    }

    /// The space over the command area's surface.
    pub(super) fn space_above_commands(self) -> f32 {
        if self.menus || self.embedded {
            0.0
        } else {
            SPACE_ABOVE_ALONE
        }
    }

    /// The height of the command area with the space over and under its surface.
    pub(super) fn commands_height(self) -> f32 {
        self.space_above_commands() + self.commands.height() + SPACE_BELOW
    }
}

/// The top of a popover that a button of the title row opens.
pub(super) fn popover_top(config: &ChromeConfig) -> f32 {
    let row = if config.header || config.unified_titlebar {
        size::TITLE_ROW
    } else {
        size::HEADER
    };
    row + POPOVER_GAP
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::test_chrome_state;

    fn rows(change: impl FnOnce(&mut ChromeConfig), compact: bool) -> TopRows {
        let mut config = ChromeConfig::full();
        change(&mut config);
        let mut state = test_chrome_state("Plan", None);
        state.view.compact_chrome = compact;
        TopRows::of(&config, &state)
    }

    #[test]
    fn the_full_chrome_is_104_pixels_high() {
        let rows = rows(|_| {}, false);
        assert_eq!(rows.header_height(), 58.0);
        assert_eq!(rows.header_height() + rows.commands_height(), 104.0);
    }

    #[test]
    fn hide_the_menus_keeps_the_title_bar_of_the_desktop_app() {
        assert!(!rows(|_| {}, true).has_header());
        let desktop = rows(|config| config.unified_titlebar = true, true);
        assert!(desktop.title && !desktop.menus);
        assert_eq!(desktop.header_height(), 32.0);
    }

    #[test]
    fn a_page_with_its_own_header_keeps_the_room_for_it() {
        let rows = rows(|config| config.header = false, false);
        assert!(rows.embedded && !rows.menus);
        assert_eq!(rows.header_height(), 58.0);
    }
}
