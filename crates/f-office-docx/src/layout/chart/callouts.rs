//! The tails of a drawn chart's data labels in the shape of a callout (`c15:spPr`): the point of
//! the chart at which a tail ends ([`LabelTip`]), and the label's box with its tail
//! ([`callout_items`]).

use f_office_drawingml::custom::{CustomGeometry, LiteralPath, LiteralStep};
use f_office_drawingml::shape::{Geometry, ShapeLook};
use f_office_drawingml::theme::ShapeTheme;
use f_office_paint::{Item, Point};
use f_office_units::scale::DRAWING_WHOLE;
use f_office_units::{Edges, Length};

use super::bars::BarSpans;
use super::{BarDirection, ValueAxis};
use crate::chart::{Decimal, LabelTail};
use crate::layout::decisions;
use crate::params::{CHART_CALLOUT_ADJUSTS, CHART_CALLOUT_BAR_DEPTH, CHART_CALLOUT_TAIL_PARTS};
use crate::quirks::Quirks;

/// The point of the chart at which the tail of a data label ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LabelTip {
    /// One point wherever the label stands.
    At(Point),
    /// The middle of a side of a stacked bar's segment, by the place of the label.
    Segment(SegmentTip),
}

/// The segment of a stacked bar, at whose sides the tail of its label ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SegmentTip {
    /// The segment's box.
    pub(super) segment: Edges<Length>,
    /// The direction of the bar.
    pub(super) direction: BarDirection,
    /// Whether the left or top end of the segment, and its right or bottom end, touch no other
    /// segment.
    pub(super) free: [bool; 2],
}

/// The middle between `low` and `high`.
fn middle(low: Length, high: Length) -> Length {
    low + (high - low).div_toward_zero(2)
}

/// The middle of `rect`.
fn center(rect: Edges<Length>) -> Point {
    Point {
        x: middle(rect.left, rect.right),
        y: middle(rect.top, rect.bottom),
    }
}

impl LabelTip {
    /// The point for a label whose box is `label` and which stands `moved` across and down from its
    /// automatic place.
    pub(super) fn point(self, label: Edges<Length>, moved: Point) -> Point {
        match self {
            Self::At(point) => point,
            Self::Segment(segment) => segment.point(center(label), moved),
        }
    }

    /// The point of an area's label at `x`: at the height of the area's own point `point`, or
    /// in a stack, which gives none, in the middle `middle` of the area's band, where the label
    /// stands.
    pub(super) fn in_area(x: Length, (middle, point): (Length, Option<Length>)) -> Self {
        Self::At(Point {
            x,
            y: point.unwrap_or(middle),
        })
    }

    /// The point of a clustered bar whose middle line ends at `end`, in the direction
    /// `direction` and as long as `reach` from there back to its base: on that line,
    /// [`CHART_CALLOUT_BAR_DEPTH`] inside the end, or the end itself in a bar that is not longer.
    pub(super) fn in_bar(end: Point, direction: BarDirection, reach: Length) -> Self {
        let depth = CHART_CALLOUT_BAR_DEPTH;
        let inward = if reach > depth {
            depth
        } else if -reach > depth {
            -depth
        } else {
            Length::ZERO
        };
        Self::At(match direction {
            BarDirection::Up => Point {
                y: end.y + inward,
                ..end
            },
            BarDirection::Right => Point {
                x: end.x + inward,
                ..end
            },
        })
    }

    /// The point of a 3-D bar whose front is `front` and whose label's place is `end`: as in a
    /// flat bar ([`Self::in_bar`]), and for a stacked one a long side of its front.
    pub(super) fn of_front(
        (end, front): (Point, Edges<Length>),
        direction: BarDirection,
        stacked: bool,
    ) -> Self {
        if stacked {
            return Self::Segment(SegmentTip {
                segment: front,
                direction,
                free: [false; 2],
            });
        }
        // The base is the side of the front that lies farther from the end.
        let (low, high, at) = match direction {
            BarDirection::Up => (front.top, front.bottom, end.y),
            BarDirection::Right => (front.left, front.right, end.x),
        };
        let base = if high - at > at - low { high } else { low };
        Self::in_bar(end, direction, base - at)
    }

    /// The point of the bar of `(series, category)` with the value `value` on `axis`, which runs
    /// in the direction `direction` in the plot area `plot` and across it over `run`. `None` when
    /// a value has no place.
    pub(super) fn of_bar(
        (axis, direction, plot): (&ValueAxis, BarDirection, Edges<Length>),
        (spans, place, value): (&BarSpans, (i64, i64), Decimal),
        (first, last): (Length, Length),
    ) -> Option<Self> {
        let span = direction.values(plot);
        let (from, to) = spans.endpoints(place, (axis.crossing, value))?;
        let (base, end) = (axis.along(span, from)?, axis.along(span, to)?);
        let across = middle(first, last);
        let free = match spans {
            BarSpans::Clustered => {
                let end_point = match direction {
                    BarDirection::Up => Point { x: across, y: end },
                    BarDirection::Right => Point { x: end, y: across },
                };
                return Some(Self::in_bar(end_point, direction, base - end));
            }
            BarSpans::Stacked(segments) => segments.free_ends(place)?,
        };
        let [base_free, end_free] = free;
        let (low, high, free) = if base < end {
            (base, end, [base_free, end_free])
        } else {
            (end, base, [end_free, base_free])
        };
        let segment = match direction {
            BarDirection::Up => Edges {
                left: first,
                top: low,
                right: last,
                bottom: high,
            },
            BarDirection::Right => Edges {
                left: low,
                top: first,
                right: high,
                bottom: last,
            },
        };
        Some(Self::Segment(SegmentTip {
            segment,
            direction,
            free,
        }))
    }
}

impl SegmentTip {
    /// The point for a label whose middle is `label`: the middle of an end that touches no other
    /// segment when the label's middle lies beyond it, else the middle of a long side. A label
    /// stands by itself over the middle between the two, so that its move `moved` tells to which
    /// it is nearer. Without a move to either it is the left or the top one.
    fn point(self, label: Point, moved: Point) -> Point {
        let Edges {
            left,
            top,
            right,
            bottom,
        } = self.segment;
        let Point { x, y } = center(self.segment);
        let [low_free, high_free] = self.free;
        match self.direction {
            BarDirection::Up if low_free && label.y < top => Point { x, y: top },
            BarDirection::Up if high_free && label.y > bottom => Point { x, y: bottom },
            BarDirection::Up if moved.x > Length::ZERO => Point { x: right, y },
            BarDirection::Up => Point { x: left, y },
            BarDirection::Right if low_free && label.x < left => Point { x: left, y },
            BarDirection::Right if high_free && label.x > right => Point { x: right, y },
            BarDirection::Right if moved.y > Length::ZERO => Point { x, y: bottom },
            BarDirection::Right => Point { x, y: top },
        }
    }
}

/// Where the tail `tail` of a label whose box is `rect` ends: where it writes, or at the point
/// `tip`. `None` without a tail: for a point in the box, and for a label whose point is not known.
fn tail_end(tail: LabelTail, rect: Edges<Length>, tip: Option<Point>) -> Option<Point> {
    let written = match tail {
        LabelTail::Written(shares) => shares,
        LabelTail::Point => {
            return tip.filter(|tip| {
                !(rect.left..=rect.right).contains(&tip.x)
                    || !(rect.top..=rect.bottom).contains(&tip.y)
            });
        }
    };
    let middle = center(rect);
    let [across, down] = CHART_CALLOUT_ADJUSTS;
    let [x, y] = written;
    let part = |side: Length, share: i64| Some(side.checked_mul(share)?.div_round(DRAWING_WHOLE));
    Some(Point {
        x: middle.x + part(rect.right - rect.left, x.unwrap_or(across))?,
        y: middle.y + part(rect.bottom - rect.top, y.unwrap_or(down))?,
    })
}

/// The outline of the preset `wedgeRectCallout` in the box `rect` with its tail to `tip`: the
/// rectangle from its top left corner, with the tail on the side that the tip lies beyond the
/// most for the box's form. The tail leaves the side between two of its
/// [`CHART_CALLOUT_TAIL_PARTS`], in the half toward the tip.
fn callout_outline(rect: Edges<Length>, tip: Point) -> Option<Geometry> {
    let middle = center(rect);
    let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
    let (across, down) = (tip.x - middle.x, tip.y - middle.y);
    let wide = |a: Length, b: Length| i128::from(a.units()) * i128::from(b.units());
    let upright = wide(down, width).abs() > wide(across, height).abs();
    let (parts, [low, high]) = CHART_CALLOUT_TAIL_PARTS;
    let roots = |side: Length, toward: Length| {
        let [near, far] = if toward > Length::ZERO { high } else { low };
        let root = |part: i64| Some(side.checked_mul(part)?.div_round(parts).units());
        Some([root(near)?, root(far)?])
    };
    let ([x1, x2], [y1, y2]) = (roots(width, across)?, roots(height, down)?);
    let (right, bottom) = (width.units(), height.units());
    let tip = [(tip.x - rect.left).units(), (tip.y - rect.top).units()];
    // The sides clockwise from the top left corner, each with the ends of a tail on it.
    let sides = [
        ([0, 0], [[x1, 0], [x2, 0]], upright && down <= Length::ZERO),
        (
            [right, 0],
            [[right, y1], [right, y2]],
            !upright && across > Length::ZERO,
        ),
        (
            [right, bottom],
            [[x2, bottom], [x1, bottom]],
            upright && down > Length::ZERO,
        ),
        (
            [0, bottom],
            [[0, y2], [0, y1]],
            !upright && across <= Length::ZERO,
        ),
    ];
    let mut points = Vec::new();
    for (corner, [start, end], tailed) in sides {
        points.push(corner);
        if tailed {
            points.extend([start, tip, end]);
        }
    }
    let mut steps: Vec<_> = points.into_iter().map(LiteralStep::Line).collect();
    *steps.first_mut()? = LiteralStep::Move([0, 0]);
    steps.push(LiteralStep::Close);
    CustomGeometry::from_literal_paths(vec![LiteralPath {
        size: [right, bottom],
        steps,
        filled: true,
        stroked: true,
    }])
    .map(Geometry::Custom)
}

/// The fill and the outline of a label's box `rect` in the look `look` with the tail `tail` to
/// the point `tip`, or `None` for a plain rectangle ([`tail_end`]).
pub(super) fn callout_items(
    (look, tail): (&ShapeLook, LabelTail),
    (rect, tip): (Edges<Length>, Option<Point>),
    (theme, quirks): (&ShapeTheme, &Quirks),
) -> Option<Vec<Item>> {
    let mut shape = look.clone();
    shape.geometry = callout_outline(rect, tail_end(tail, rect, tip)?)?;
    let paint = |color| decisions::translucent_paint(quirks, color);
    let fill = look.fill(theme).map(paint);
    let line = (look.line(theme)).map(|(rgb, opacity, width)| (paint((rgb, opacity)), width));
    let drawn = shape
        .drawn_with_theme(
            theme,
            rect,
            fill.map(|fill| fill.color),
            line.map(|(line, width)| (line.color, width)),
            &[1],
        )
        .ok()?;
    let filled = drawn.fill.map(|item| match fill {
        Some(fill) => fill.layered_item(item),
        None => item,
    });
    let lined = drawn.line.into_iter().map(|item| match line {
        Some((line, _)) => line.layered_item(item),
        None => item,
    });
    Some(filled.into_iter().chain(lined).collect())
}

#[cfg(test)]
mod tests {
    use f_office_drawingml::shape::{Geometry, ShapeLook};
    use f_office_paint::{Item, PathCommand, Point, Rgb};
    use f_office_units::{Edges, Length};

    use super::super::BarDirection;
    use super::{LabelTip, SegmentTip, tail_end};
    use crate::chart::LabelTail;

    /// A length of `tenths` of a point.
    fn tenths(tenths: i64) -> Length {
        Length::from_units(tenths * Length::UNITS_PER_POINT / 10)
    }

    /// The point at `x` and `y` tenths of a point.
    fn at(x: i64, y: i64) -> Point {
        Point {
            x: tenths(x),
            y: tenths(y),
        }
    }

    /// The box with these sides in tenths of a point.
    fn rect([left, top, right, bottom]: [i64; 4]) -> Edges<Length> {
        Edges {
            left: tenths(left),
            top: tenths(top),
            right: tenths(right),
            bottom: tenths(bottom),
        }
    }

    #[test]
    fn puts_the_tip_inside_the_end_of_a_bar_that_is_longer_than_its_depth() {
        let (up, right) = (BarDirection::Up, BarDirection::Right);
        for (direction, reach, tip) in [
            // A column's base lies below its end, and a negative one's above.
            (up, 145, at(1_000, 1_144)),
            (up, 144, at(1_000, 1_000)),
            (up, -145, at(1_000, 856)),
            (up, -144, at(1_000, 1_000)),
            // A bar's base lies left of its end, and a negative one's right.
            (right, -145, at(856, 1_000)),
            (right, 145, at(1_144, 1_000)),
        ] {
            assert_eq!(
                LabelTip::in_bar(at(1_000, 1_000), direction, tenths(reach)),
                LabelTip::At(tip)
            );
        }
    }

    #[test]
    fn puts_the_tip_of_a_3d_bar_on_its_end_side_or_on_a_long_side_of_its_front() {
        let front = rect([100, 100, 200, 500]);
        let clustered = LabelTip::of_front((at(150, 100), front), BarDirection::Up, false);
        assert_eq!(clustered, LabelTip::At(at(150, 244)));
        let stacked = LabelTip::of_front((at(150, 300), front), BarDirection::Up, true);
        // A label above the front keeps to the sides.
        let above = rect([160, 0, 180, 20]);
        assert_eq!(stacked.point(above, at(20, -300)), at(200, 300));
    }

    #[test]
    fn puts_the_tip_of_a_segment_on_the_nearer_side_or_on_a_free_end() {
        let tip = |direction, free, (x, y): (i64, i64)| {
            let label = rect([x - 10, y - 5, x + 10, y + 5]);
            let segment = rect([100, 100, 200, 300]);
            LabelTip::Segment(SegmentTip {
                segment,
                direction,
                free,
            })
            .point(label, at(x - 150, y - 200))
        };
        let (up, right) = (BarDirection::Up, BarDirection::Right);
        let (both, none) = ([true; 2], [false; 2]);
        for (direction, free, label, point) in [
            (up, both, (120, 150), at(100, 200)),
            (up, both, (180, 150), at(200, 200)),
            // Over the middle, the left side wins.
            (up, both, (150, 150), at(100, 200)),
            (up, both, (151, 150), at(200, 200)),
            (up, both, (180, 99), at(150, 100)),
            (up, both, (180, 301), at(150, 300)),
            (up, none, (180, 99), at(200, 200)),
            (up, [true, false], (180, 301), at(200, 200)),
            (right, both, (150, 150), at(150, 100)),
            (right, both, (150, 200), at(150, 100)),
            (right, both, (150, 250), at(150, 300)),
            (right, both, (99, 250), at(100, 200)),
            (right, both, (201, 250), at(200, 200)),
            (right, none, (201, 250), at(150, 300)),
        ] {
            assert_eq!(tip(direction, free, label), point, "{label:?}");
        }
    }

    #[test]
    fn ends_a_tail_at_its_point_or_where_it_writes_and_leaves_out_one_to_a_point_inside() {
        let label = rect([100, 100, 300, 200]);
        let end = |tail, tip| tail_end(tail, label, tip);
        let out = at(400, 50);
        assert_eq!(end(LabelTail::Point, Some(out)), Some(out));
        assert_eq!(end(LabelTail::Point, Some(at(300, 200))), None);
        assert_eq!(end(LabelTail::Point, None), None);
        // Half the width right of the middle, and as far below it as the preset says.
        let written = LabelTail::Written([Some(50_000), None]);
        let below = Length::from_units(tenths(1_000).units() * 625 / 1_000 / 10);
        let middle = at(200, 150);
        assert_eq!(
            end(written, Some(out)),
            Some(Point {
                x: middle.x + tenths(100),
                y: middle.y + below,
            })
        );
    }

    #[test]
    fn leaves_a_side_of_the_label_between_two_twelfths_toward_the_tip() {
        // A label 24 pt wide and 12 pt high has twelfths of 2 and 1 pt.
        let label = rect([0, 0, 240, 120]);
        let outline = |tip| {
            let mut look = ShapeLook::plain(Geometry::Rect, Some(Rgb::BLACK), None);
            look.geometry = super::callout_outline(label, tip).unwrap();
            let items = look.items(label, Some(Rgb::BLACK), None, &[1]).unwrap();
            let Some(Item::Path(path)) = items.first() else {
                panic!("a callout is a path");
            };
            (path.commands.iter())
                .flat_map(PathCommand::points)
                .collect::<Vec<_>>()
        };
        let (left_top, right_top) = (at(0, 0), at(240, 0));
        let (right_bottom, left_bottom) = (at(240, 120), at(0, 120));
        for (tip, place, [start, end]) in [
            (at(200, -90), 1, [at(140, 0), at(200, 0)]),
            (at(40, -90), 1, [at(40, 0), at(100, 0)]),
            // Farther across than up, but farther up for the form of the label.
            (at(320, -60), 1, [at(140, 0), at(200, 0)]),
            (at(400, 100), 2, [at(240, 70), at(240, 100)]),
            (at(200, 300), 3, [at(200, 120), at(140, 120)]),
            (at(-200, 20), 4, [at(0, 50), at(0, 20)]),
        ] {
            let mut expected = vec![left_top, right_top, right_bottom, left_bottom];
            expected.splice(place..place, [start, tip, end]);
            let drawn = outline(tip);
            assert_eq!(drawn.get(..7), Some(expected.as_slice()), "{tip:?}");
        }
    }
}
