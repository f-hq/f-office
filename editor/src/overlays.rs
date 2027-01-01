//! The overlays of the viewport, painted over the pages in the frame that paints them: the marks
//! of the text of the open comments, of the edit session's search matches, of the other people's selections and of the selection,
//! the underline of the input method's composition, the other people's carets, the caret, and
//! the dotted table guide of a table line drag, as Word draws it.
//!
//! A mark lies under the text, as Google Docs's selection does: the mark's color, and over it
//! the page ink of the pixels of its page's drawing under the mark, both in the box of those
//! pixels, so that the text stays sharp and in its place. Black and grey text so keep their color
//! on the mark, as the multiply blend of the Tier 1 viewer's marks gives, which GPUI does not
//! have. The page ink of a mark covers its own pixels alone and is kept while a mark covers them,
//! so that a selection or a match makes no ink of the rest of the page.
//!
//! Every box comes from the viewer core: the selection's and the caret's from its frame, the
//! comments', the matches' and the other people's selections' from its boxes of their text
//! ranges, the other people's carets from its caret boxes of their places, and the composition's
//! from its boxes of the composed text in the display document, the document with the composition
//! in it that the pages show while the input method composes. A remote caret does not blink, so
//! that the reader always tells their own caret apart, and while its name flag is hidden it has a
//! small square at its top, as Google Docs draws it.

use std::sync::Arc;

use f_office_docs::{Rect, TextRange};
use gpui::{Corners, Hsla, Pixels, Point, RenderImage, Window, fill, px, rgb};

use crate::presence::{SELECTION_TINT, SQUARE_CORNER, square_of};
use crate::theme::{LIGHT, Palette};
use crate::viewport::Viewport;
use crate::viewport::paint::window_bounds;

/// The width of the caret, in CSS pixels.
const CARET_WIDTH: f64 = 2.0;

/// The height of the underline of the input method's composition, in CSS pixels.
const COMPOSITION_LINE: f64 = 2.0;

/// The opacity of a mark on a page that shows only its page preview, which has no page ink, so
/// that the text shows through.
const MARK_WITHOUT_INK_OPACITY: f32 = 0.4;

/// The length of a dot of the table guide and of the gap after it, in CSS pixels.
const GUIDE_DOT: f64 = 1.0;

/// The most dots of the table guide, more than a line across any window has.
const GUIDE_DOTS: usize = 8192;

/// The opacity of the palette's color over the cells of a tracked row, so that the page and its
/// text show through.
const TRACKED_CELLS_TINT: f32 = 0.16;

/// The colors of the overlays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayColors {
    /// A mark of the selection.
    pub selection: Hsla,
    /// A mark of a match of the search.
    pub found: Hsla,
    /// The mark of the current match of the search.
    pub current_found: Hsla,
    /// The caret and the underline of the composition.
    pub caret: Hsla,
    /// The fill of the cells of a row that a tracked change inserted.
    pub inserted_cells: Hsla,
    /// The fill of the cells of a row that a tracked change deleted.
    pub deleted_cells: Hsla,
}

impl OverlayColors {
    /// The light colors of the Tier 1 viewer's marks, with a black caret, and the fills of
    /// tracked rows of the light palette.
    #[must_use]
    pub fn light() -> Self {
        Self::of(&LIGHT)
    }

    /// The colors of the Tier 1 viewer's marks, with a black caret, and the fills of tracked
    /// rows in the success and the error colors of `palette`, tinted over the page.
    #[must_use]
    pub fn of(palette: &Palette) -> Self {
        Self {
            selection: rgb(0x00a8_c7fa).into(),
            found: rgb(0x00fd_e293).into(),
            current_found: rgb(0x00f9_ab00).into(),
            caret: rgb(0x0000_0000).into(),
            inserted_cells: palette.positive.hsla().opacity(TRACKED_CELLS_TINT),
            deleted_cells: palette.negative.hsla().opacity(TRACKED_CELLS_TINT),
        }
    }
}

/// What a mark marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    /// A cell of a table row that a tracked change inserted (`w:trPr/w:ins`).
    InsertedCell,
    /// A cell of a table row that a tracked change deleted (`w:trPr/w:del`).
    DeletedCell,
    /// The text of an open comment, in its author's fill as `0xRRGGBB`.
    Comment {
        /// The fill.
        color_rgb: u32,
    },
    /// A match of the search.
    Found,
    /// The current match of the search.
    CurrentFound,
    /// Another person's selection, in their color as `0xRRGGBB`, tinted to
    /// [`SELECTION_TINT`] over the page.
    Remote {
        /// The person's color.
        color_rgb: u32,
    },
    /// The selection.
    Selection,
}

/// Another person's caret: its box in the viewport, its square while its name flag is hidden,
/// and the person's color.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RemoteCaret {
    /// The caret's box relative to the viewport's top left corner, [`CARET_WIDTH`] wide, in CSS
    /// pixels.
    pub bar: Rect,
    /// The square at its top while its flag is hidden.
    pub square: Option<Rect>,
    /// The person's color as `0xRRGGBB`.
    pub color_rgb: u32,
}

impl RemoteCaret {
    /// The caret of the caret box `caret`, a box of no width in the viewport, with its square
    /// when `flag_hidden`.
    #[must_use]
    pub fn of(caret: Rect, color_rgb: u32, flag_hidden: bool) -> Self {
        Self {
            bar: Rect {
                width: CARET_WIDTH,
                ..caret
            },
            square: flag_hidden.then(|| {
                let (left, top, size) = square_of(caret.left, caret.top);
                Rect {
                    left,
                    top,
                    width: size,
                    height: size,
                }
            }),
            color_rgb,
        }
    }
}

/// One mark: its box in the viewport, its kind, and the page ink of the pixels under it with
/// their box in the viewport, when its page has a drawing.
#[derive(Clone)]
pub struct Mark {
    /// The mark's box relative to the viewport's top left corner, in CSS pixels.
    pub place: Rect,
    /// What it marks.
    pub kind: MarkKind,
    ink: Option<(Rect, Arc<RenderImage>)>,
}

/// What the marks of a frame mark besides the selected text.
#[derive(Clone, Copy, Debug, Default)]
pub struct MarksOf<'a> {
    /// Boxes of the viewport that the marks fill, such as the cells of tracked rows, each with
    /// its kind.
    pub fills: &'a [(Rect, MarkKind)],
    /// The text ranges that the marks mark, each with its kind.
    pub ranges: &'a [(TextRange, MarkKind)],
    /// The boxes in the viewport of the selected table cells, which the marks of the selection
    /// fill in place of the selected text, when whole cells are selected.
    pub selected_cells: Option<&'a [Rect]>,
}

/// The overlays of one frame, in the viewport's CSS pixels.
#[derive(Clone, Default)]
pub struct Overlays {
    /// The marks, in the order of their paint: the cells of tracked rows, the comments, the
    /// matches, the other people's selections, then the selection.
    pub marks: Vec<Mark>,
    /// The underlines of the composition.
    pub composition: Vec<Rect>,
    /// The other people's carets, in the order of their paint: the most recently active last.
    pub remote_carets: Vec<RemoteCaret>,
    /// The caret, while it shows.
    pub caret: Option<Rect>,
    /// The table guide, while a table line drag lasts: a line across the viewport, painted
    /// dotted in the caret's color.
    pub table_guide: Option<Rect>,
}

impl Overlays {
    /// The overlays of the pages near the viewport: the marks of the boxes of `fills`, the
    /// cells of tracked rows, then of the text ranges of `ranges`, each with its kind, in their
    /// order (the comments, the matches, then the other people's selections), and of the
    /// selection, or of the boxes of `selected_cells` when whole table cells are selected, the
    /// underline of `composition`, the composed text in the display document, and the caret
    /// when `caret_shown`. The page ink that no mark of the frame uses goes.
    pub fn collect(
        viewport: &mut Viewport,
        marks_of: MarksOf<'_>,
        composition: Option<TextRange>,
        caret_shown: bool,
    ) -> Self {
        let near: Vec<usize> = viewport
            .frame()
            .map(|frame| frame.pages.iter().map(|shown| shown.index).collect())
            .unwrap_or_default();
        let mut marks: Vec<(usize, Rect, MarkKind)> = Vec::new();
        let mut mark = |viewport: &Viewport, place: Rect, kind: MarkKind| {
            if let Some(page) = page_under(viewport, &near, place) {
                marks.push((page, place, kind));
            }
        };
        for &(place, kind) in marks_of.fills {
            mark(viewport, place, kind);
        }
        for &(range, kind) in marks_of.ranges {
            for place in viewport.range_boxes(range) {
                mark(viewport, place, kind);
            }
        }
        let selection = marks_of
            .selected_cells
            .map_or_else(|| viewport.selection_boxes(), <[Rect]>::to_vec);
        for place in selection {
            mark(viewport, place, MarkKind::Selection);
        }
        let marks = marks
            .into_iter()
            .map(|(page, place, kind)| Mark {
                place,
                kind,
                ink: viewport.drawing_box(page).and_then(|drawing_box| {
                    viewport.drawings_mut().mark_ink(page, drawing_box, place)
                }),
            })
            .collect();
        viewport.drawings_mut().retire_unused_inks();
        let composition = composition.map_or_else(Vec::new, |range| {
            viewport
                .range_boxes(range)
                .into_iter()
                .map(|line| Rect {
                    top: line.bottom() - COMPOSITION_LINE,
                    height: COMPOSITION_LINE,
                    ..line
                })
                .collect()
        });
        let caret = viewport
            .caret_box()
            .filter(|_| caret_shown)
            .map(|rect| Rect {
                width: CARET_WIDTH,
                ..rect
            });
        Self {
            marks,
            composition,
            remote_carets: Vec::new(),
            caret,
            table_guide: None,
        }
    }

    /// Paints the overlays over the pages of a viewport whose top left corner is `origin`.
    pub fn paint(&self, window: &mut Window, origin: Point<Pixels>, colors: OverlayColors) {
        for mark in &self.marks {
            let color = match mark.kind {
                MarkKind::InsertedCell => colors.inserted_cells,
                MarkKind::DeletedCell => colors.deleted_cells,
                MarkKind::Comment { color_rgb } => rgb(color_rgb).into(),
                MarkKind::Found => colors.found,
                MarkKind::CurrentFound => colors.current_found,
                MarkKind::Remote { color_rgb } => {
                    Hsla::from(rgb(color_rgb)).opacity(SELECTION_TINT)
                }
                MarkKind::Selection => colors.selection,
            };
            let bounds = window_bounds(origin, mark.place);
            match &mark.ink {
                Some((covered, ink)) => {
                    let covered = window_bounds(origin, *covered);
                    window.paint_quad(fill(covered, color));
                    // A failed upload leaves the mark over the text.
                    let _ = window.paint_image(
                        covered,
                        covered,
                        Corners::default(),
                        ink.clone(),
                        0,
                        false,
                    );
                }
                // A remote tint lets the text through already.
                None if matches!(mark.kind, MarkKind::Remote { .. }) => {
                    window.paint_quad(fill(bounds, color));
                }
                None => window.paint_quad(fill(bounds, color.opacity(MARK_WITHOUT_INK_OPACITY))),
            }
        }
        for &line in &self.composition {
            window.paint_quad(fill(window_bounds(origin, line), colors.caret));
        }
        for caret in &self.remote_carets {
            let color = Hsla::from(rgb(caret.color_rgb));
            window.paint_quad(fill(window_bounds(origin, caret.bar), color));
            if let Some(square) = caret.square {
                let corner = px(SQUARE_CORNER as f32);
                window.paint_quad(fill(window_bounds(origin, square), color).corner_radii(
                    Corners {
                        top_left: px(0.0),
                        top_right: corner,
                        bottom_right: corner,
                        bottom_left: px(0.0),
                    },
                ));
            }
        }
        if let Some(caret) = self.caret {
            window.paint_quad(fill(window_bounds(origin, caret), colors.caret));
        }
        if let Some(guide) = self.table_guide {
            for dot in dots(guide) {
                window.paint_quad(fill(window_bounds(origin, dot), colors.caret));
            }
        }
    }
}

/// The dots of the line `line`, a box of the viewport: dots of [`GUIDE_DOT`] along its longer
/// side with gaps of the same length, from its start.
fn dots(line: Rect) -> impl Iterator<Item = Rect> {
    let across = line.width >= line.height;
    let length = if across { line.width } else { line.height };
    std::iter::successors(Some(0.0), |from| Some(from + 2.0 * GUIDE_DOT))
        .take_while(move |from| *from < length)
        .take(GUIDE_DOTS)
        .map(move |from| {
            let dot = GUIDE_DOT.min(length - from);
            if across {
                Rect {
                    left: line.left + from,
                    width: dot,
                    ..line
                }
            } else {
                Rect {
                    top: line.top + from,
                    height: dot,
                    ..line
                }
            }
        })
}

/// The page among `near` whose box holds the middle of `place`, a box of the viewport.
fn page_under(viewport: &Viewport, near: &[usize], place: Rect) -> Option<usize> {
    let middle = (
        place.left + place.width / 2.0,
        place.top + place.height / 2.0,
    );
    near.iter().copied().find(|&page| {
        viewport.page_part_box(page).is_some_and(|page_box| {
            (page_box.left..=page_box.right()).contains(&middle.0)
                && (page_box.top..=page_box.bottom()).contains(&middle.1)
        })
    })
}
