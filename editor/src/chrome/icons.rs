//! The chrome's icons: Microsoft's Fluent UI System Icons, as the F-Office design system takes
//! them. An icon has a drawing for each size that it shows at, so that its lines stay near one
//! pixel wide, and each drawing is a filled path that the editor carries as text (`icons/fluent.tsv`).
//!
//! The parts of the component library, such as a menu item's check mark or a check box, ask the
//! app for icon files by name. [`IconAssets`] answers those names with an SVG text of the same
//! drawings, so the app that hosts the chrome gives it as its asset source.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;

use gpui::{
    App, AssetSource, Hsla, IntoElement, ParentElement as _, SharedString, Styled as _, div, px,
    svg,
};

use crate::theme::ChromeTheme;

/// An icon of the chrome.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    /// Undo.
    Undo,
    /// Redo.
    Redo,
    /// Print.
    Print,
    /// Save: a floppy disk.
    Save,
    /// Paint format: a brush.
    PaintFormat,
    /// Bold.
    Bold,
    /// Italic.
    Italic,
    /// Underline.
    Underline,
    /// Text color: an A over a bar.
    TextColor,
    /// Increase the font size: an A with an arrow up.
    FontGrow,
    /// Decrease the font size: an A with an arrow down.
    FontShrink,
    /// Highlight color: a marker pen.
    Highlight,
    /// Insert link.
    Link,
    /// Insert image.
    Image,
    /// Align left.
    AlignLeft,
    /// Align center.
    AlignCenter,
    /// Align right.
    AlignRight,
    /// Justify.
    AlignJustify,
    /// Line & paragraph spacing: lines beside arrows up and down.
    LineSpacing,
    /// Numbered list.
    NumberedList,
    /// Bulleted list.
    BulletedList,
    /// Decrease indent.
    IndentDecrease,
    /// Increase indent.
    IndentIncrease,
    /// Clear formatting.
    ClearFormatting,
    /// The borders of table cells: a square with the lines between its four cells.
    Borders,
    /// A chevron that points down: a list opens.
    ChevronDown,
    /// A chevron that points up: Hide the menus.
    ChevronUp,
    /// Three dots in a row: the toolbar's overflow.
    More,
    /// Minus: zoom out.
    Minus,
    /// Plus: zoom in.
    Plus,
    /// A folder: the Files button of the header.
    Folder,
    /// An open folder: Open file button in the unified desktop title bar.
    FolderOpen,
    /// A page with a folded corner: a file on this computer.
    File,
    /// A cloud with a check mark: saved.
    CloudSaved,
    /// Two arrows that go round in a circle: saving.
    CloudSaving,
    /// A cloud with an upward arrow: save to Drive.
    CloudUpload,
    /// A cloud with a cross: not saved.
    CloudError,
    /// A sun: the light theme, as the theme button of f-office.org draws it.
    Sun,
    /// A crescent moon: the dark theme, as the theme button of f-office.org draws it.
    Moon,
    /// A screen: the theme that follows the system.
    Monitor,
    /// A cross: close.
    Close,
    /// A magnifying glass: search.
    Search,
    /// A box with an arrow out of it: open a link.
    OpenLink,
    /// Two sheets: copy.
    Copy,
    /// A pencil: edit.
    Edit,
    /// A link cut in two: remove a link.
    Unlink,
    /// A check mark: a checked menu item or check box.
    Check,
    /// A chevron that points right: a submenu.
    ChevronRight,
    /// A chevron that points left: a submenu that opens to the left.
    ChevronLeft,
    /// A filled triangle that points right: a collapsed heading.
    CaretRight,
    /// A filled triangle in the lower right corner: a heading whose section shows.
    CaretDownRight,
    /// Window maximize: a single square frame.
    WindowMaximize,
    /// Window restore: two overlapping square frames.
    WindowRestore,
    /// A person, a head over shoulders: the Sign in button of the header, as f-office.org's
    /// header draws it.
    Person,
    /// A speech bubble with a pencil: Suggesting.
    Suggest,
    /// A smiling face with a plus: a reaction to a comment.
    AddReaction,
    /// An eye: Viewing.
    Eye,
    /// A speech bubble with lines of text: the review panel.
    Comments,
    /// An object in line with the text.
    WrapInLine,
    /// Text around the box of an object.
    WrapSquare,
    /// Text along the outline of an object.
    WrapTight,
    /// Text into the open parts of an object.
    WrapThrough,
    /// Text above and below an object.
    WrapTopAndBottom,
    /// An object behind the text.
    WrapBehind,
    /// An object in front of the text.
    WrapInFront,
    /// Crop: two corners that overlap.
    Crop,
    /// A clipboard: the paste options.
    Clipboard,
    /// A clipboard with a brush: keep the source formatting.
    PasteSource,
    /// A clipboard with an arrow: merge the formatting.
    PasteMerge,
    /// A clipboard with an A: keep the text only.
    PasteText,
    /// A circle behind a square: insert a shape.
    Shapes,
    /// A rectangle.
    Rectangle,
    /// A rectangle with rounded corners.
    RoundedRectangle,
    /// An oval.
    Oval,
    /// A line.
    Line,
    /// An arrow.
    Arrow,
    /// A box with lines of text.
    TextBox,
    /// A picture in a frame: the styles and the border of a picture.
    PictureStyles,
}

/// A drawing of an icon on a square grid.
#[derive(Clone, Copy, Debug, Default)]
struct Drawing {
    /// The side of the grid, in units: the size in pixels that the drawing is made for.
    grid: u8,
    /// The path that takes the color of the text.
    ink: &'static str,
    /// The path that takes the accent in a large icon; empty for an icon of one color.
    accent: &'static str,
}

impl Drawing {
    fn svg(self, paths: &[&str]) -> String {
        let grid = self.grid;
        let path = paths.concat();
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {grid} {grid}"><path d="{path}"/></svg>"#
        )
    }
}

/// The drawings of the icons by the icon's name, the smallest first: a line of the file holds a
/// name, a grid and the two paths, with a tab between them.
static DRAWINGS: LazyLock<HashMap<&'static str, Vec<Drawing>>> = LazyLock::new(|| {
    let mut drawings: HashMap<&str, Vec<Drawing>> = HashMap::new();
    let lines = include_str!("icons/fluent.tsv").lines();
    for line in lines.filter(|line| !line.starts_with('#')) {
        let mut cells = line.split('\t');
        if let (Some(name), Some(Ok(grid)), Some(ink), Some(accent)) = (
            cells.next(),
            cells.next().map(str::parse),
            cells.next(),
            cells.next(),
        ) {
            let drawing = Drawing { grid, ink, accent };
            drawings.entry(name).or_default().push(drawing);
        }
    }
    drawings
});

/// The side of the icons that the component library draws, in pixels.
const ASKED_SIDE: f32 = 16.0;

impl Icon {
    /// Every icon.
    pub const ALL: [Icon; 78] = [
        Icon::Undo,
        Icon::Redo,
        Icon::Print,
        Icon::Save,
        Icon::PaintFormat,
        Icon::Bold,
        Icon::Italic,
        Icon::Underline,
        Icon::TextColor,
        Icon::FontGrow,
        Icon::FontShrink,
        Icon::Highlight,
        Icon::Link,
        Icon::Image,
        Icon::AlignLeft,
        Icon::AlignCenter,
        Icon::AlignRight,
        Icon::AlignJustify,
        Icon::LineSpacing,
        Icon::NumberedList,
        Icon::BulletedList,
        Icon::IndentDecrease,
        Icon::IndentIncrease,
        Icon::ClearFormatting,
        Icon::Borders,
        Icon::ChevronDown,
        Icon::ChevronUp,
        Icon::More,
        Icon::Minus,
        Icon::Plus,
        Icon::Folder,
        Icon::FolderOpen,
        Icon::File,
        Icon::CloudSaved,
        Icon::CloudSaving,
        Icon::CloudUpload,
        Icon::CloudError,
        Icon::Sun,
        Icon::Moon,
        Icon::Monitor,
        Icon::Close,
        Icon::Search,
        Icon::OpenLink,
        Icon::Copy,
        Icon::Edit,
        Icon::Unlink,
        Icon::Check,
        Icon::ChevronRight,
        Icon::ChevronLeft,
        Icon::CaretRight,
        Icon::CaretDownRight,
        Icon::WindowMaximize,
        Icon::WindowRestore,
        Icon::Person,
        Icon::Suggest,
        Icon::AddReaction,
        Icon::Eye,
        Icon::Comments,
        Icon::WrapInLine,
        Icon::WrapSquare,
        Icon::WrapTight,
        Icon::WrapThrough,
        Icon::WrapTopAndBottom,
        Icon::WrapBehind,
        Icon::WrapInFront,
        Icon::Crop,
        Icon::Clipboard,
        Icon::PasteSource,
        Icon::PasteMerge,
        Icon::PasteText,
        Icon::Shapes,
        Icon::Rectangle,
        Icon::RoundedRectangle,
        Icon::Oval,
        Icon::Line,
        Icon::Arrow,
        Icon::TextBox,
        Icon::PictureStyles,
    ];

    /// Every drawing of the icon, the smallest first.
    fn drawings(self) -> &'static [Drawing] {
        DRAWINGS
            .get(format!("{self:?}").as_str())
            .map_or(&[], Vec::as_slice)
    }

    /// The drawing made for the size nearest to `side`, the smaller of two as near.
    fn drawing(self, side: f32) -> Drawing {
        let far = |drawing: &Drawing| (f32::from(drawing.grid) - side).abs();
        self.drawings()
            .iter()
            .copied()
            .min_by(|one, other| far(one).total_cmp(&far(other)))
            .unwrap_or_default()
    }

    /// The icon as an SVG text, in black: GPUI draws an SVG as a mask in the color of its element.
    pub fn svg(self, side: f32) -> String {
        let drawing = self.drawing(side);
        drawing.svg(&[drawing.ink, drawing.accent])
    }

    /// The icon as an icon of the component kit, such as a menu item's, which the kit draws in
    /// the color of its text.
    pub fn kit_icon(self) -> gpui_component::Icon {
        gpui_component::Icon::default().data(self.svg(ASKED_SIDE).as_bytes())
    }

    /// The icon as an element of the given side in one color.
    pub fn element(self, side: f32, color: Hsla) -> impl IntoElement {
        layer(&self.svg(side), side, color)
    }

    /// The icon in two flat colors, the outline and the accent of a large icon.
    pub fn flat(self, side: f32, cx: &App) -> impl IntoElement {
        let palette = ChromeTheme::palette(cx);
        let drawing = self.drawing(side);
        let accent = layer(&drawing.svg(&[drawing.accent]), side, palette.tone.hsla());
        div()
            .relative()
            .size(px(side))
            .flex_none()
            .child(layer(
                &drawing.svg(&[drawing.ink]),
                side,
                palette.outline.hsla(),
            ))
            .child(accent.absolute().top_0().left_0())
    }
}

/// An SVG text as an element of one color.
fn layer(text: &str, side: f32, color: Hsla) -> gpui::Svg {
    svg()
        .data(text.as_bytes())
        .size(px(side))
        .flex_none()
        .text_color(color)
}

/// The icon files that the component library's parts ask for, and the chrome's icon that answers
/// each.
pub const ASKED_ICONS: [(&str, Icon); 15] = [
    ("icons/check.svg", Icon::Check),
    ("icons/minus.svg", Icon::Minus),
    ("icons/plus.svg", Icon::Plus),
    ("icons/chevron-right.svg", Icon::ChevronRight),
    ("icons/chevron-left.svg", Icon::ChevronLeft),
    ("icons/chevron-down.svg", Icon::ChevronDown),
    ("icons/chevron-up.svg", Icon::ChevronUp),
    ("icons/close.svg", Icon::Close),
    ("icons/search.svg", Icon::Search),
    ("icons/copy.svg", Icon::Copy),
    ("icons/external-link.svg", Icon::OpenLink),
    ("icons/window-minimize.svg", Icon::Minus),
    ("icons/window-maximize.svg", Icon::WindowMaximize),
    ("icons/window-restore.svg", Icon::WindowRestore),
    ("icons/window-close.svg", Icon::Close),
];

/// The asset source of an app that shows the chrome: it answers the icon files of
/// [`ASKED_ICONS`] from the chrome's own icons, and no other file.
#[derive(Clone, Copy, Debug, Default)]
pub struct IconAssets;

impl AssetSource for IconAssets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(ASKED_ICONS
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, icon)| Cow::Owned(icon.svg(ASKED_SIDE).into_bytes())))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(ASKED_ICONS
            .iter()
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| SharedString::new_static(name))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use gpui::AssetSource as _;

    use super::{ASKED_ICONS, Icon, IconAssets};

    #[test]
    fn the_asked_icon_files_are_the_chrome_icons_as_svg() {
        for (name, icon) in ASKED_ICONS {
            let file = IconAssets
                .load(name)
                .expect("the source answers")
                .expect("it has the icon");
            let text = String::from_utf8(file.into_owned()).expect("an SVG is text");
            assert_eq!(text, icon.svg(16.0), "{name}");
            assert!(text.starts_with("<svg "), "{name}");
        }
        assert_eq!(IconAssets.load("icons/eye.svg").expect("it answers"), None);
        let listed = IconAssets.list("icons/").expect("it lists");
        assert_eq!(listed.len(), ASKED_ICONS.len());
        assert_ne!(
            Icon::FolderOpen.svg(16.0),
            Icon::Folder.svg(16.0),
            "Open differs from Files"
        );
    }

    #[test]
    fn an_icon_takes_the_drawing_nearest_to_its_size() {
        let grid = |icon: Icon, side: f32| icon.drawing(side).grid;
        assert_eq!(grid(Icon::ChevronDown, 10.0), 12);
        assert_eq!(grid(Icon::ChevronDown, 16.0), 16);
        assert_eq!(grid(Icon::Folder, 18.0), 16, "the smaller of two as near");
        assert_eq!(grid(Icon::Folder, 20.0), 20);
        assert_eq!(grid(Icon::FontGrow, 18.0), 20, "the only drawing");
    }

    #[test]
    fn every_icon_has_its_drawings_in_order_and_draws_with_plain_paths() {
        let rows = include_str!("icons/fluent.tsv").lines().count() - 2;
        let read: usize = Icon::ALL.map(|icon| icon.drawings().len()).iter().sum();
        assert_eq!(read, rows, "every row is a drawing of an icon");
        for icon in Icon::ALL {
            let drawings = icon.drawings();
            assert!(!drawings.is_empty(), "{icon:?}");
            assert!(drawings.is_sorted_by(|a, b| a.grid < b.grid), "{icon:?}");
            for drawing in drawings {
                assert!(drawing.ink.starts_with('M'), "{icon:?}");
                assert!(
                    drawing.accent.is_empty() || drawing.accent.starts_with('M'),
                    "{icon:?}"
                );
            }
        }
    }
}
