//! The geometry of the selected object: its frame, which turns about its middle, the handles on
//! it, and the frame that a drag of one of them makes. Every length is in one unit, points of
//! the page, but where a function names another.

use f_office_docs::Rect;

/// The least side that a drag of a handle leaves, in points.
pub(crate) const LEAST_SIDE: f64 = 2.0;

/// The step of a turn while Shift is held, in degrees, as in Word.
const TURN_STEP: f64 = 15.0;

/// A place: its distance from the left and from the top.
pub(crate) type Place = (f64, f64);

/// A frame that is turned about its middle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Frame {
    /// Its middle.
    pub(crate) middle: Place,
    /// Its width and height before its turn.
    pub(crate) size: Place,
    /// Its clockwise turn in degrees.
    pub(crate) turn: f64,
}

impl Frame {
    /// The frame that lies on `rect` before its turn of `turn` degrees.
    pub(crate) fn of(rect: Rect, turn: f64) -> Self {
        Self {
            middle: (rect.left + rect.width / 2.0, rect.top + rect.height / 2.0),
            size: (rect.width, rect.height),
            turn,
        }
    }

    /// Its box before its turn.
    pub(crate) fn upright(&self) -> Rect {
        Rect {
            left: self.middle.0 - self.size.0 / 2.0,
            top: self.middle.1 - self.size.1 / 2.0,
            width: self.size.0,
            height: self.size.1,
        }
    }

    /// The place of `local`, a distance from its middle along its own sides.
    pub(crate) fn out(&self, local: Place) -> Place {
        let (sin, cos) = self.turn.to_radians().sin_cos();
        (
            self.middle.0 + local.0 * cos - local.1 * sin,
            self.middle.1 + local.0 * sin + local.1 * cos,
        )
    }

    /// The distance of `place` from its middle along its own sides.
    pub(crate) fn local(&self, place: Place) -> Place {
        let (sin, cos) = self.turn.to_radians().sin_cos();
        let (x, y) = (place.0 - self.middle.0, place.1 - self.middle.1);
        (x * cos + y * sin, y * cos - x * sin)
    }

    /// The place of `handle`.
    pub(crate) fn handle(&self, handle: Handle) -> Place {
        self.out((
            f64::from(handle.x) * self.size.0 / 2.0,
            f64::from(handle.y) * self.size.1 / 2.0,
        ))
    }

    /// It with each side moved `by` toward its middle, down to no width or height.
    pub(crate) fn inset(&self, by: f64) -> Self {
        Self {
            size: (
                (self.size.0 - 2.0 * by).max(0.0),
                (self.size.1 - 2.0 * by).max(0.0),
            ),
            ..*self
        }
    }

    /// Whether `place` lies on it.
    pub(crate) fn holds(&self, place: Place) -> bool {
        let (x, y) = self.local(place);
        x.abs() <= self.size.0 / 2.0 && y.abs() <= self.size.1 / 2.0
    }

    /// The box around it after its turn.
    pub(crate) fn bounds(&self) -> Rect {
        let (sin, cos) = self.turn.to_radians().sin_cos();
        let (sin, cos) = (sin.abs(), cos.abs());
        let width = self.size.0 * cos + self.size.1 * sin;
        let height = self.size.0 * sin + self.size.1 * cos;
        Rect {
            left: self.middle.0 - width / 2.0,
            top: self.middle.1 - height / 2.0,
            width,
            height,
        }
    }

    /// It moved by `by`.
    pub(crate) fn moved(&self, by: Place) -> Self {
        Self {
            middle: (self.middle.0 + by.0, self.middle.1 + by.1),
            ..*self
        }
    }

    /// The frame that a drag of `handle` to `to` makes: the opposite side or corner stays, or
    /// with `about_middle` the middle. With `keep_shape` a corner keeps the ratio of the sides.
    pub(crate) fn sized(
        &self,
        handle: Handle,
        to: Place,
        (keep_shape, about_middle): (bool, bool),
    ) -> Self {
        let (hx, hy) = (f64::from(handle.x), f64::from(handle.y));
        let pull = self.local(to);
        let reach = if about_middle { 2.0 } else { 1.0 };
        let stay = if about_middle {
            (0.0, 0.0)
        } else {
            (-hx * self.size.0 / 2.0, -hy * self.size.1 / 2.0)
        };
        let side = |along: f64, stay: f64, pull: f64, old: f64| {
            if along == 0.0 {
                old
            } else {
                ((pull - stay) * along * reach).max(LEAST_SIDE)
            }
        };
        let mut size = (
            side(hx, stay.0, pull.0, self.size.0),
            side(hy, stay.1, pull.1, self.size.1),
        );
        if keep_shape && hx != 0.0 && hy != 0.0 {
            // The corner follows the pointer along the diagonal.
            let diagonal = (hx * self.size.0, hy * self.size.1);
            let along = (pull.0 - stay.0) * diagonal.0 + (pull.1 - stay.1) * diagonal.1;
            let length = diagonal.0.powi(2) + diagonal.1.powi(2);
            let least = LEAST_SIDE / self.size.0.min(self.size.1).max(f64::MIN_POSITIVE);
            let share = (along * reach / length).max(least);
            size = (self.size.0 * share, self.size.1 * share);
        }
        let middle = if about_middle {
            (0.0, 0.0)
        } else {
            (stay.0 + hx * size.0 / 2.0, stay.1 + hy * size.1 / 2.0)
        };
        Self {
            middle: self.out(middle),
            size,
            turn: self.turn,
        }
    }

    /// The frame turned so that its top looks to `to`, in whole steps for `steps`.
    pub(crate) fn turned_to(&self, to: Place, steps: bool) -> Self {
        let (x, y) = (to.0 - self.middle.0, to.1 - self.middle.1);
        if x == 0.0 && y == 0.0 {
            return *self;
        }
        let mut turn = x.atan2(-y).to_degrees();
        if steps {
            turn = (turn / TURN_STEP).round() * TURN_STEP;
        }
        Self {
            turn: turn.rem_euclid(360.0),
            ..*self
        }
    }
}

/// One of the eight handles on a frame, by the side that it lies on along each axis: -1 for the
/// left or the top, 1 for the right or the bottom, 0 for the middle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Handle {
    /// The side along the width.
    pub(crate) x: i8,
    /// The side along the height.
    pub(crate) y: i8,
}

impl Handle {
    /// The eight handles, the corners first, which a small frame's middle handles lie under.
    pub(crate) const ALL: [Self; 8] = [
        Self { x: -1, y: -1 },
        Self { x: 1, y: -1 },
        Self { x: 1, y: 1 },
        Self { x: -1, y: 1 },
        Self { x: 0, y: -1 },
        Self { x: 1, y: 0 },
        Self { x: 0, y: 1 },
        Self { x: -1, y: 0 },
    ];

    /// Whether it is a corner.
    pub(crate) const fn is_corner(self) -> bool {
        self.x != 0 && self.y != 0
    }

    /// The direction in which it pulls on a frame turned by `turn` degrees, in eighths of a
    /// full turn clockwise from the top: 0 up, 1 up and right, 2 right, 3 down and right. The
    /// opposite directions are one.
    pub(crate) fn direction(self, turn: f64) -> u8 {
        let own = f64::from(self.x).atan2(-f64::from(self.y)).to_degrees();
        let eighth = ((own + turn) / 45.0).round().rem_euclid(4.0);
        [0u8, 1, 2, 3]
            .into_iter()
            .find(|step| (f64::from(*step) - eighth).abs() < 0.5)
            .unwrap_or(0)
    }
}

/// The crop of a picture while the reader changes it (**Crop mode**): the whole picture and the
/// part of it that stays, as distances from the middle of the frame that the picture had when
/// the mode began, along that frame's own sides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Crop {
    /// The frame when the mode began.
    pub(crate) start: Frame,
    /// The whole picture.
    pub(crate) whole: Rect,
    /// The part that stays.
    pub(crate) kept: Rect,
}

impl Crop {
    /// The crop mode of a picture in `frame` whose sides cut off the shares `cut` of it: left,
    /// top, right and bottom, of 1. None when the sides cut everything off.
    pub(crate) fn new(frame: Frame, cut: [f64; 4]) -> Option<Self> {
        let [left, top, right, bottom] = cut;
        let (across, down) = (1.0 - left - right, 1.0 - top - bottom);
        if across <= 0.0 || down <= 0.0 {
            return None;
        }
        let kept = Rect {
            left: -frame.size.0 / 2.0,
            top: -frame.size.1 / 2.0,
            width: frame.size.0,
            height: frame.size.1,
        };
        let (width, height) = (frame.size.0 / across, frame.size.1 / down);
        Some(Self {
            start: frame,
            whole: Rect {
                left: kept.left - left * width,
                top: kept.top - top * height,
                width,
                height,
            },
            kept,
        })
    }

    /// The frame of the box `local` of the picture.
    fn frame(&self, local: Rect) -> Frame {
        Frame {
            middle: self.start.out((
                local.left + local.width / 2.0,
                local.top + local.height / 2.0,
            )),
            size: (local.width, local.height),
            turn: self.start.turn,
        }
    }

    /// The frame of the whole picture.
    pub(crate) fn whole_frame(&self) -> Frame {
        self.frame(self.whole)
    }

    /// The frame of the part that stays.
    pub(crate) fn kept_frame(&self) -> Frame {
        self.frame(self.kept)
    }

    /// The crop after a drag of `handle` to `to`: its sides go to the pointer, inside the
    /// picture.
    pub(crate) fn cut(&self, handle: Handle, to: Place) -> Self {
        let (x, y) = self.start.local(to);
        let side =
            |along: i8, at: f64, (from, to): (f64, f64), (least, most): (f64, f64)| match along {
                -1 => (at.min(to - LEAST_SIDE).max(least), to),
                1 => (from, at.max(from + LEAST_SIDE).min(most)),
                _ => (from, to),
            };
        let (kept, whole) = (self.kept, self.whole);
        let (left, right) = side(
            handle.x,
            x,
            (kept.left, kept.right()),
            (whole.left.min(kept.left), whole.right().max(kept.right())),
        );
        let (top, bottom) = side(
            handle.y,
            y,
            (kept.top, kept.bottom()),
            (whole.top.min(kept.top), whole.bottom().max(kept.bottom())),
        );
        Self {
            kept: Rect {
                left,
                top,
                width: right - left,
                height: bottom - top,
            },
            ..*self
        }
    }

    /// The crop after a drag of the picture under the frame by `by`, a distance on the page:
    /// the picture still fills the frame.
    pub(crate) fn slid(&self, by: Place) -> Self {
        let start = Frame {
            middle: (0.0, 0.0),
            ..self.start
        };
        let (x, y) = start.local(by);
        let fit = |at: f64, side: f64, (from, to): (f64, f64)| {
            let (least, most) = ((to - side).min(at), from.max(at));
            (least, most)
        };
        let (kept, whole) = (self.kept, self.whole);
        let (least_x, most_x) = fit(whole.left, whole.width, (kept.left, kept.right()));
        let (least_y, most_y) = fit(whole.top, whole.height, (kept.top, kept.bottom()));
        Self {
            whole: Rect {
                left: (whole.left + x).clamp(least_x, most_x),
                top: (whole.top + y).clamp(least_y, most_y),
                ..whole
            },
            ..*self
        }
    }

    /// The shares of the whole picture that each side cuts off: left, top, right and bottom.
    pub(crate) fn shares(&self) -> [f64; 4] {
        let (kept, whole) = (self.kept, self.whole);
        [
            (kept.left - whole.left) / whole.width,
            (kept.top - whole.top) / whole.height,
            (whole.right() - kept.right()) / whole.width,
            (whole.bottom() - kept.bottom()) / whole.height,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RIGHT_BOTTOM: Handle = Handle { x: 1, y: 1 };
    const LEFT: Handle = Handle { x: -1, y: 0 };
    const TOP: Handle = Handle { x: 0, y: -1 };

    fn frame(turn: f64) -> Frame {
        Frame::of(
            Rect {
                left: 100.0,
                top: 200.0,
                width: 80.0,
                height: 40.0,
            },
            turn,
        )
    }

    #[track_caller]
    fn near(one: Place, other: Place) {
        assert!(
            (one.0 - other.0).abs() < 1e-9 && (one.1 - other.1).abs() < 1e-9,
            "{one:?} is not {other:?}"
        );
    }

    #[test]
    fn a_corner_keeps_the_shape_and_the_opposite_corner() {
        let made = frame(0.0).sized(RIGHT_BOTTOM, (260.0, 280.0), (true, false));
        near(made.size, (160.0, 80.0));
        near((made.upright().left, made.upright().top), (100.0, 200.0));
        let free = frame(0.0).sized(RIGHT_BOTTOM, (200.0, 300.0), (false, false));
        near(free.size, (100.0, 100.0));
        near((free.upright().left, free.upright().top), (100.0, 200.0));
    }

    #[test]
    fn a_side_moves_alone_and_not_past_the_other_one() {
        let made = frame(0.0).sized(LEFT, (60.0, 500.0), (true, false));
        near(made.size, (120.0, 40.0));
        near((made.upright().right(), made.upright().top), (180.0, 200.0));
        let least = frame(0.0).sized(LEFT, (900.0, 0.0), (true, false));
        near(least.size, (LEAST_SIDE, 40.0));
        near(
            (least.upright().right(), least.upright().top),
            (180.0, 200.0),
        );
        let both = frame(0.0).sized(LEFT, (90.0, 0.0), (true, true));
        near(both.size, (100.0, 40.0));
        near(both.middle, (140.0, 220.0));
    }

    #[test]
    fn a_turned_frame_is_sized_along_its_own_sides() {
        let turned = frame(90.0);
        // The top of a frame that turned a quarter looks right.
        near(turned.handle(TOP), (160.0, 220.0));
        near(turned.local(turned.out((3.0, 7.0))), (3.0, 7.0));
        let made = turned.sized(TOP, (190.0, 220.0), (true, false));
        near(made.size, (80.0, 70.0));
        near(made.handle(Handle { x: 0, y: 1 }), (120.0, 220.0));
        assert!(turned.holds((140.0, 255.0)) && !frame(0.0).holds((140.0, 255.0)));
        let bounds = turned.bounds();
        near((bounds.left, bounds.top), (120.0, 180.0));
        near((bounds.width, bounds.height), (40.0, 80.0));
    }

    #[test]
    fn the_top_follows_the_pointer_and_steps_with_shift() {
        let start = frame(0.0);
        assert_eq!(start.turned_to((140.0, 100.0), false).turn, 0.0);
        assert_eq!(start.turned_to((300.0, 220.0), false).turn, 90.0);
        assert_eq!(start.turned_to((40.0, 220.0), false).turn, 270.0);
        assert_eq!(start.turned_to((190.0, 100.0), true).turn, 30.0);
        assert_eq!(start.turned_to(start.middle, true), start);
    }

    #[test]
    fn a_handle_pulls_in_its_direction_after_the_turn() {
        assert_eq!(TOP.direction(0.0), 0);
        assert_eq!(RIGHT_BOTTOM.direction(0.0), 3);
        assert_eq!(LEFT.direction(0.0), 2);
        assert_eq!(TOP.direction(45.0), 1);
        assert_eq!(LEFT.direction(90.0), 0);
    }

    #[test]
    fn a_crop_starts_with_the_whole_picture_around_its_frame() {
        let crop = Crop::new(frame(0.0), [0.25, 0.0, 0.25, 0.5]).unwrap();
        let whole = crop.whole_frame().upright();
        near((whole.left, whole.top), (60.0, 200.0));
        near((whole.width, whole.height), (160.0, 80.0));
        assert_eq!(crop.kept_frame(), frame(0.0));
        assert_eq!(crop.shares(), [0.25, 0.0, 0.25, 0.5]);
        assert_eq!(Crop::new(frame(0.0), [0.5, 0.0, 0.5, 0.0]), None);
    }

    #[test]
    fn a_crop_side_stays_inside_the_picture_and_before_the_other_side() {
        let crop = Crop::new(frame(0.0), [0.0; 4]).unwrap();
        let cut = crop.cut(LEFT, (120.0, 0.0));
        assert_eq!(cut.shares(), [0.25, 0.0, 0.0, 0.0]);
        near(cut.kept_frame().size, (60.0, 40.0));
        near(cut.kept_frame().middle, (150.0, 220.0));
        assert_eq!(cut.cut(LEFT, (0.0, 0.0)), crop);
        near(
            crop.cut(LEFT, (900.0, 0.0)).kept_frame().size,
            (LEAST_SIDE, 40.0),
        );
        let corner = crop.cut(RIGHT_BOTTOM, (140.0, 220.0));
        assert_eq!(corner.shares(), [0.0, 0.0, 0.5, 0.5]);
    }

    #[test]
    fn a_picture_slides_under_its_crop_and_keeps_it_filled() {
        let crop = Crop::new(frame(0.0), [0.25, 0.0, 0.25, 0.0]).unwrap();
        assert_eq!(crop.slid((20.0, 30.0)).shares(), [0.125, 0.0, 0.375, 0.0]);
        assert_eq!(crop.slid((-900.0, 0.0)).shares(), [0.5, 0.0, 0.0, 0.0]);
        assert_eq!(crop.kept, crop.slid((20.0, 30.0)).kept);
        // A frame that turned a quarter slides its picture along its own sides.
        let turned = Crop::new(frame(90.0), [0.25, 0.0, 0.25, 0.0]).unwrap();
        let slid = turned.slid((0.0, 20.0)).shares();
        assert!((slid[0] - 0.125).abs() < 1e-9, "{slid:?}");
    }
}
