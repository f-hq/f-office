//! Where each page sits in the scroll area.

/// CSS pixels in one point: a CSS pixel is 1/96 inch and a point 1/72 inch.
pub const PIXELS_PER_POINT: f64 = 96.0 / 72.0;

/// The gap between two pages, and around the column of pages, in CSS pixels.
pub const GAP: f64 = 12.0;

/// The room between the parts of two pages while the pages show their parts alone, in CSS
/// pixels: a line.
pub(crate) const PART_GAP: f64 = 1.0;

/// A box in CSS pixels, from the top left corner of the scroll area.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// The left edge.
    pub left: f64,
    /// The top edge.
    pub top: f64,
    /// The width.
    pub width: f64,
    /// The height.
    pub height: f64,
}

impl Rect {
    /// The bottom edge.
    #[must_use]
    pub fn bottom(&self) -> f64 {
        self.top + self.height
    }

    /// The right edge.
    #[must_use]
    pub fn right(&self) -> f64 {
        self.left + self.width
    }
}

/// The places of the pages in one centered column with [`GAP`] between and around them, and
/// the size of the scroll area that holds them. Pages that show a part of their height alone
/// stand with their parts [`PART_GAP`] apart, so that the boxes of the whole pages lie over each
/// other.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Places {
    /// Each page's box, in the order of the pages.
    pub(crate) pages: Vec<Rect>,
    /// The part of each page's box that shows: all of it, or the page's part.
    pub(crate) parts: Vec<Rect>,
    /// The width and the height of the scroll area: at least the viewport's width.
    pub(crate) area: (f64, f64),
}

/// The places of pages of `sizes` in points at `zoom`, 1 for 100%, in a viewport
/// `viewport_width` CSS pixels wide, each with the part that shows from its top to its bottom in
/// points, or whole without `parts`.
pub(crate) fn places(
    sizes: &[(f64, f64)],
    parts: &[(f64, f64)],
    zoom: f64,
    viewport_width: f64,
) -> Places {
    let gap = if parts.is_empty() { GAP } else { PART_GAP };
    let scale = zoom * PIXELS_PER_POINT;
    let widest = sizes.iter().map(|size| size.0).fold(0.0, f64::max) * scale;
    let width = viewport_width.max(widest + 2.0 * GAP);
    let mut top = GAP;
    let mut placed = Places {
        pages: Vec::with_capacity(sizes.len()),
        parts: Vec::with_capacity(sizes.len()),
        area: (width, GAP),
    };
    for (index, &(page_width, page_height)) in sizes.iter().enumerate() {
        let (from, to) = parts.get(index).copied().unwrap_or((0.0, page_height));
        let part = Rect {
            left: (width - page_width * scale) / 2.0,
            top,
            width: page_width * scale,
            height: (to - from).max(0.0) * scale,
        };
        placed.pages.push(Rect {
            top: top - from * scale,
            height: page_height * scale,
            ..part
        });
        placed.parts.push(part);
        placed.area.1 = part.bottom() + GAP;
        top = part.bottom() + gap;
    }
    placed
}

impl Places {
    /// The index of the page whose shown part holds the height `y` of the scroll area, or of the
    /// nearest page above it in a gap, or the first page above all pages.
    pub(crate) fn page_at(&self, y: f64) -> usize {
        self.parts
            .iter()
            .rposition(|part| part.top <= y)
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::{GAP, PART_GAP, Rect, places};

    #[test]
    fn stands_the_pages_in_one_centered_column_with_gaps() {
        // Two pages of 72 by 144 points and one of 144 by 72 at 100%: 96 by 192 CSS pixels and
        // 192 by 96.
        let placed = places(
            &[(72.0, 144.0), (144.0, 72.0), (72.0, 144.0)],
            &[],
            1.0,
            400.0,
        );
        let rect = |left, top, width, height| Rect {
            left,
            top,
            width,
            height,
        };
        assert_eq!(
            placed.pages,
            [
                rect(152.0, GAP, 96.0, 192.0),
                rect(104.0, 2.0 * GAP + 192.0, 192.0, 96.0),
                rect(152.0, 3.0 * GAP + 288.0, 96.0, 192.0),
            ]
        );
        assert_eq!(placed.area, (400.0, 4.0 * GAP + 480.0));
    }

    #[test]
    fn widens_the_area_for_a_page_wider_than_the_viewport_with_a_gap_on_each_side() {
        let placed = places(&[(72.0, 72.0)], &[], 2.0, 100.0);
        assert_eq!(placed.area.0, 192.0 + 2.0 * GAP);
        assert_eq!(placed.pages.first().map(|page| page.left), Some(GAP));
    }

    #[test]
    fn stands_the_parts_of_pages_a_line_apart_with_the_rest_of_each_page_out_of_them() {
        // Points from 36 to 72 of the first page and from 18 to 54 of the second, 48 CSS pixels
        // each.
        let placed = places(
            &[(72.0, 144.0); 2],
            &[(36.0, 72.0), (18.0, 54.0)],
            1.0,
            120.0,
        );
        let parts: Vec<(f64, f64)> = placed
            .parts
            .iter()
            .map(|part| (part.top, part.bottom()))
            .collect();
        let second = GAP + 48.0 + PART_GAP;
        assert_eq!(parts, [(GAP, GAP + 48.0), (second, second + 48.0)]);
        let tops: Vec<f64> = placed.pages.iter().map(|page| page.top).collect();
        assert_eq!(tops, [GAP - 48.0, second - 24.0]);
        assert_eq!(placed.area.1, second + 48.0 + GAP);
        assert_eq!(placed.page_at(second - 2.0), 0);
        assert_eq!(placed.page_at(second + 1.0), 1);
    }

    #[test]
    fn finds_the_page_at_a_height_or_the_one_above_a_gap() {
        let placed = places(&[(72.0, 72.0); 3], &[], 1.0, 200.0);
        assert_eq!(placed.page_at(0.0), 0);
        assert_eq!(placed.page_at(GAP + 50.0), 0);
        // In the gap below the first page.
        assert_eq!(placed.page_at(GAP + 96.0 + 1.0), 0);
        assert_eq!(placed.page_at(2.0 * GAP + 96.0 + 1.0), 1);
        assert_eq!(placed.page_at(10_000.0), 2);
    }
}
