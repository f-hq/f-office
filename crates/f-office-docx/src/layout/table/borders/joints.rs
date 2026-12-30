//! The joints of a table's lines where a side of a cell's border with more than one line meets
//! another side: which junction squares and which pieces of lines between them the joint
//! inks. Two sides that draw the same lines **nest**: each line turns the joint and meets the
//! line of the other side at the same depth. Two sides that differ meet with one side **over**:
//! its lines run through the joint, and the other side's lines stop at its edge.

use f_office_paint::{Point, Rgb};
use f_office_units::{Edges, Length};

use super::{DrawnLine, Junction};
use crate::props::Border;

/// A line of a joint's side, across the side: its top and bottom for a horizontal side, its
/// left and right edges for a vertical one, with its color.
type Band = ((Length, Length), Rgb);

/// The arms of a joint: whether its horizontal side runs on past the joint's box to the left
/// and to the right, and its vertical side up and down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Arms {
    across: [bool; 2],
    down: [bool; 2],
}

/// A rectangle that a joint inks, in its line's color: a piece of a line down where `down`, else
/// of a line across.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ink {
    edges: Edges<Length>,
    color: Rgb,
    down: bool,
}

/// A joint of a horizontal and a vertical side of a row's lines, one of them of more than one
/// line: the numbers of the two sides, the joint's box from the first line to the last of each
/// side, the rectangles of the box that the joint inks, each in its line's color, the
/// horizontal side's first, and the pieces in which its lines draw it where each line draws
/// what the joint inks of it as one piece. `starting` holds the lines down that start their row
/// in the joint and run on below it, `runs_to_head` whether their pieces of the joint run on to
/// their heads, `across_first` whether the lines across draw their pieces of the joint with
/// their own first pieces, and `crossings` whether the joint keeps a square at each crossing of
/// two of its lines, where a side is dashed or has more than two lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Joint {
    sides: (usize, usize),
    edges: Edges<Length>,
    inked: Vec<Ink>,
    pieces: Vec<Ink>,
    starting: Vec<Band>,
    runs_to_head: bool,
    across_first: bool,
    crossings: bool,
}

impl Joint {
    /// Whether the joint's box holds `b`.
    fn holds(&self, b: Edges<Length>) -> bool {
        contains(self.edges, b)
    }

    /// The color of the first rectangle that the joint inks over all of `b`, if any.
    fn ink(&self, b: Edges<Length>) -> Option<Rgb> {
        self.inked
            .iter()
            .find(|ink| contains(ink.edges, b))
            .map(|ink| ink.color)
    }

    /// Whether the junction square `square` is one of a crossing of the joint's two sides in its
    /// box.
    fn crosses_at(&self, square: &Junction) -> bool {
        square.sides == (Some(self.sides.0), Some(self.sides.1)) && self.holds(square.edges)
    }

    /// The pieces in which the joint's lines draw it where each draws what the joint inks of it
    /// as one piece, as junction squares drawn once in their lines' colors; where
    /// `across_first`, the pieces of the lines across are drawn by those lines' first pieces,
    /// which run on through them. Each line down that starts its row in the joint runs on down
    /// to `foot`, where the row's content starts, where that lies below the joint: where
    /// `runs_to_head`, its piece where it reaches the joint's foot, else a head from the joint's
    /// foot. The pieces of the lines down come first at their places.
    fn line_pieces(&self, foot: Option<Length>) -> Vec<Junction> {
        let foot = foot.filter(|&foot| foot > self.edges.bottom);
        let mut out: Vec<Junction> = self
            .pieces
            .iter()
            .map(|piece| self.square_of(piece, foot))
            .collect();
        // What the joint inks beyond its pieces still cuts the lines down, undrawn.
        out.extend(self.undrawn_inks());
        if let Some(foot) = foot {
            let heads = self.heads(&out, foot);
            out.extend(heads);
        }
        out
    }

    /// The square of the joint's piece `piece`: where `runs_to_head`, the piece of a line down
    /// that starts its row in the joint runs on from the joint's foot down to `foot`, and where
    /// `across_first`, a piece of a line across is not drawn.
    fn square_of(&self, piece: &Ink, foot: Option<Length>) -> Junction {
        let mut edges = piece.edges;
        if let Some(foot) = foot
            && self.runs_to_head
            && piece.down
            && edges.bottom == self.edges.bottom
            && self.starts(edges)
        {
            edges.bottom = foot;
        }
        let mut square = piece_square(edges, piece.color, piece.down);
        if self.across_first && !piece.down {
            square.count = 0;
        }
        square
    }

    /// Whether the line down at the left and right edges of `edges` starts its row in the joint.
    fn starts(&self, edges: Edges<Length>) -> bool {
        self.starting
            .iter()
            .any(|&((left, right), _)| (left, right) == (edges.left, edges.right))
    }

    /// The squares, not drawn, of what the joint inks beyond its pieces.
    fn undrawn_inks(&self) -> impl Iterator<Item = Junction> + '_ {
        self.inked
            .iter()
            .filter(|ink| {
                !self
                    .pieces
                    .iter()
                    .any(|piece| contains(piece.edges, ink.edges))
            })
            .map(|ink| Junction {
                count: 0,
                ..piece_square(ink.edges, ink.color, ink.down)
            })
    }

    /// The heads, from the joint's foot down to `foot`, of the lines down that start their row
    /// in the joint and that no head of `squares` already runs on to `foot`.
    fn heads(&self, squares: &[Junction], foot: Length) -> Vec<Junction> {
        let reached = |(left, right): (Length, Length)| {
            squares.iter().any(|square| {
                square.head
                    && (square.edges.left, square.edges.right) == (left, right)
                    && square.edges.bottom == foot
            })
        };
        self.starting
            .iter()
            .filter(|&&(band, _)| !reached(band))
            .map(|&((left, right), color)| {
                let head = Edges {
                    left,
                    top: self.edges.bottom,
                    right,
                    bottom: foot,
                };
                piece_square(head, color, true)
            })
            .collect()
    }
}

/// A piece of a joint's line as a junction square drawn once in `color`, which belongs to no
/// side's joint; a piece of a line down (`down`) is drawn before the other squares at its place,
/// as a line's head is.
fn piece_square(edges: Edges<Length>, color: Rgb, down: bool) -> Junction {
    Junction {
        edges,
        color,
        count: 1,
        sides: (None, None),
        piece: None,
        dash: None,
        head: down,
    }
}

/// The junction squares `squares` of a row where each line of a joint of `joints` whose sides
/// are solid and have at most two lines draws what the joint inks of it as one piece
/// (`CompoundJointPieces::Lines`): the
/// squares of the crossings of the joint's two sides in its box give way to the joint's pieces,
/// with the heads of its lines down to `foot`, where the row's content starts
/// ([`Joint::line_pieces`]).
pub(super) fn with_line_pieces(
    squares: Vec<Junction>,
    joints: &[Joint],
    foot: Option<Length>,
) -> Vec<Junction> {
    let drawn: Vec<&Joint> = joints.iter().filter(|joint| !joint.crossings).collect();
    let mut out: Vec<Junction> = squares
        .into_iter()
        .filter(|square| !drawn.iter().any(|joint| joint.crosses_at(square)))
        .collect();
    out.extend(drawn.iter().flat_map(|joint| joint.line_pieces(foot)));
    out
}

/// Whether `outer` holds all of `inner`.
fn contains(outer: Edges<Length>, inner: Edges<Length>) -> bool {
    outer.left <= inner.left
        && inner.right <= outer.right
        && outer.top <= inner.top
        && inner.bottom <= outer.bottom
}

/// The lines of one side of a cell's border among a row's lines: its number, its border, and
/// its lines.
struct Side<'l> {
    number: usize,
    border: Border,
    lines: Vec<&'l DrawnLine>,
}

/// The sides of `lines`, each with the lines that carry its number, in the order of their
/// first lines. A line without a side belongs to none.
fn sides(lines: &[DrawnLine]) -> Vec<Side<'_>> {
    let mut out: Vec<Side<'_>> = Vec::new();
    for line in lines {
        let Some((number, border)) = line.side else {
            continue;
        };
        match out.iter_mut().find(|side| side.number == number) {
            Some(side) => side.lines.push(line),
            None => out.push(Side {
                number,
                border,
                lines: vec![line],
            }),
        }
    }
    out
}

/// The joints of the horizontal lines `horizontal` and the vertical lines `vertical` of a row,
/// where a side of more than one line meets another side, a dashed one too where `dashed`. A
/// vertical line whose left edge and top are in `above` runs on from the row above.
pub(super) fn joints(
    horizontal: &[DrawnLine],
    vertical: &[DrawnLine],
    above: &[Point],
    dashed: bool,
) -> Vec<Joint> {
    let down = sides(vertical);
    sides(horizontal)
        .iter()
        .flat_map(|across| {
            down.iter()
                .filter_map(|side| joint(across, side, above, dashed))
        })
        .collect()
}

/// Whether the lines of `side` are drawn as dashes.
fn dashed(side: &Side<'_>) -> bool {
    side.lines.iter().any(|line| line.dash.is_some())
}

/// The joint of the horizontal side `across` and the vertical side `down`, where one of them
/// has more than one line, neither has lines that touch nor, unless `with_dashes`, is dashed,
/// each side's lines run over the same length, and both run over the whole box where their
/// lines cross. A side runs on in an arm where its lines reach past the box by more than the
/// box's size along them, or, up, where a line runs on from the row above (`above`).
fn joint(across: &Side<'_>, down: &Side<'_>, above: &[Point], with_dashes: bool) -> Option<Joint> {
    let dashes = (dashed(across), dashed(down));
    if !can_join((across, down), dashes, with_dashes) {
        return None;
    }
    let h = across.lines.first()?.edges;
    let v = down.lines.first()?.edges;
    let rows = even_bands(across, false)?;
    let columns = even_bands(down, true)?;
    let edges = box_of(&rows, &columns)?;
    let runs_on = down.lines.iter().any(|line| {
        above.contains(&Point {
            x: line.edges.left,
            y: line.edges.top,
        })
    });
    let arms = arms_of((h, v), edges, runs_on)?;
    let nests = across.border.draws_like(&down.border);
    let over_across = !nests && across_over(arms, edges, dashes);
    let inked = if nests {
        nested(&rows, &columns, arms, edges)
    } else {
        over(&rows, &columns, over_across, edges)
    };
    // The lines down run on through their pieces of the joint to their heads at a corner of
    // sides that nest, and where the side down is over.
    let corner = arms.across.contains(&false) && arms.down.contains(&false);
    let runs_to_head = if nests { corner } else { !over_across };
    let pieces = joint_pieces(
        &inked,
        (nests, over_across),
        (arms, corner),
        (edges, h.right),
        rows.first()?.1,
    );
    let starting = if v.top >= edges.top && arms.down[1] {
        columns
    } else {
        Vec::new()
    };
    // At the bottom-left corner, where the side across is over and starts and the side down
    // ends, each line across draws the joint with its first piece.
    let across_first = over_across && arms.across == [false, true] && arms.down == [true, false];
    Some(Joint {
        sides: (across.number, down.number),
        edges,
        inked,
        pieces,
        starting,
        runs_to_head,
        across_first,
        crossings: keeps_crossings((across, down), dashes),
    })
}

/// Whether the sides `across` and `down` can make a joint: one of them has more than one line,
/// neither has lines that touch, and, unless `with_dashes`, neither is dashed (`dashes`).
fn can_join(
    (across, down): (&Side<'_>, &Side<'_>),
    dashes: (bool, bool),
    with_dashes: bool,
) -> bool {
    (across.lines.len() >= 2 || down.lines.len() >= 2)
        && !across.border.touches()
        && !down.border.touches()
        && (with_dashes || dashes == (false, false))
}

/// Whether the joint of the sides `across` and `down` keeps a square at each crossing of two of
/// its lines: where a side is dashed (`dashes`) or has more than two lines.
fn keeps_crossings((across, down): (&Side<'_>, &Side<'_>), dashes: (bool, bool)) -> bool {
    dashes != (false, false) || across.border.lines().len() > 2 || down.border.lines().len() > 2
}

/// The bands of the lines of `side` in order, each with its color: their tops and bottoms for a
/// side across, their left and right edges for a side down (`down`). None where the side has no
/// line or its lines do not all run over the same length.
fn even_bands(side: &Side<'_>, down: bool) -> Option<Vec<Band>> {
    let along = |e: Edges<Length>| {
        if down {
            (e.top, e.bottom)
        } else {
            (e.left, e.right)
        }
    };
    let band = |e: Edges<Length>| {
        if down {
            (e.left, e.right)
        } else {
            (e.top, e.bottom)
        }
    };
    let first = along(side.lines.first()?.edges);
    if side.lines.iter().any(|line| along(line.edges) != first) {
        return None;
    }
    let mut bands: Vec<Band> = side
        .lines
        .iter()
        .map(|line| (band(line.edges), line.color))
        .collect();
    bands.sort_unstable_by_key(|&(band, _)| band);
    Some(bands)
}

/// The box of a joint from the first to the last of its bands `rows` across and `columns` down;
/// none without a band.
fn box_of(rows: &[Band], columns: &[Band]) -> Option<Edges<Length>> {
    Some(Edges {
        left: columns.first()?.0.0,
        top: rows.first()?.0.0,
        right: columns.last()?.0.1,
        bottom: rows.last()?.0.1,
    })
}

/// The arms of the joint whose box is `edges`, of lines across that run over `h` and lines down
/// that run over `v`, where a line down runs on from the row above where `runs_on`. None where
/// a side does not run over the whole box or has no arm.
fn arms_of(
    (h, v): (Edges<Length>, Edges<Length>),
    edges: Edges<Length>,
    runs_on: bool,
) -> Option<Arms> {
    if h.left > edges.left || h.right < edges.right || v.top > edges.top || v.bottom < edges.bottom
    {
        return None;
    }
    let (wide, high) = (edges.width(), edges.height());
    let arms = Arms {
        across: [h.left < edges.left - wide, h.right > edges.right + wide],
        down: [
            v.top < edges.top - high || runs_on,
            v.bottom > edges.bottom + high,
        ],
    };
    (arms.across != [false; 2] && arms.down != [false; 2]).then_some(arms)
}

/// The pieces in which the lines of a joint draw what it inks (`inked`): of two sides that
/// nest, [`nested_pieces`] in the color `across` of the side across; of two sides that differ,
/// where the side across is over (`over_across`) and runs on through the joint, past as far
/// from the box's left edge as it is thick (`h_right`, the right edge of its lines), each of its
/// lines' pieces that wide; else what the joint inks.
fn joint_pieces(
    inked: &[Ink],
    (nests, over_across): (bool, bool),
    (arms, corner): (Arms, bool),
    (edges, h_right): (Edges<Length>, Length),
    across: Rgb,
) -> Vec<Ink> {
    let right = edges.left + edges.height();
    if nests {
        nested_pieces(inked, arms, corner, across)
    } else if over_across && arms.across == [true; 2] && right < h_right {
        inked
            .iter()
            .map(|ink| Ink {
                edges: Edges { right, ..ink.edges },
                ..*ink
            })
            .collect()
    } else {
        inked.to_vec()
    }
}

/// The pieces in which the lines of a joint of two sides that draw the same lines draw what it
/// inks (`inked`, from [`nested`]): at a corner, where both sides end in the joint, the piece of
/// each line of both sides in its color; else, at a T or a cross, those of the side that runs
/// on through the joint, the side down at a cross, in the color `across` of the side across,
/// where a rectangle that both arms of a line ink alike, or that a line of the other side inks
/// too, is drawn once.
fn nested_pieces(inked: &[Ink], arms: Arms, corner: bool, across: Rgb) -> Vec<Ink> {
    if corner {
        return inked.to_vec();
    }
    let down = arms.down == [true; 2];
    let mut out: Vec<Ink> = Vec::new();
    for ink in inked.iter().filter(|ink| ink.down == down) {
        let ink = Ink {
            color: across,
            ..*ink
        };
        if !out.contains(&ink) {
            out.push(ink);
        }
    }
    out
}

/// For each of `count` lines of a side, counted from its first end, the depth of the line
/// from each end of the side whose quarter claims it: from the first end where `first` is set
/// and the line lies nearer to that end, from the last end likewise, and the middle line of an
/// odd count from both.
fn claims(count: usize, first: bool, last: bool) -> Vec<[Option<usize>; 2]> {
    (0..count)
        .map(|index| {
            let (from_first, from_last) = (index + 1, count - index);
            let to_first = first && (!last || from_first <= from_last);
            let to_last = last && (!first || from_last <= from_first);
            [to_first.then_some(from_first), to_last.then_some(from_last)]
        })
        .collect()
}

/// The inked rectangles of a joint of two sides that draw the same lines, whose lines `rows`
/// (top to bottom) and `columns` (left to right) cross in the box `edges`. Each quarter
/// between an arm across and an arm down claims the lines of those arms that lie nearer to
/// it ([`claims`]), and in a quarter the two lines of the same depth from its corner meet: the
/// line across runs from its arm to the far edge of the line down, and the line down from its
/// arm to the far edge of the line across. A line that meets none in an arm runs on through the
/// box, and a side draws nothing on the side of an arm that it lacks.
fn nested(rows: &[Band], columns: &[Band], arms: Arms, edges: Edges<Length>) -> Vec<Ink> {
    let quarter = |across: usize, down: usize| {
        arms.across.get(across) == Some(&true) && arms.down.get(down) == Some(&true)
    };
    // For each arm across, the depths of each row from the top and the bottom end; for each
    // arm down, those of each column from the left and the right end.
    let row_claims =
        [0, 1].map(|across| claims(rows.len(), quarter(across, 0), quarter(across, 1)));
    let column_claims =
        [0, 1].map(|down| claims(columns.len(), quarter(0, down), quarter(1, down)));
    // The lines of the other side that a line meets in its arm `arm`, given the line's depths
    // `own` for that arm and the other side's depths `others` by its arm.
    let met = |own: &[Option<usize>; 2], others: &[Vec<[Option<usize>; 2]>; 2], arm: usize| {
        (0..2)
            .filter_map(|end| {
                let depth = (*own.get(end)?)?;
                others
                    .get(end)?
                    .iter()
                    .position(|depths| depths.get(arm) == Some(&Some(depth)))
            })
            .collect::<Vec<_>>()
    };
    let mut inked = Vec::new();
    for (index, &((top, bottom), color)) in rows.iter().enumerate() {
        for (arm, present) in arms.across.into_iter().enumerate() {
            let own = row_claims.get(arm).and_then(|claims| claims.get(index));
            let (Some(own), true) = (own, present) else {
                continue;
            };
            let partners = met(own, &column_claims, arm);
            let (left, right) = if arm == 0 {
                let end = partners
                    .iter()
                    .filter_map(|&j| columns.get(j))
                    .map(|c| c.0.1)
                    .max();
                (edges.left, end.unwrap_or(edges.right))
            } else {
                let start = partners
                    .iter()
                    .filter_map(|&j| columns.get(j))
                    .map(|c| c.0.0)
                    .min();
                (start.unwrap_or(edges.left), edges.right)
            };
            inked.push(Ink {
                edges: Edges {
                    left,
                    top,
                    right,
                    bottom,
                },
                color,
                down: false,
            });
        }
    }
    for (index, &((left, right), color)) in columns.iter().enumerate() {
        for (arm, present) in arms.down.into_iter().enumerate() {
            let own = column_claims.get(arm).and_then(|claims| claims.get(index));
            let (Some(own), true) = (own, present) else {
                continue;
            };
            let partners = met(own, &row_claims, arm);
            let (top, bottom) = if arm == 0 {
                let end = partners
                    .iter()
                    .filter_map(|&i| rows.get(i))
                    .map(|r| r.0.1)
                    .max();
                (edges.top, end.unwrap_or(edges.bottom))
            } else {
                let start = partners
                    .iter()
                    .filter_map(|&i| rows.get(i))
                    .map(|r| r.0.0)
                    .min();
                (start.unwrap_or(edges.top), edges.bottom)
            };
            inked.push(Ink {
                edges: Edges {
                    left,
                    top,
                    right,
                    bottom,
                },
                color,
                down: true,
            });
        }
    }
    inked
}

/// Whether the horizontal side is over at a joint of two sides that draw different lines, with
/// the arms `arms` and the box `edges`, where `dashes` says whether the side across and the side
/// down are dashed. At a T, the side that runs on through the joint is over; at a cross, the
/// side of more than one line where the other side is dashed, else the side whose lines span
/// more across the joint, the horizontal side where both span as much; at a corner, the
/// horizontal side.
fn across_over(arms: Arms, edges: Edges<Length>, dashes: (bool, bool)) -> bool {
    if arms.across == [true; 2] && arms.down == [true; 2] {
        match dashes {
            (true, false) => false,
            (false, true) => true,
            _ => edges.height() >= edges.width(),
        }
    } else {
        arms.down != [true; 2]
    }
}

/// The inked rectangles of a joint of two sides that draw different lines, whose lines `rows`
/// and `columns` cross in the box `edges`: the side across where `across_over`, else the side
/// down, is over, and its lines cross the whole box.
fn over(rows: &[Band], columns: &[Band], across_over: bool, edges: Edges<Length>) -> Vec<Ink> {
    if across_over {
        rows.iter()
            .map(|&((top, bottom), color)| Ink {
                edges: Edges {
                    top,
                    bottom,
                    ..edges
                },
                color,
                down: false,
            })
            .collect()
    } else {
        columns
            .iter()
            .map(|&((left, right), color)| Ink {
                edges: Edges {
                    left,
                    right,
                    ..edges
                },
                color,
                down: true,
            })
            .collect()
    }
}

/// Whether the joints `joints` keep the piece `b` of a line of the side `side`: a piece that a
/// joint of the side holds in its box stays where the joint inks all of it.
pub(super) fn keeps(joints: &[Joint], side: Option<usize>, b: Edges<Length>) -> bool {
    let Some(side) = side else {
        return true;
    };
    joints
        .iter()
        .find(|joint| (joint.sides.0 == side || joint.sides.1 == side) && joint.holds(b))
        .is_none_or(|joint| joint.ink(b).is_some())
}

/// The color that the joints `joints` draw the junction square `square` in: the color of the
/// line that inks it where a joint of its two sides holds it, or `None` where that joint
/// leaves it empty; its own color where no joint holds it.
pub(super) fn square_color(joints: &[Joint], square: &Junction) -> Option<Rgb> {
    let (Some(across), Some(down)) = square.sides else {
        return Some(square.color);
    };
    joints
        .iter()
        .find(|joint| joint.sides == (across, down) && joint.holds(square.edges))
        .map_or(Some(square.color), |joint| joint.ink(square.edges))
}

#[cfg(test)]
mod tests;
