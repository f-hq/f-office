//! Compound line stroking (`a:ln/@cmpd`: `dbl`, `thickThin`, `thinThick`, `tri`) for custom
//! and preset DrawingML geometries (`Geometry::Custom`), supporting closed loops, open
//! polylines, `a:round` / `a:miter` / `a:bevel` joins, flat and round caps, arrowheads, and
//! dashed compound outlines.

use f_office_paint::stroke::{self, StrokeCap};
use f_office_paint::{PathCommand, Point};
use f_office_units::Length;
use f_office_units::scale::DRAWING_WHOLE;

use super::StrokeStyle;
use crate::dash::{DashStyle, MAX_DASHES};
use crate::line_end::{head_tangent, tail_tangent, trim_polyline};
use crate::shape::{LineJoin, compound_bands};

/// Default ECMA-376 miter limit (`800000` = 800% = 8.0× half-width).
pub(crate) const DEFAULT_MITER_LIMIT: i64 = 800_000;

/// Strokes one flattened subpath with compound `style.parts` (`parts.len() > 1`), handling closed
/// contours, open polylines with optional arrowheads, explicit line joins, caps, and dashes.
pub(crate) fn stroke_compound_subpath(
    points: &[Point],
    closed: bool,
    half: Length,
    style: StrokeStyle<'_>,
    flipped_handedness: bool,
    out: &mut Vec<PathCommand>,
) {
    let sign = if flipped_handedness { -1_i64 } else { 1_i64 };
    let raw_bands = compound_bands(half, style.parts);
    let bands: Vec<(Length, Length)> = raw_bands
        .into_iter()
        .map(|(outer, inner)| (outer * sign, inner * sign))
        .collect();

    if !closed && style.ends.any() {
        let width = half * 2;
        let head_t = style.ends.head.and_then(|_| head_tangent(points));
        let tail_t = style.ends.tail.and_then(|_| tail_tangent(points));
        let head_trim = style.ends.head.map_or(Length::ZERO, |e| e.shorten(width));
        let tail_trim = style.ends.tail.map_or(Length::ZERO, |e| e.shorten(width));
        let trimmed = trim_polyline(points, head_trim, tail_trim);
        if trimmed.len() >= 2 {
            stroke_compound_core(&trimmed, false, half, &bands, style, out);
        }
        if let (Some(end), Some((from, tip))) = (style.ends.head, head_t) {
            out.extend(end.commands(from, tip, width));
        }
        if let (Some(end), Some((from, tip))) = (style.ends.tail, tail_t) {
            out.extend(end.commands(from, tip, width));
        }
        return;
    }

    stroke_compound_core(points, closed, half, &bands, style, out);
}

fn stroke_compound_core(
    points: &[Point],
    closed: bool,
    half: Length,
    bands: &[(Length, Length)],
    style: StrokeStyle<'_>,
    out: &mut Vec<PathCommand>,
) {
    if let Some(dash) = style.dash {
        stroke_compound_dashed(points, half, bands, style.join, dash, out);
        return;
    }
    if closed {
        stroke_closed_bands(points, bands, style.join, out);
    } else {
        stroke_open_bands(points, half, bands, style.join, style.cap, out);
    }
}

fn stroke_compound_dashed(
    points: &[Point],
    half: Length,
    bands: &[(Length, Length)],
    join: LineJoin,
    style: &DashStyle,
    out: &mut Vec<PathCommand>,
) {
    if style.cap == StrokeCap::Round && half > Length::ZERO {
        // `stroke::compound_round_dashes` uses right-normal `(-dy, dx)` offsets in increasing
        // order, opposite to our left-normal `(dy, -dx)` convention.
        let mut edges = Vec::with_capacity(bands.len() * 2);
        for &(outer, inner) in bands {
            let a = -outer;
            let b = -inner;
            edges.push(a.min(b));
            edges.push(a.max(b));
        }
        edges.sort_by_key(|len| len.units());
        if let Some(cmds) =
            stroke::compound_round_dashes(points, half, &edges, &style.pattern, MAX_DASHES)
        {
            out.extend(cmds);
            return;
        }
    }
    if let Some(pieces) = stroke::dash_lines(points, &style.pattern, MAX_DASHES) {
        for piece in &pieces {
            stroke_open_bands(piece, half, bands, join, style.cap, out);
        }
    }
}

fn stroke_closed_bands(
    points: &[Point],
    bands: &[(Length, Length)],
    join: LineJoin,
    out: &mut Vec<PathCommand>,
) {
    let mut verts = points.to_vec();
    verts.dedup();
    if verts.len() >= 2 && verts.first() == verts.last() {
        verts.pop();
    }
    if verts.len() < 2 {
        return;
    }
    for &(outer, inner) in bands {
        let Some((outer_start, outer_cmds)) = offset_closed_loop(&verts, outer, join) else {
            continue;
        };
        let Some((inner_start, inner_cmds)) = offset_closed_loop(&verts, inner, join) else {
            continue;
        };
        out.push(PathCommand::MoveTo(outer_start));
        out.extend(outer_cmds);
        out.push(PathCommand::Close);
        let (rev_start, rev_cmds) = reverse_contour(inner_start, &inner_cmds);
        out.push(PathCommand::MoveTo(rev_start));
        out.extend(rev_cmds);
        out.push(PathCommand::Close);
    }
}

fn stroke_open_bands(
    points: &[Point],
    half: Length,
    bands: &[(Length, Length)],
    join: LineJoin,
    cap: StrokeCap,
    out: &mut Vec<PathCommand>,
) {
    let mut clean = points.to_vec();
    clean.dedup();
    if clean.len() < 2 {
        return;
    }
    if cap == StrokeCap::Round && join == LineJoin::Round {
        let mut edges = Vec::with_capacity(bands.len() * 2);
        for &(outer, inner) in bands {
            edges.push((-outer).min(-inner));
            edges.push((-outer).max(-inner));
        }
        edges.sort_by_key(|len| len.units());
        out.extend(stroke::compound_round_line(&clean, half, &edges));
        return;
    }
    for &(outer, inner) in bands {
        let Some((o_start, o_cmds)) = offset_open_edge(&clean, outer, join) else {
            continue;
        };
        let Some((i_start, i_cmds)) = offset_open_edge(&clean, inner, join) else {
            continue;
        };
        let (back_start, back_cmds) = reverse_contour(i_start, &i_cmds);
        out.push(PathCommand::MoveTo(o_start));
        out.extend(o_cmds);
        out.push(PathCommand::LineTo(back_start));
        out.extend(back_cmds);
        out.push(PathCommand::Close);
    }
    if cap == StrokeCap::Round
        && let ([first, second, ..], [.., before_last, last]) = (clean.as_slice(), clean.as_slice())
    {
        emit_half_cap(*first, vec_between(*second, *first), half, out);
        emit_half_cap(*last, vec_between(*before_last, *last), half, out);
    }
}

#[derive(Clone, Copy)]
struct OffsetSeg {
    start: Point,
    end: Point,
    dir: Vec2,
    corner: Point,
}

#[derive(Clone, Copy)]
struct Vec2(i64, i64);

impl Vec2 {
    fn left_normal(self) -> Self {
        Self(self.1, -self.0)
    }

    fn scale_sign(self, sign: i64) -> Self {
        Self(self.0 * sign, self.1 * sign)
    }

    fn shift(self, p: Point) -> Point {
        Point {
            x: Length::from_units(p.x.units() + self.0),
            y: Length::from_units(p.y.units() + self.1),
        }
    }

    fn cross(self, other: Self) -> i128 {
        i128::from(self.0) * i128::from(other.1) - i128::from(self.1) * i128::from(other.0)
    }

    fn dot(self, other: Self) -> i128 {
        i128::from(self.0) * i128::from(other.0) + i128::from(self.1) * i128::from(other.1)
    }

    fn scaled_to(self, length: i64) -> Option<Self> {
        let (dx, dy) = (i128::from(self.0), i128::from(self.1));
        let mag = (dx * dx + dy * dy).isqrt();
        if mag == 0 {
            return None;
        }
        let l = i128::from(length);
        let sx = i64::try_from(dx * l / mag).ok()?;
        let sy = i64::try_from(dy * l / mag).ok()?;
        Some(Self(sx, sy))
    }

    fn share(self, num: i128, den: i128) -> Self {
        let d = den.max(1);
        let x = i64::try_from(i128::from(self.0) * num / d).unwrap_or(0);
        let y = i64::try_from(i128::from(self.1) * num / d).unwrap_or(0);
        Self(x, y)
    }
}

fn vec_between(a: Point, b: Point) -> Vec2 {
    Vec2(b.x.units() - a.x.units(), b.y.units() - a.y.units())
}

fn build_offset_segments(
    pairs: impl Iterator<Item = (Point, Point)>,
    radius: i64,
    side: i64,
) -> Vec<OffsetSeg> {
    pairs
        .filter_map(|(a, b)| {
            let dir = vec_between(a, b).scaled_to(radius)?;
            let offset = dir.left_normal().scale_sign(side);
            Some(OffsetSeg {
                start: offset.shift(a),
                end: offset.shift(b),
                dir,
                corner: b,
            })
        })
        .collect()
}

fn offset_closed_loop(
    verts: &[Point],
    offset: Length,
    join: LineJoin,
) -> Option<(Point, Vec<PathCommand>)> {
    let radius = offset.units().abs();
    if radius == 0 {
        let &start = verts.first()?;
        let mut cmds: Vec<PathCommand> = verts
            .iter()
            .skip(1)
            .copied()
            .map(PathCommand::LineTo)
            .collect();
        cmds.push(PathCommand::LineTo(start));
        return Some((start, cmds));
    }
    let side = offset.units().signum();
    let segs = build_offset_segments(
        verts
            .iter()
            .copied()
            .zip(verts.iter().copied().cycle().skip(1)),
        radius,
        side,
    );
    if segs.len() < 2 {
        return None;
    }
    let mut corner_cmds = Vec::with_capacity(segs.len());
    for (prev, next) in segs
        .iter()
        .copied()
        .zip(segs.iter().copied().cycle().skip(1))
    {
        let mut piece = Vec::new();
        emit_corner(prev, next, radius, side, join, &mut piece);
        corner_cmds.push(piece);
    }
    let start = corner_cmds
        .last()
        .and_then(|c| c.last())
        .and_then(command_end)?;
    let cmds: Vec<PathCommand> = corner_cmds.into_iter().flatten().collect();
    Some((start, cmds))
}

fn offset_open_edge(
    points: &[Point],
    offset: Length,
    join: LineJoin,
) -> Option<(Point, Vec<PathCommand>)> {
    let radius = offset.units().abs();
    if radius == 0 {
        let &start = points.first()?;
        let cmds = points
            .iter()
            .skip(1)
            .copied()
            .map(PathCommand::LineTo)
            .collect();
        return Some((start, cmds));
    }
    let side = offset.units().signum();
    let segs = build_offset_segments(
        points.iter().copied().zip(points.iter().copied().skip(1)),
        radius,
        side,
    );
    let start = segs.first()?.start;
    let mut cmds = Vec::new();
    for (&prev, &next) in segs.iter().zip(segs.iter().skip(1)) {
        emit_corner(prev, next, radius, side, join, &mut cmds);
    }
    if let Some(last) = segs.last() {
        cmds.push(PathCommand::LineTo(last.end));
    }
    Some((start, cmds))
}

fn emit_corner(
    prev: OffsetSeg,
    next: OffsetSeg,
    radius: i64,
    side: i64,
    join: LineJoin,
    out: &mut Vec<PathCommand>,
) {
    let cross = prev.dir.cross(next.dir);
    let dot = prev.dir.dot(next.dir);
    if cross == 0 && dot > 0 {
        out.push(PathCommand::LineTo(prev.end));
        return;
    }
    if i128::from(side) * cross < 0 {
        // Inner bend: intersect the two offset segments cleanly.
        if let Some(hit) = intersect_segments(prev.start, prev.end, next.start, next.end) {
            out.push(PathCommand::LineTo(hit));
        } else {
            out.push(PathCommand::LineTo(prev.end));
            out.push(PathCommand::LineTo(next.start));
        }
        return;
    }
    // Outer bend (or 180-degree reversal).
    match join {
        LineJoin::Bevel => {
            out.push(PathCommand::LineTo(prev.end));
            out.push(PathCommand::LineTo(next.start));
        }
        LineJoin::Miter(limit) => {
            if let Some(hit) = intersect_miter(prev, next, radius, limit) {
                out.push(PathCommand::LineTo(hit));
            } else {
                out.push(PathCommand::LineTo(prev.end));
                out.push(PathCommand::LineTo(next.start));
            }
        }
        LineJoin::Round => {
            out.push(PathCommand::LineTo(prev.end));
            emit_round_arc(
                prev.corner,
                (prev.end, prev.dir),
                (next.start, next.dir),
                radius,
                side,
                out,
            );
        }
    }
}

fn intersect_segments(a: Point, b: Point, c: Point, d: Point) -> Option<Point> {
    let first = vec_between(a, b);
    let second = vec_between(c, d);
    let between = vec_between(a, c);
    let det = first.cross(second);
    if det == 0 {
        return None;
    }
    let (n1, d1) = norm_ratio(between.cross(second), det);
    let (n2, d2) = norm_ratio(between.cross(first), det);
    if n1 >= 0 && n1 <= d1 && n2 >= 0 && n2 <= d2 {
        Some(first.share(n1, d1).shift(a))
    } else {
        None
    }
}

fn intersect_miter(prev: OffsetSeg, next: OffsetSeg, radius: i64, limit: i64) -> Option<Point> {
    let first = vec_between(prev.start, prev.end);
    let second = vec_between(next.start, next.end);
    let between = vec_between(prev.start, next.start);
    let det = first.cross(second);
    if det == 0 {
        return None;
    }
    let (n1, d1) = norm_ratio(between.cross(second), det);
    let hit = first.share(n1, d1).shift(prev.start);
    // Reject intersections behind the corner (opposite to outgoing travel).
    if vec_between(prev.end, hit).dot(prev.dir) < 0 {
        return None;
    }
    let delta = vec_between(prev.corner, hit);
    let dist_sq =
        i128::from(delta.0) * i128::from(delta.0) + i128::from(delta.1) * i128::from(delta.1);
    let max_dist = i128::from(radius) * i128::from(limit.max(100_000)) / 100_000;
    (dist_sq <= max_dist * max_dist).then_some(hit)
}

const fn norm_ratio(num: i128, den: i128) -> (i128, i128) {
    if den < 0 { (-num, -den) } else { (num, den) }
}

fn emit_round_arc(
    corner: Point,
    (from, u): (Point, Vec2),
    (to, v): (Point, Vec2),
    radius: i64,
    side: i64,
    out: &mut Vec<PathCommand>,
) {
    if u.dot(v) >= 0 {
        out.push(cubic_arc((from, u), (to, v), radius));
        return;
    }
    // Turn > 90 deg (up to 180 deg): `u - v` points cleanly along the outward arc bisector.
    let bisector = Vec2(u.0 - v.0, u.1 - v.1);
    let Some(out_mid) = bisector.scaled_to(radius) else {
        out.push(PathCommand::LineTo(to));
        return;
    };
    let mid_pt = out_mid.shift(corner);
    let mid_tangent = Vec2(-out_mid.1 * side, out_mid.0 * side);
    out.push(cubic_arc((from, u), (mid_pt, mid_tangent), radius));
    out.push(cubic_arc((mid_pt, mid_tangent), (to, v), radius));
}

fn cubic_arc((from, u): (Point, Vec2), (to, v): (Point, Vec2), radius: i64) -> PathCommand {
    let r = i128::from(radius);
    let dot = u.dot(v);
    let half_cos = ((r * r + dot).max(0) / 2).isqrt();
    let half_sin = ((r * r - dot).max(0) / 2).isqrt();
    let whole = 3 * (r + half_cos);
    if whole == 0 {
        return PathCommand::LineTo(to);
    }
    let c1 = u.share(4 * half_sin, whole).shift(from);
    let c2 = v.scale_sign(-1).share(4 * half_sin, whole).shift(to);
    PathCommand::CubicTo(c1, c2, to)
}

fn emit_half_cap(center: Point, dir: Vec2, half: Length, out: &mut Vec<PathCommand>) {
    let Some(out_v) = dir.scaled_to(half.units()) else {
        return;
    };
    let left = out_v.left_normal();
    let k = i128::from(stroke::KAPPA);
    let w = i128::from(DRAWING_WHOLE);
    let start = left.shift(center);
    let tip = out_v.shift(center);
    let end = left.scale_sign(-1).shift(center);
    out.push(PathCommand::MoveTo(start));
    out.push(PathCommand::CubicTo(
        out_v.share(k, w).shift(start),
        left.share(k, w).shift(tip),
        tip,
    ));
    out.push(PathCommand::CubicTo(
        left.scale_sign(-1).share(k, w).shift(tip),
        out_v.share(k, w).shift(end),
        end,
    ));
    out.push(PathCommand::Close);
}

fn reverse_contour(start: Point, cmds: &[PathCommand]) -> (Point, Vec<PathCommand>) {
    let mut pts = Vec::with_capacity(cmds.len() + 1);
    pts.push(start);
    for cmd in cmds {
        if let Some(p) = command_end(cmd) {
            pts.push(p);
        }
    }
    let mut rev = Vec::with_capacity(cmds.len());
    for (cmd, &prev_pt) in cmds.iter().zip(&pts).rev() {
        rev.push(match *cmd {
            PathCommand::CubicTo(c1, c2, _) => PathCommand::CubicTo(c2, c1, prev_pt),
            _ => PathCommand::LineTo(prev_pt),
        });
    }
    (*pts.last().unwrap_or(&start), rev)
}

const fn command_end(cmd: &PathCommand) -> Option<Point> {
    match *cmd {
        PathCommand::MoveTo(p)
        | PathCommand::LineTo(p)
        | PathCommand::QuadTo(_, p)
        | PathCommand::CubicTo(_, _, p) => Some(p),
        PathCommand::Close => None,
    }
}
