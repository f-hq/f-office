//! What the place of a frame (`w:framePr`) or of a floating table (`w:tblpPr`) is measured
//! from, and where the object lies in that area: the simple types `ST_HAnchor`, `ST_VAnchor`,
//! `ST_XAlign` and `ST_YAlign` of ECMA-376 Part 1, which both elements use. Floating drawings
//! and VML shapes use the same alignment, with the readers of their own formats.

use f_office_xml::enumeration::{Values, own};

use crate::params;

/// What the position of a frame or a floating table is measured from (`ST_HAnchor`,
/// `ST_VAnchor`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Anchor {
    /// The edge of the page.
    Page,
    /// The page margins.
    Margin,
    /// The text: the column across, and the place of the paragraph or the table in the flow
    /// down.
    #[default]
    Text,
}

/// `ST_HAnchor` and `ST_VAnchor`, which have the same names; a missing anchor is the text.
pub(crate) const ANCHOR: &Values<Anchor> = &Values::new(&[
    own("text", Anchor::Text),
    own("margin", Anchor::Margin),
    own("page", Anchor::Page),
]);

/// A horizontal place of `ST_XAlign`, with `inside` and `outside` apart from `left` and
/// `right`, which the mark of a frame tells apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum XAlign {
    Left,
    Center,
    Right,
    Inside,
    Outside,
}

impl XAlign {
    /// The alignment in the area, preserving `inside` and `outside` so layout flips them on
    /// even-numbered pages.
    pub(crate) const fn align(self) -> Align {
        match self {
            Self::Left => Align::Start,
            Self::Center => Align::Center,
            Self::Right => Align::End,
            Self::Inside => Align::Inside,
            Self::Outside => Align::Outside,
        }
    }
}

impl XAlign {
    /// The alignment that an offset across of `twips` names where small offsets stand for
    /// alignments: 0 left, -4 center, -8 right, -12 inside and -16 outside. `None` for every
    /// other offset.
    pub(crate) const fn of_offset_code(twips: i64) -> Option<Self> {
        match twips {
            0 => Some(Self::Left),
            params::CENTER_OFFSET_CODE => Some(Self::Center),
            params::RIGHT_OFFSET_CODE => Some(Self::Right),
            params::INSIDE_OFFSET_CODE => Some(Self::Inside),
            params::OUTSIDE_OFFSET_CODE => Some(Self::Outside),
            _ => None,
        }
    }
}

/// `ST_XAlign`: `inside` aligns to the left on odd pages and right on even pages; `outside`
/// aligns to the right on odd pages and left on even pages.
pub(crate) const X_ALIGN: &Values<XAlign> = &Values::new(&[
    own("left", XAlign::Left),
    own("center", XAlign::Center),
    own("right", XAlign::Right),
    own("inside", XAlign::Inside),
    own("outside", XAlign::Outside),
]);

/// A vertical place of `ST_YAlign`: where the object's own text would lie, or an alignment in
/// its area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum YAlign {
    /// Where the object's text would lie (`inline`).
    Inline,
    /// At the top, in the middle or at the bottom of the area.
    Align(Align),
}

/// `ST_YAlign`: `inside` and `outside` stay apart from `top` and `bottom` because Word encodes
/// each alignment as its own negative twip code (`-4`, `-8`, `-12`, `-16`, `-20`) when anchored
/// to text, and flips `inside`/`outside` on even pages against `page` or `margin`.
pub(crate) const Y_ALIGN: &Values<YAlign> = &Values::new(&[
    own("inline", YAlign::Inline),
    own("top", YAlign::Align(Align::Start)),
    own("center", YAlign::Align(Align::Center)),
    own("bottom", YAlign::Align(Align::End)),
    own("inside", YAlign::Align(Align::Inside)),
    own("outside", YAlign::Align(Align::Outside)),
]);

impl YAlign {
    /// The alignment, or `None` for `inline`.
    pub(crate) const fn align(self) -> Option<Align> {
        match self {
            Self::Inline => None,
            Self::Align(align) => Some(align),
        }
    }

    /// The vertical alignment that an offset down of `twips` names where small negative offsets
    /// stand for alignments ([MS-DOC] `sprmTDyaAbs` and `sprmPDyaAbs`): -4 top, -8 center, -12
    /// bottom, -16 inside and -20 outside. `None` for every other offset.
    pub(crate) const fn of_offset_code(twips: i64) -> Option<Align> {
        match twips {
            params::VERTICAL_TOP_OFFSET_CODE => Some(Align::Start),
            params::VERTICAL_CENTER_OFFSET_CODE => Some(Align::Center),
            params::VERTICAL_BOTTOM_OFFSET_CODE => Some(Align::End),
            params::VERTICAL_INSIDE_OFFSET_CODE => Some(Align::Inside),
            params::VERTICAL_OUTSIDE_OFFSET_CODE => Some(Align::Outside),
            _ => None,
        }
    }
}

/// Where a frame, a floating table or a floating drawing lies in its area when no offset is
/// given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    /// At the start: left or top.
    Start,
    /// In the middle.
    Center,
    /// At the end: right or bottom.
    End,
    /// On the inside edge of facing pages: left or top on right-hand pages, right or bottom on
    /// left-hand pages.
    Inside,
    /// On the outside edge of facing pages: right or bottom on right-hand pages, left or top on
    /// left-hand pages.
    Outside,
}

/// The hand of a page in a bound document: a right-hand page or a left-hand page. The first
/// page of a document takes the hand of its number, with odd numbers on the right, and each
/// page after it, a blank page too, takes the other hand than the page before it. The hand
/// chooses the even header and footer, the side margins of facing pages, the inside and outside
/// edges and the side of change bars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageHand {
    /// A right-hand page, the hand of the odd numbers.
    Right,
    /// A left-hand page, the hand of the even numbers.
    Left,
}

impl PageHand {
    /// The hand of the numbers of the parity of `number`: odd numbers, also below one, on the
    /// right and even numbers on the left.
    pub(crate) const fn of_number(number: i64) -> Self {
        if number % 2 == 0 {
            Self::Left
        } else {
            Self::Right
        }
    }

    /// The hand of the page `places` pages after a page of this hand.
    pub(crate) const fn after(self, places: usize) -> Self {
        match (self, places.is_multiple_of(2)) {
            (hand, true) => hand,
            (Self::Right, false) => Self::Left,
            (Self::Left, false) => Self::Right,
        }
    }
}

impl Align {
    /// The signed twip code that Word uses for this vertical alignment (`[MS-DOC] sprmTDyaAbs`
    /// and `sprmPDyaAbs`), applied directly as a vertical offset when anchored to `text`.
    pub(crate) const fn vertical_offset_code(self) -> f_office_units::Length {
        let twips = match self {
            Self::Start => params::VERTICAL_TOP_OFFSET_CODE,
            Self::Center => params::VERTICAL_CENTER_OFFSET_CODE,
            Self::End => params::VERTICAL_BOTTOM_OFFSET_CODE,
            Self::Inside => params::VERTICAL_INSIDE_OFFSET_CODE,
            Self::Outside => params::VERTICAL_OUTSIDE_OFFSET_CODE,
        };
        f_office_units::Length::from_units(twips * f_office_units::Length::UNITS_PER_TWIP)
    }

    /// Resolves `Inside` and `Outside` to `Start` or `End` for a page of the hand `hand`.
    #[must_use]
    pub(crate) const fn on_page(self, hand: PageHand) -> Self {
        match (self, hand) {
            (Self::Inside, PageHand::Right) | (Self::Outside, PageHand::Left) => Self::Start,
            (Self::Inside, PageHand::Left) | (Self::Outside, PageHand::Right) => Self::End,
            _ => self,
        }
    }
}
