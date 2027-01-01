//! The pictures and shapes on the pages as the reader handles them (**Selected object**), as in
//! Word: a press on one selects it, with eight handles on its frame and a turn handle over it,
//! but a press inside a shape that holds text, such as a text box, goes into its text, and only
//! one on its frame selects it; a drag of it moves it, a drag of a handle sizes it, and a drag of the turn handle turns it. The
//! release makes the change in one undo step, and Escape ends a drag without a change. In the
//! crop mode the whole picture shows with its cut parts shaded; Enter or a press outside keeps
//! the crop, and Escape leaves the picture as it was.
//!
//! The view keeps the drawing's element and the session's selection of when it was selected: a
//! selection that anything else moves ends the choice of the object.

use std::cell::Cell;
use std::sync::Arc;

use f_office_docs::{PagePoint, Rect, TextPlace};
use f_office_paint::{ImageItem, Item, Page};
use f_office_units::scale::FULL_TURN;
use f_office_units::{Edges, Length};
use gpui::{Context, CursorStyle, Modifiers, Pixels, Point, RenderImage, Window};

use crate::contract::{
    Affinity, CaptionPlace, EditPosition, EditRefusal, EditorCommand, NodeKey, ObjectAction,
    ObjectChange, ObjectKind, ObjectPlace, ObjectProperties, ObjectWrap, PictureBorder,
    PlacedObject, Selection,
};
use crate::view::EditorView;
use crate::viewport::paint::viewport_point;

pub(crate) mod choice;
pub(crate) mod drawing;
pub(crate) mod geometry;
pub(crate) mod layout;
pub(crate) mod outline;

use drawing::{CropDrawing, Ghost, ObjectDrawing};
use geometry::{Crop, Frame, Handle, Place};
pub use layout::ObjectLayout;
use outline::OutlineMode;

/// How near the pointer must come to the middle of a handle to take it, in CSS pixels.
const HANDLE_REACH: f64 = 8.0;

/// How near the pointer must come to the middle of the turn handle to take it, in CSS pixels.
const TURN_REACH: f64 = 13.0;

/// How near the pointer must come to the frame of a shape that holds text, such as a text box,
/// to take the shape and not its text, in CSS pixels.
const EDGE_REACH: f64 = 4.0;

/// How far the middle of the turn handle lies over the frame's top, in CSS pixels, as in Word.
pub(crate) const TURN_STEM: f64 = 41.0;

/// How far the pointer moves before a press drags, in CSS pixels.
pub(crate) const DRAG_START: f64 = 4.0;

/// How far over a floating object the box of a caption above it starts, in points: the height of
/// its one line with the space after it.
const CAPTION_HEIGHT: f64 = 24.0;

/// The resolution at which the crop mode draws the whole picture, in pixels per inch.
const CROP_DPI: u32 = 144;

/// The most points along a side of the picture that the crop mode draws.
const CROP_MOST_POINTS: f64 = 1440.0;

/// The whole of a picture's side in the units of its crop, 1,000ths of a percent.
const CROP_WHOLE: f64 = 100_000.0;

/// The picture or the shape that the reader selected.
#[derive(Clone, Copy, Debug)]
struct Selected {
    /// The element of the drawing.
    node: NodeKey,
    /// The page that showed it last, from 0.
    page: usize,
    /// The session's selection that the choice came with.
    selection: Selection,
}

/// What a press on the selected object took.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grip {
    /// The object, which the drag moves.
    Body,
    /// A handle, which sizes it.
    Size(Handle),
    /// The turn handle.
    Turn,
    /// A handle of the crop.
    Crop(Handle),
    /// The picture under its crop.
    Slide,
}

/// A drag of the selected object.
#[derive(Clone, Copy, Debug)]
struct ObjectDrag {
    grip: Grip,
    /// The page of the object, from 0.
    page: usize,
    /// Where the press was, in the viewport's CSS pixels.
    pressed: (f64, f64),
    /// Where the press was, in points of the page.
    from: Place,
    /// The object's frame at the press, in points of the page.
    start: Frame,
    /// Its frame now.
    now: Frame,
    /// The crop at the press.
    crop: Option<Crop>,
    /// Whether the pointer moved far enough to drag.
    moves: bool,
    /// Where in the text the release puts an object in line.
    drop: Option<TextPlace>,
}

/// The crop mode of the selected picture.
#[derive(Clone, Debug)]
struct CropMode {
    crop: Crop,
    /// The whole picture's drawing and its box in points of the page, when one could be drawn.
    picture: Option<(Arc<RenderImage>, Rect)>,
}

/// What the view keeps of the selected object.
#[derive(Default)]
pub(crate) struct Objects {
    /// The choice of an object, which a search that finds it on another page moves there and
    /// one that finds it nowhere ends.
    selected: Cell<Option<Selected>>,
    /// The other selected objects, each with the page that showed it last.
    also: Vec<(NodeKey, usize)>,
    drag: Option<ObjectDrag>,
    crop: Option<CropMode>,
    /// The edit of the outline that the text follows around it, while it is on.
    outline: Option<OutlineMode>,
    /// The drawing whose picture the next image file replaces.
    replaces: Option<NodeKey>,
}

/// The selected picture or shape as the chrome shows its controls.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectOnPage {
    /// The box around it after its turn, in the viewport's CSS pixels.
    pub place: Rect,
    /// What its markup says of it.
    pub properties: ObjectProperties,
    /// Whether the crop mode is on.
    pub cropping: bool,
    /// Whether a drag of it lasts.
    pub dragged: bool,
    /// Whether the edit of the outline that the text follows is on.
    pub outlining: bool,
    /// Whether that edit can start or end.
    pub can_outline: bool,
    /// How many objects are selected with it, it among them.
    pub count: usize,
    /// Whether the selected objects can form a group.
    pub can_group: bool,
    /// Whether it is a group that can come apart.
    pub can_ungroup: bool,
    /// The border of its picture, of a plain color.
    pub border: Option<PictureBorder>,
}

/// `length` in points.
fn points(length: Length) -> f64 {
    length.points_f64()
}

/// The length of `points`, which lie on a page.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a length on a page lies far inside the range of i64"
)]
fn length(points: f64) -> Length {
    Length::from_units((points * Length::UNITS_PER_POINT as f64).round() as i64)
}

/// The turn of `rotation` in degrees; a full turn is [`FULL_TURN`].
fn degrees(rotation: i64) -> f64 {
    rotation as f64 * 360.0 / FULL_TURN as f64
}

/// The frame of `object` in points of its page.
fn frame_of(object: &PlacedObject) -> Frame {
    let bounds = object.bounds.map(points);
    let rect = Rect {
        left: bounds.left,
        top: bounds.top,
        width: bounds.right - bounds.left,
        height: bounds.bottom - bounds.top,
    };
    Frame::of(rect, degrees(object.properties.rotation))
}

/// Whether the reader can turn an object of `kind`.
const fn turns(kind: ObjectKind) -> bool {
    matches!(
        kind,
        ObjectKind::Picture | ObjectKind::Shape | ObjectKind::Group
    )
}

/// The pages `0..count` nearest to the page `page` first: that page, then the pages after it and
/// before it in turn.
fn nearest_pages(page: usize, count: usize) -> impl Iterator<Item = usize> {
    let page = page.min(count.saturating_sub(1));
    (0..count)
        .flat_map(move |step| {
            [
                page.checked_add(step),
                page.checked_sub(step).filter(|_| step > 0),
            ]
        })
        .flatten()
        .filter(move |found| *found < count)
}

/// The layer of an object of `wrap` among the drawings that lie over each other: behind the
/// text, in it, and over it.
const fn layer(wrap: ObjectWrap) -> u8 {
    match wrap {
        ObjectWrap::Behind => 0,
        ObjectWrap::InLine => 1,
        _ => 2,
    }
}

/// The pointer's shape on a handle that pulls in `direction` ([`Handle::direction`]).
const fn size_shape(direction: u8) -> CursorStyle {
    match direction {
        0 => CursorStyle::ResizeUpDown,
        1 => CursorStyle::ResizeUpRightDownLeft,
        2 => CursorStyle::ResizeLeftRight,
        _ => CursorStyle::ResizeUpLeftDownRight,
    }
}

/// The pointer's shape on the body of an object that a drag moves, `dragged` while the drag
/// lasts: the move shape for an object that `floats`, and a hand for one in the line.
const fn body_shape(floats: bool, dragged: bool) -> CursorStyle {
    match (floats, dragged) {
        (true, _) => CursorStyle::Move,
        (false, true) => CursorStyle::ClosedHand,
        (false, false) => CursorStyle::OpenHand,
    }
}

/// The image of the picture in `items` whose shown part lies on `bounds`, in groups too.
fn image_on(items: &[Item], bounds: Edges<Length>) -> Option<&ImageItem> {
    let near = |one: Length, other: Length| (points(one) - points(other)).abs() < 1.0;
    items.iter().find_map(|item| match item {
        Item::Group(group) => image_on(&group.items, bounds),
        Item::Image(image) => {
            let shown = image.shown().map_or(
                (
                    image.x,
                    image.y,
                    image.x + image.width,
                    image.y + image.height,
                ),
                |clip| (clip.x, clip.y, clip.x + clip.width, clip.y + clip.height),
            );
            (near(shown.0, bounds.left)
                && near(shown.1, bounds.top)
                && near(shown.2, bounds.right)
                && near(shown.3, bounds.bottom))
            .then_some(image)
        }
        _ => None,
    })
}

impl EditorView {
    /// The selected picture or shape and its page; none when the selection moved elsewhere or
    /// the document no longer shows it. The search starts at the page that showed it last, and
    /// one that finds it on no page, as after another person deleted it, ends the choice.
    pub(crate) fn selected_object(&self) -> Option<(usize, PlacedObject)> {
        let selected = self.objects.selected.get()?;
        if self.doc.session().selection() != selected.selection {
            return None;
        }
        let found = self.find_object(selected.node, selected.page);
        let page = found.as_ref().map(|(page, _)| *page);
        (self.objects.selected).set(page.map(|page| Selected { page, ..selected }));
        found
    }

    /// The drawing `node` as the pages show it, with its page: searched from the page `page`
    /// out, nearest first.
    fn find_object(&self, node: NodeKey, page: usize) -> Option<(usize, PlacedObject)> {
        nearest_pages(page, self.doc.layout_pages_count()).find_map(|at| {
            let mut objects = self.doc.placed_objects(at).into_iter();
            Some((at, objects.find(|object| object.node == node)?))
        })
    }

    /// The objects near the viewport point `at`, the one on top first, with their pages. Inside
    /// a shape that holds text, away from its frame, the point is the text's, as a press there
    /// goes into a text box in Word, and only the band along the frame is the shape's.
    fn object_at(&self, at: (f64, f64)) -> Option<(usize, PlacedObject)> {
        let PagePoint { page, x, y } = self.viewport.page_point_at(at)?;
        let over_text = self.viewport.over_text(at);
        let in_its_text = |object: &PlacedObject| {
            object.properties.holds_text
                && self
                    .frame_in_viewport(page, frame_of(object))
                    .is_some_and(|frame| frame.inset(EDGE_REACH).holds(at))
        };
        self.doc
            .placed_objects(page)
            .into_iter()
            .filter(|object| {
                frame_of(object).holds((x, y))
                    && !(over_text && object.properties.wrap == ObjectWrap::Behind)
                    && !in_its_text(object)
            })
            .max_by_key(|object| (layer(object.properties.wrap), object.properties.order))
            .map(|object| (page, object))
    }

    /// The frame `frame` of page `page` in the viewport's CSS pixels.
    fn frame_in_viewport(&self, page: usize, frame: Frame) -> Option<Frame> {
        let upright = self.viewport.page_rect_in_viewport(page, frame.upright())?;
        Some(Frame::of(upright, frame.turn))
    }

    /// Selects `object` of page `page`: the session selects the character of one in line, and
    /// puts the caret at the start of the paragraph that holds a floating one.
    fn select_object(
        &mut self,
        page: usize,
        object: &PlacedObject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.doc.object_range(object).or_else(|| {
            self.doc
                .paragraph_start(object.paragraph)
                .map(|at| (at, at))
        });
        if let Some((start, end)) = range {
            self.viewport.set_selection(Some((start, end)));
            self.selection_from_core();
            window.notify_text_selection_changed(&self.focus_handle);
        }
        self.objects.crop = None;
        self.objects.outline = None;
        self.objects.also.clear();
        self.objects.selected.set(Some(Selected {
            node: object.node,
            page,
            selection: self.doc.session().selection(),
        }));
        cx.notify();
    }

    /// Ends the choice of an object, with its drag and its crop mode.
    pub(crate) fn drop_object_choice(&mut self) {
        self.objects = Objects::default();
    }

    /// What of the selected object lies under the viewport point `at`: a handle or the turn
    /// handle, or in the crop mode a crop handle or the picture.
    fn grip_at(&self, at: (f64, f64)) -> Option<(Grip, usize, Frame)> {
        let (page, object) = self.selected_object()?;
        let several = !self.objects.also.is_empty();
        if !self.edits() || object.properties.deleted || several || self.edits_outline() {
            return None;
        }
        let near = |place: Place, reach: f64| (place.0 - at.0).hypot(place.1 - at.1) <= reach;
        let start = frame_of(&object);
        if let Some(mode) = &self.objects.crop {
            let kept = self.frame_in_viewport(page, mode.crop.kept_frame())?;
            let whole = self.frame_in_viewport(page, mode.crop.whole_frame())?;
            let handle = Handle::ALL
                .into_iter()
                .find(|handle| near(kept.handle(*handle), HANDLE_REACH));
            return handle
                .map(Grip::Crop)
                .or_else(|| (kept.holds(at) || whole.holds(at)).then_some(Grip::Slide))
                .map(|grip| (grip, page, start));
        }
        let shown = self.frame_in_viewport(page, start)?;
        if let Some(handle) = Handle::ALL
            .into_iter()
            .find(|handle| near(shown.handle(*handle), HANDLE_REACH))
        {
            return Some((Grip::Size(handle), page, start));
        }
        let turn = shown.out((0.0, -shown.size.1 / 2.0 - TURN_STEM));
        (turns(object.properties.kind) && near(turn, TURN_REACH)).then_some((
            Grip::Turn,
            page,
            start,
        ))
    }

    /// Takes a handle of the selected object under a press at `at`; whether it took one. A press
    /// outside the picture ends the crop mode and keeps its crop.
    pub(crate) fn take_object_handle(&mut self, at: (f64, f64), cx: &mut Context<Self>) -> bool {
        let Some((grip, page, start)) = self.grip_at(at) else {
            if self.objects.crop.is_some() {
                self.keep_crop(cx);
            }
            return false;
        };
        self.start_object_drag(grip, (page, start), at);
        cx.notify();
        true
    }

    /// Selects the object under a press at `at` and takes it for a move; whether one lies there.
    pub(crate) fn take_object(
        &mut self,
        at: (f64, f64),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((page, object)) = self.object_at(at) else {
            return false;
        };
        if self.holds_choice(object.node) {
            // A press on one of several objects moves them all; a click takes that one alone.
            let chosen = self.selected_object();
            if let Some((page, last)) = chosen.filter(|_| self.edits()) {
                self.start_object_drag(Grip::Body, (page, frame_of(&last)), at);
                return true;
            }
        }
        self.select_object(page, &object, window, cx);
        if self.edits() && !object.properties.deleted {
            self.start_object_drag(Grip::Body, (page, frame_of(&object)), at);
        }
        true
    }

    /// Selects the object under a press of the secondary button at `at`, unless it is selected;
    /// whether one lies there.
    pub(crate) fn choose_object(
        &mut self,
        at: (f64, f64),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((page, object)) = self.object_at(at) else {
            return false;
        };
        let chosen = self.selected_object().map(|(_, chosen)| chosen.node);
        if chosen != Some(object.node) && !self.holds_choice(object.node) {
            self.select_object(page, &object, window, cx);
        }
        true
    }

    fn start_object_drag(&mut self, grip: Grip, (page, start): (usize, Frame), at: (f64, f64)) {
        let Some(from) = self.viewport.point_on_page(page, at) else {
            return;
        };
        self.objects.drag = Some(ObjectDrag {
            grip,
            page,
            pressed: at,
            from,
            start,
            now: start,
            crop: self.objects.crop.as_ref().map(|mode| mode.crop),
            moves: false,
            drop: None,
        });
    }

    /// Whether a drag of an object lasts.
    pub(crate) fn drags_object(&self) -> bool {
        self.objects.drag.is_some() || self.drags_outline()
    }

    /// Moves the drag of the object to the pointer's `position` in the window.
    pub(crate) fn drag_object(
        &mut self,
        position: Point<Pixels>,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        let at = viewport_point(self.canvas_bounds().origin, position);
        let Some(mut drag) = self.objects.drag else {
            self.drag_outline(at, cx);
            return;
        };
        drag.moves |= (at.0 - drag.pressed.0).hypot(at.1 - drag.pressed.1) >= DRAG_START;
        let Some(to) = self.viewport.point_on_page(drag.page, at) else {
            return;
        };
        if !drag.moves {
            return;
        }
        let by = (to.0 - drag.from.0, to.1 - drag.from.1);
        match drag.grip {
            Grip::Body => {
                // With Shift the object moves along one axis, as in Word.
                let by = match modifiers.shift {
                    true if by.0.abs() >= by.1.abs() => (by.0, 0.0),
                    true => (0.0, by.1),
                    false => by,
                };
                drag.now = drag.start.moved(by);
                let floats = self
                    .selected_object()
                    .is_some_and(|(_, object)| object.properties.wrap.floats());
                drag.drop = (!floats).then(|| self.viewport.text_place_at(at)).flatten();
            }
            Grip::Size(handle) => {
                let to = {
                    // The pointer keeps its distance from the handle that it took.
                    let held = drag.start.handle(handle);
                    (held.0 + by.0, held.1 + by.1)
                };
                let about_middle = modifiers.secondary(cx);
                drag.now = drag.start.sized(handle, to, (true, about_middle));
            }
            Grip::Turn => drag.now = drag.start.turned_to(to, modifiers.shift),
            Grip::Crop(handle) => {
                if let (Some(mode), Some(crop)) = (&mut self.objects.crop, drag.crop) {
                    let held = crop.kept_frame().handle(handle);
                    mode.crop = crop.cut(handle, (held.0 + by.0, held.1 + by.1));
                }
            }
            Grip::Slide => {
                if let (Some(mode), Some(crop)) = (&mut self.objects.crop, drag.crop) {
                    mode.crop = crop.slid(by);
                }
            }
        }
        self.objects.drag = Some(drag);
        cx.notify();
    }

    /// Ends the drag of the object at the release of the pointer, and makes its change in one
    /// undo step; whether a drag lasted.
    pub(crate) fn release_object(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.objects.drag.take() else {
            return self.release_outline(cx);
        };
        cx.notify();
        if !drag.moves {
            if let Some((page, object)) = self.object_at(drag.pressed)
                && self.holds_choice(object.node)
            {
                self.select_object(page, &object, window, cx);
            }
            return true;
        }
        let Some((page, object)) = self.selected_object() else {
            return true;
        };
        self.begin_input();
        if !self.objects.also.is_empty() {
            let by = (
                drag.now.middle.0 - drag.start.middle.0,
                drag.now.middle.1 - drag.start.middle.1,
            );
            if self.move_objects(by, cx).is_ok() {
                window.notify_text_input_changed(&self.focus_handle);
            }
            return true;
        }
        let changes = self.changes_of(&drag, (page, &object));
        if !changes.is_empty() && self.change_object(object.node, changes, cx).is_ok() {
            window.notify_text_input_changed(&self.focus_handle);
        }
        true
    }

    /// The changes that the drag `drag` of `object` on page `page` makes; none when it ends
    /// where it began, and for a drag in the crop mode, whose crop waits for the mode's end.
    fn changes_of(
        &self,
        drag: &ObjectDrag,
        (page, object): (usize, &PlacedObject),
    ) -> Vec<ObjectChange> {
        let (start, now) = (drag.start, drag.now);
        let floats = object.properties.wrap.floats();
        match drag.grip {
            Grip::Body if floats => self
                .floating_place(page, now, object.properties.moves_with_text)
                .map(ObjectChange::Place)
                .into_iter()
                .collect(),
            Grip::Body => drag
                .drop
                .filter(|place| !self.at_object(*place, object))
                .and_then(|place| self.doc.edit_position_of(place))
                .map(|place| ObjectChange::Place(ObjectPlace::InText(place)))
                .into_iter()
                .collect(),
            Grip::Size(_) if now != start => {
                let mut changes = vec![ObjectChange::Size {
                    width: length(now.size.0),
                    height: length(now.size.1),
                }];
                changes.extend(self.kept_place(page, (start, now), object));
                changes
            }
            Grip::Turn if (now.turn - start.turn).abs() > f64::EPSILON => {
                vec![ObjectChange::Rotation(rotation(now.turn))]
            }
            Grip::Size(_) | Grip::Turn | Grip::Crop(_) | Grip::Slide => Vec::new(),
        }
    }

    /// Moves each selected object by `by`, in points of its page, in one step.
    fn move_objects(&mut self, by: Place, cx: &mut Context<Self>) -> Result<(), EditRefusal> {
        let command = self.change_each(|(page, object)| {
            let frame = frame_of(object).moved(by);
            let place = self.floating_place(page, frame, object.properties.moves_with_text)?;
            Some(vec![ObjectChange::Place(place)])
        });
        command.map_or(Ok(()), |command| self.run_command(command, cx).map(drop))
    }

    /// Whether `place` is a side of the character of `object`, where a move leaves it.
    fn at_object(&self, place: TextPlace, object: &PlacedObject) -> bool {
        self.doc
            .object_range(object)
            .is_some_and(|(start, end)| start.at == place.at || end.at == place.at)
    }

    /// The place that keeps the upright corner of a floating `object` at that of `now`, when a
    /// change of its frame from `start` moved the corner.
    fn kept_place(
        &self,
        page: usize,
        (start, now): (Frame, Frame),
        object: &PlacedObject,
    ) -> Option<ObjectChange> {
        let (before, after) = (start.upright(), now.upright());
        let moved = (before.left - after.left).hypot(before.top - after.top) > 1e-6;
        (object.properties.wrap.floats() && moved)
            .then(|| self.floating_place(page, now, object.properties.moves_with_text))
            .flatten()
            .map(ObjectChange::Place)
    }

    /// The place of a floating object whose frame is `frame`, in points of page `page`: on the
    /// page that holds its middle.
    fn floating_place(
        &self,
        page: usize,
        frame: Frame,
        moves_with_text: bool,
    ) -> Option<ObjectPlace> {
        let middle = Rect {
            left: frame.middle.0,
            top: frame.middle.1,
            width: 0.0,
            height: 0.0,
        };
        let middle = self.viewport.page_rect_in_viewport(page, middle)?;
        let PagePoint { page, x, y } = self.viewport.page_point_at((middle.left, middle.top))?;
        let corner = Frame {
            middle: (x, y),
            ..frame
        }
        .upright();
        self.doc.object_place(
            page,
            (length(corner.left), length(corner.top)),
            moves_with_text,
        )
    }

    /// Makes `changes` of the drawing `object` in one step, and keeps it selected.
    ///
    /// # Errors
    ///
    /// Returns the session's refusal, which changes nothing.
    fn change_object(
        &mut self,
        object: NodeKey,
        changes: Vec<ObjectChange>,
        cx: &mut Context<Self>,
    ) -> Result<(), EditRefusal> {
        self.run_command(EditorCommand::EditObject { object, changes }, cx)?;
        self.follow_object(object);
        Ok(())
    }

    /// Keeps `object` selected after an edit of it, which can have moved the character of one
    /// in line with the text: searched from the page that showed the selected object last. An
    /// edit after which no page shows it ends the choice.
    fn follow_object(&mut self, object: NodeKey) {
        let last = (self.objects.selected.get())
            .filter(|selected| selected.node == object)
            .map_or(0, |selected| selected.page);
        let Some((page, shown)) = self.find_object(object, last) else {
            self.objects.selected.set(None);
            return;
        };
        if let Some((start, end)) = self.doc.object_range(&shown) {
            self.viewport.set_selection(Some((start, end)));
            self.selection_from_core();
        }
        self.objects.selected.set(Some(Selected {
            node: object,
            page,
            selection: self.doc.session().selection(),
        }));
    }

    /// The command that `command` is while an object is selected: a copy, a cut or a deletion
    /// is the object's, an image file that Change picture asked for takes its picture's place,
    /// a caption goes beside a floating object, and a change of the selected objects names them.
    /// A copy or a cut of several objects, which the clipboard's one drawing cannot hold, does
    /// nothing.
    pub(crate) fn command_for_object(&mut self, command: EditorCommand) -> EditorCommand {
        let replaces = self.objects.replaces.take();
        if let EditorCommand::InsertImage { bytes, .. } = &command
            && let Some(object) = replaces
        {
            return EditorCommand::EditObject {
                object,
                changes: vec![ObjectChange::Picture(bytes.clone())],
            };
        }
        if matches!(command, EditorCommand::OpenInsertImage) {
            self.objects.replaces = replaces;
        }
        let whole = matches!(
            command,
            EditorCommand::Copy
                | EditorCommand::Cut
                | EditorCommand::DeleteSelection
                | EditorCommand::DeleteBackward
                | EditorCommand::DeleteForward
                | EditorCommand::ChangeSelectedObject(_)
        );
        if let EditorCommand::InsertCaption {
            label,
            text,
            above,
            place: None,
        } = command
        {
            let place = self.caption_place(above);
            return EditorCommand::InsertCaption {
                label,
                text,
                above,
                place,
            };
        }
        let Some((_, chosen)) = whole.then(|| self.selected_object()).flatten() else {
            return command;
        };
        let object = chosen.node;
        let several = !self.objects.also.is_empty();
        let named = match &command {
            EditorCommand::Copy | EditorCommand::Cut if several => {
                Some(EditorCommand::EditObjects(Vec::new()))
            }
            EditorCommand::Copy => Some(EditorCommand::CopyObject { object, cut: false }),
            EditorCommand::Cut => Some(EditorCommand::CopyObject { object, cut: true }),
            EditorCommand::ChangeSelectedObject(ObjectAction::Group) => self.group_command(),
            EditorCommand::ChangeSelectedObject(action) => {
                self.change_each(|placed| self.changes_for(action, placed))
            }
            _ => self.change_each(|_| Some(vec![ObjectChange::Delete])),
        };
        named.unwrap_or(command)
    }

    /// Where a caption `above` or below the selected object goes: in a box of its own beside a
    /// floating one, and else at the paragraph that holds it. None without an object.
    fn caption_place(&self, above: bool) -> Option<CaptionPlace> {
        let (page, object) = self.selected_object()?;
        let paragraph = object.paragraph;
        if !object.properties.wrap.floats() {
            return Some(if above {
                CaptionPlace::Above(paragraph)
            } else {
                CaptionPlace::Below(paragraph)
            });
        }
        let bounds = frame_of(&object).bounds();
        let top = if above {
            (bounds.top - CAPTION_HEIGHT).max(0.0)
        } else {
            bounds.bottom()
        };
        let at = self.doc.object_place(
            page,
            (length(bounds.left), length(top)),
            object.properties.moves_with_text,
        )?;
        Some(CaptionPlace::Beside {
            object: object.node,
            at,
        })
    }

    /// The changes of the document that `action` makes of `object`; none for one that the view
    /// carries out.
    fn changes_for(
        &self,
        action: &ObjectAction,
        (page, object): (usize, &PlacedObject),
    ) -> Option<Vec<ObjectChange>> {
        let here = |with_text| self.floating_place(page, frame_of(object), with_text);
        let own = &object.properties;
        Some(match action {
            ObjectAction::Wrap(wrap) => vec![ObjectChange::Wrap {
                wrap: *wrap,
                at: (wrap.floats() && !own.wrap.floats())
                    .then(|| here(true))
                    .flatten(),
            }],
            ObjectAction::MoveWithText(with_text) => here(*with_text)
                .map(ObjectChange::Place)
                .into_iter()
                .collect(),
            ObjectAction::Order(order) => vec![ObjectChange::Order(*order)],
            ObjectAction::AltText(text) => vec![ObjectChange::AltText(text.clone())],
            ObjectAction::Ungroup => here(own.moves_with_text)
                .map(ObjectChange::Ungroup)
                .into_iter()
                .collect(),
            ObjectAction::Change(changes) => changes
                .iter()
                .map(|change| match change {
                    ObjectChange::Wrap { wrap, at: None }
                        if wrap.floats() && !own.wrap.floats() =>
                    {
                        let at = here(true);
                        ObjectChange::Wrap { wrap: *wrap, at }
                    }
                    change => change.clone(),
                })
                .collect(),
            _ => return None,
        })
    }

    /// Carries out `action` of the selected object that changes only the view: the crop mode,
    /// and the ask for the file of Change picture.
    pub(crate) fn act_on_object(&mut self, action: &ObjectAction, cx: &mut Context<Self>) {
        let Some((page, object)) = self.selected_object() else {
            return;
        };
        match action {
            ObjectAction::Crop if self.objects.crop.is_some() => self.keep_crop(cx),
            ObjectAction::Crop if self.edits() => self.start_crop((page, &object)),
            ObjectAction::ChangePicture => self.objects.replaces = Some(object.node),
            ObjectAction::EditWrapPoints if self.can_lay_out(action.clone()) => {
                self.toggle_outline(&object);
            }
            _ => {}
        }
        cx.notify();
    }

    /// Keeps the object that the edit `command` changed selected.
    pub(crate) fn after_object_command(&mut self, command: &EditorCommand) {
        let (object, changes) = match command {
            EditorCommand::EditObject { object, changes } => (object, changes),
            EditorCommand::EditObjects(objects) => match objects.last() {
                Some((object, changes)) => (object, changes),
                None => return,
            },
            _ => return,
        };
        if !changes.contains(&ObjectChange::Delete) {
            self.follow_object(*object);
        }
    }

    /// Selects the drawings `nodes`, each with the page that shows it.
    fn choose_nodes(&mut self, mut nodes: Vec<(NodeKey, usize)>) {
        let Some((node, page)) = nodes.pop() else {
            return;
        };
        self.objects = Objects {
            selected: Cell::new(Some(Selected {
                node,
                page,
                selection: self.doc.session().selection(),
            })),
            also: nodes,
            ..Objects::default()
        };
    }

    /// Starts the crop mode of the picture `object`.
    fn start_crop(&mut self, (page, object): (usize, &PlacedObject)) {
        if object.properties.kind != ObjectKind::Picture || object.properties.deleted {
            return;
        }
        let share = object.properties.crop.map(|part| part as f64 / CROP_WHOLE);
        let frame = frame_of(object);
        let cut = [share.left, share.top, share.right, share.bottom];
        let Some(crop) = Crop::new(frame, cut) else {
            return;
        };
        let picture = self.whole_picture(page, object, &crop);
        self.objects.crop = Some(CropMode { crop, picture });
    }

    /// The drawing of the whole picture of `object`, whose cut parts the page does not show, and
    /// its box in points of its page. A turned picture's drawing is clear around the picture.
    fn whole_picture(
        &self,
        page: usize,
        object: &PlacedObject,
        crop: &Crop,
    ) -> Option<(Arc<RenderImage>, Rect)> {
        let shown_page = self.doc.engine_page(page)?;
        let shown = image_on(shown_page.items(), object.bounds)?;
        let whole = crop.whole_frame();
        let place = whole.bounds();
        let longest = place.width.max(place.height);
        if longest > CROP_MOST_POINTS {
            return None;
        }
        let alone = ImageItem {
            x: length(whole.upright().left - place.left),
            y: length(whole.upright().top - place.top),
            width: length(whole.size.0),
            height: length(whole.size.1),
            clip: None,
            ..shown.clone()
        };
        let paper = Page::new(
            length(place.width),
            length(place.height),
            shown_page.orientation(),
            vec![Item::Image(alone)],
        );
        let inside = Frame {
            middle: (place.width / 2.0, place.height / 2.0),
            ..whole
        };
        let image = drawing::image_within(&paper, self.doc.fonts(), CROP_DPI, inside)?;
        Some((image, place))
    }

    /// Ends the crop mode and gives the picture its crop in one undo step.
    pub(crate) fn keep_crop(&mut self, cx: &mut Context<Self>) {
        let Some(mode) = self.objects.crop.take() else {
            return;
        };
        cx.notify();
        let Some((page, object)) = self.selected_object() else {
            return;
        };
        let crop = mode.crop;
        let now = crop.kept_frame();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a share of a picture's side is a small number"
        )]
        let [left, top, right, bottom] = crop
            .shares()
            .map(|share| (share * CROP_WHOLE).round() as i64);
        let sides = Edges {
            left,
            top,
            right,
            bottom,
        };
        if sides == object.properties.crop {
            return;
        }
        let mut changes = vec![ObjectChange::Crop {
            crop: sides,
            width: length(now.size.0),
            height: length(now.size.1),
        }];
        changes.extend(self.kept_place(page, (crop.start, now), &object));
        // A refusal shows as the view's refusal.
        let _ = self.change_object(object.node, changes, cx);
    }

    /// Ends what Escape ends of the selected object: its drag, else its crop mode, else its
    /// choice. Whether it ended one.
    pub(crate) fn cancel_object(&mut self, cx: &mut Context<Self>) -> bool {
        let ended = if let Some(drag) = self.objects.drag.take() {
            if let (Some(mode), Some(crop)) = (&mut self.objects.crop, drag.crop) {
                mode.crop = crop;
            }
            true
        } else if self.cancel_outline_drag() || self.objects.crop.take().is_some() {
            true
        } else {
            // The edit of an outline ends with the choice, and the caret comes back, as in Word.
            self.objects.outline = None;
            self.objects.also.clear();
            let chosen = self.selected_object().is_some();
            self.objects.selected.set(None);
            chosen
        };
        if ended {
            cx.notify();
        }
        ended
    }

    /// Ends a drag of the object without a change, as the window's loss of its activation does.
    pub(crate) fn cancel_object_drag(&mut self, cx: &mut Context<Self>) {
        if self.drags_object() {
            self.cancel_object(cx);
        }
    }

    /// Whether the crop mode is on.
    pub(crate) const fn crops(&self) -> bool {
        self.objects.crop.is_some()
    }

    /// Whether typed text goes nowhere, as in Word while a floating object is selected.
    pub(crate) fn object_takes_text(&self) -> bool {
        self.selected_object()
            .is_some_and(|(_, object)| self.crops() || object.properties.wrap.floats())
    }

    /// The pointer's shape over the selected object's handles and over an object at the viewport
    /// point `at`; and over the whole window while a drag lasts.
    pub(crate) fn object_shape(&self, at: (f64, f64)) -> Option<(CursorStyle, bool)> {
        if self.edits_outline() {
            return self.outline_shape(at);
        }
        let floats = || {
            self.selected_object()
                .is_some_and(|(_, object)| object.properties.wrap.floats())
        };
        let shape = |grip: Grip, turn: f64, dragged: bool| match grip {
            Grip::Size(handle) | Grip::Crop(handle) => size_shape(handle.direction(turn)),
            Grip::Turn => CursorStyle::ClosedHand,
            Grip::Body => body_shape(floats(), dragged),
            Grip::Slide => body_shape(false, dragged),
        };
        if let Some(drag) = &self.objects.drag {
            return Some((shape(drag.grip, drag.now.turn, drag.moves), true));
        }
        if let Some((grip, _, frame)) = self.grip_at(at) {
            return Some((shape(grip, frame.turn, false), false));
        }
        let (_, object) = self.object_at(at)?;
        let movable = self.edits() && !object.properties.deleted;
        let style = if movable {
            body_shape(object.properties.wrap.floats(), false)
        } else {
            CursorStyle::Arrow
        };
        Some((style, false))
    }

    /// The selected picture or shape and its box in the viewport, for the chrome's controls
    /// beside it.
    #[must_use]
    pub fn object_on_page(&self) -> Option<ObjectOnPage> {
        let (page, object) = self.selected_object()?;
        let place = self.frame_in_viewport(page, frame_of(&object))?.bounds();
        let (can_group, can_ungroup) = self.can_group();
        Some(ObjectOnPage {
            place,
            outlining: self.edits_outline(),
            can_outline: self.can_edit_outline(&object),
            count: self.objects.also.len() + 1,
            can_group,
            can_ungroup,
            border: self.doc.source().picture_border(object.node),
            properties: object.properties,
            cropping: self.crops(),
            dragged: self.objects.drag.is_some_and(|drag| drag.moves) || self.drags_outline(),
        })
    }

    /// What the pages show over the selected object now.
    pub(crate) fn object_drawing(&self) -> Option<ObjectDrawing> {
        let (page, object) = self.selected_object()?;
        let start = frame_of(&object);
        if let Some(mode) = &self.objects.crop {
            let place = |rect| self.viewport.page_rect_in_viewport(page, rect);
            return Some(ObjectDrawing {
                frame: self.frame_in_viewport(page, mode.crop.kept_frame())?,
                crop: Some(CropDrawing {
                    whole: self.frame_in_viewport(page, mode.crop.whole_frame())?,
                    picture: mode.picture.as_ref().and_then(|(image, rect)| {
                        // A slide moves the picture under its crop.
                        let begun = Crop::new(start, self.first_cut(&object))?.whole_frame();
                        let now = mode.crop.whole_frame();
                        let by = (now.middle.0 - begun.middle.0, now.middle.1 - begun.middle.1);
                        let rect = Rect {
                            left: rect.left + by.0,
                            top: rect.top + by.1,
                            ..*rect
                        };
                        Some((image.clone(), place(rect)?))
                    }),
                }),
                outline: None,
                others: Vec::new(),
                handles: true,
                turns: false,
                ghost: None,
                drop: None,
                anchor: None,
            });
        }
        let drag = self.objects.drag.filter(|drag| drag.moves);
        let now = drag.map_or(start, |drag| drag.now);
        let from = self.frame_in_viewport(page, start)?;
        let frame = self.frame_in_viewport(page, now)?;
        let ghost = drag
            .filter(|drag| drag.grip != Grip::Turn && start.turn == 0.0)
            .and_then(|_| {
                Some(Ghost {
                    image: self.viewport.page_image(page)?,
                    page: self.viewport.page_box(page)?,
                    from: from.upright(),
                    to: frame.upright(),
                })
            });
        let several = !self.objects.also.is_empty();
        let editable = self.edits() && !object.properties.deleted && !several;
        let by = (now.middle.0 - start.middle.0, now.middle.1 - start.middle.1);
        Some(ObjectDrawing {
            frame,
            crop: None,
            outline: self.outline_on_page(),
            others: self.other_frames(by),
            handles: editable,
            turns: editable && turns(object.properties.kind),
            ghost,
            drop: drag
                .and_then(|drag| drag.drop)
                .and_then(|place| self.viewport.caret_box_at(place)),
            anchor: self.anchor_line(page, &object),
        })
    }

    /// The left end of the first line of the paragraph that holds the floating `object` of page
    /// `page`: at the margin of the page, or in a text of columns where the paragraph starts.
    fn anchor_line(&self, page: usize, object: &PlacedObject) -> Option<Rect> {
        if !object.properties.wrap.floats() {
            return None;
        }
        let start = EditPosition::new(object.paragraph, 0, Affinity::After);
        let line = self.viewport.caret_box_at(self.doc.text_place_of(start)?)?;
        let setup = self.doc.source().page_setup(start);
        if setup.columns > 1 {
            return Some(line);
        }
        let twips = i64::from(setup.margin_left_twips) + i64::from(setup.gutter_twips);
        let margin = Rect {
            left: points(Length::from_twips(twips)?),
            top: 0.0,
            width: 0.0,
            height: 0.0,
        };
        let margin = self.viewport.page_rect_in_viewport(page, margin)?;
        Some(Rect {
            left: margin.left,
            ..line
        })
    }

    /// The shares that the markup of `object` cuts off its picture.
    fn first_cut(&self, object: &PlacedObject) -> [f64; 4] {
        let share = object.properties.crop.map(|part| part as f64 / CROP_WHOLE);
        [share.left, share.top, share.right, share.bottom]
    }
}

/// The turn of `degrees` in 60,000ths of a degree, from 0 up to a full turn.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a turn is less than a full turn"
)]
fn rotation(degrees: f64) -> i64 {
    ((degrees * FULL_TURN as f64 / 360.0).round() as i64).rem_euclid(FULL_TURN)
}
