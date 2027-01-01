//! The Layout dialog of the selected picture or shape, with Word's three tabs: where it stands,
//! how the text flows around it, and its size. OK makes all its changes in one undo step, and
//! only the changes: a value that the person left alone stays as the document has it. An object
//! in line with the text has no position and no distances until it takes another wrapping.

use f_office::{Edges, Length};
use gpui::{
    AnyElement, App, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, Styled as _, Subscription, Window, div, px,
};
use gpui_component::{
    Disableable as _, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    input::{Input, InputEvent, InputState},
    radio::Radio,
};

use super::{LengthField, choice_list, field, focus_field, labeled, set_text, text_of};
use crate::chrome::{ChromeState, EditorShell, ObjectLayout, heading, tagged, wrap_face};
use crate::contract::{
    AcrossAlign, AcrossFrom, AxisPlace, DownAlign, DownFrom, EditorCommand, MeasurementUnit,
    ObjectAction, ObjectChange, ObjectPosition, ObjectWrap, WrapSides,
};
use crate::i18n::{MessageKey, t};
use crate::theme::{ChromeTheme, size};

/// The units of a turn in a degree.
const PER_DEGREE: f64 = 60_000.0;

/// The height of the tabs' part, so that the dialog keeps its size from tab to tab.
const BODY_HEIGHT: f32 = 268.0;

/// The ids of the tabs' buttons, in the order of Word's dialog.
const TABS: [(Tab, &str, MessageKey); 3] = [
    (
        Tab::Position,
        "layout-tab-position",
        MessageKey::EditorDialogLayoutPosition,
    ),
    (
        Tab::Wrapping,
        "layout-tab-wrapping",
        MessageKey::EditorDialogLayoutTextWrapping,
    ),
    (Tab::Size, "layout-tab-size", MessageKey::EditorMenuSize),
];

/// The wraps, in the order of Word's dialog.
const WRAPS: [ObjectWrap; 7] = [
    ObjectWrap::InLine,
    ObjectWrap::Square,
    ObjectWrap::Tight,
    ObjectWrap::Through,
    ObjectWrap::TopAndBottom,
    ObjectWrap::Behind,
    ObjectWrap::InFront,
];

const ACROSS_AREAS: [(AcrossFrom, MessageKey); 8] = [
    (AcrossFrom::Margin, MessageKey::EditorDialogLayoutAreaMargin),
    (AcrossFrom::Page, MessageKey::CommonPage),
    (AcrossFrom::Column, MessageKey::EditorDialogLayoutAreaColumn),
    (
        AcrossFrom::Character,
        MessageKey::EditorDialogLayoutAreaCharacter,
    ),
    (
        AcrossFrom::LeftMargin,
        MessageKey::EditorDialogLayoutAreaLeftMargin,
    ),
    (
        AcrossFrom::RightMargin,
        MessageKey::EditorDialogLayoutAreaRightMargin,
    ),
    (
        AcrossFrom::InsideMargin,
        MessageKey::EditorDialogLayoutAreaInsideMargin,
    ),
    (
        AcrossFrom::OutsideMargin,
        MessageKey::EditorDialogLayoutAreaOutsideMargin,
    ),
];

const DOWN_AREAS: [(DownFrom, MessageKey); 8] = [
    (DownFrom::Margin, MessageKey::EditorDialogLayoutAreaMargin),
    (DownFrom::Page, MessageKey::CommonPage),
    (
        DownFrom::Paragraph,
        MessageKey::EditorDialogLayoutAreaParagraph,
    ),
    (DownFrom::Line, MessageKey::EditorDialogLayoutAreaLine),
    (
        DownFrom::TopMargin,
        MessageKey::EditorDialogLayoutAreaTopMargin,
    ),
    (
        DownFrom::BottomMargin,
        MessageKey::EditorDialogLayoutAreaBottomMargin,
    ),
    (
        DownFrom::InsideMargin,
        MessageKey::EditorDialogLayoutAreaInsideMargin,
    ),
    (
        DownFrom::OutsideMargin,
        MessageKey::EditorDialogLayoutAreaOutsideMargin,
    ),
];

const ACROSS_SIDES: [(AcrossAlign, MessageKey); 5] = [
    (AcrossAlign::Left, MessageKey::EditorAlignLeft),
    (AcrossAlign::Center, MessageKey::EditorAlignCenter),
    (AcrossAlign::Right, MessageKey::EditorAlignRight),
    (
        AcrossAlign::Inside,
        MessageKey::EditorDialogLayoutAlignInside,
    ),
    (
        AcrossAlign::Outside,
        MessageKey::EditorDialogLayoutAlignOutside,
    ),
];

const DOWN_SIDES: [(DownAlign, MessageKey); 5] = [
    (DownAlign::Top, MessageKey::EditorDialogPageSetupTop),
    (DownAlign::Center, MessageKey::EditorAlignCenter),
    (DownAlign::Bottom, MessageKey::EditorDialogPageSetupBottom),
    (DownAlign::Inside, MessageKey::EditorDialogLayoutAlignInside),
    (
        DownAlign::Outside,
        MessageKey::EditorDialogLayoutAlignOutside,
    ),
];

const TEXT_SIDES: [(WrapSides, MessageKey); 4] = [
    (WrapSides::Both, MessageKey::EditorDialogLayoutBothSides),
    (WrapSides::Left, MessageKey::EditorDialogLayoutLeftOnly),
    (WrapSides::Right, MessageKey::EditorDialogLayoutRightOnly),
    (
        WrapSides::Largest,
        MessageKey::EditorDialogLayoutLargestOnly,
    ),
];

/// A tab of the dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Position,
    Wrapping,
    Size,
}

/// A check box of the Position tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    WithText,
    Lock,
    Overlap,
    InCell,
}

/// What the dialog gives an object: its fields read together.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Wanted {
    wrap: ObjectWrap,
    position: ObjectPosition,
    sides: WrapSides,
    distances: Edges<Length>,
    size: (Length, Length),
    rotation: i64,
    keeps_aspect: bool,
}

/// The changes that take an object from `before` to `after`, in the order in which each finds
/// what it needs: a wrap before the place and the distances that only a floating object has.
fn changes(before: &Wanted, after: &Wanted) -> Vec<ObjectChange> {
    let mut changes = Vec::new();
    let mut when = |differs: bool, change: ObjectChange| {
        if differs {
            changes.push(change);
        }
    };
    when(
        before.wrap != after.wrap,
        ObjectChange::Wrap {
            wrap: after.wrap,
            at: None,
        },
    );
    when(
        before.size != after.size,
        ObjectChange::Size {
            width: after.size.0,
            height: after.size.1,
        },
    );
    when(
        before.rotation != after.rotation,
        ObjectChange::Rotation(after.rotation),
    );
    if after.wrap.floats() {
        // An object that starts to float stands where it stood; its position is the next dialog's.
        when(
            before.wrap.floats() && before.position != after.position,
            ObjectChange::Position(after.position),
        );
        let sides = if beside(after.wrap) {
            after.sides
        } else {
            WrapSides::Both
        };
        when(
            (before.sides, before.distances) != (after.sides, after.distances),
            ObjectChange::TextWrapping {
                sides,
                distances: after.distances,
            },
        );
    }
    when(
        before.keeps_aspect != after.keeps_aspect,
        ObjectChange::KeepAspect(after.keeps_aspect),
    );
    changes
}

/// Whether text runs beside an object of this wrap.
const fn beside(wrap: ObjectWrap) -> bool {
    matches!(
        wrap,
        ObjectWrap::Square | ObjectWrap::Tight | ObjectWrap::Through
    )
}

/// `length` in twips, to the nearest.
fn twips(length: Length) -> i32 {
    (length.points_f64() * 20.0).round() as i32
}

/// The turn in 60,000ths of a degree that the person typed, from 0 up to a full turn.
fn parse_turn(text: &str) -> Option<i64> {
    let text = text.trim().trim_end_matches('°').trim_end();
    let degrees: f64 = text.replace(',', ".").parse().ok()?;
    (degrees.abs() <= 3600.0)
        .then(|| (degrees.rem_euclid(360.0) * PER_DEGREE).round() as i64 % (360 * 60_000))
}

/// The turn `rotation` as the field shows it, such as `30°`.
fn turn_text(rotation: i64) -> String {
    let degrees = (rotation as f64 / PER_DEGREE * 100.0).round() / 100.0;
    format!("{degrees}°")
}

/// The Layout dialog's fields.
pub(super) struct ObjectLayoutForm {
    tab: Tab,
    unit: MeasurementUnit,
    /// What the dialog opened with, and its fields as read then.
    shown: Option<(ObjectLayout, Wanted)>,
    /// The choices of the lists, the buttons and the check boxes.
    wanted: Option<Wanted>,
    across: LengthField,
    down: LengthField,
    /// The distances from the text: the top, the bottom, the left and the right.
    distances: [LengthField; 4],
    height: LengthField,
    width: LengthField,
    rotation: Entity<InputState>,
    _linked: [Subscription; 2],
}

impl ObjectLayoutForm {
    pub(super) fn new(window: &mut Window, cx: &mut Context<EditorShell>) -> ObjectLayoutForm {
        let (height, width) = (LengthField::new(window, cx), LengthField::new(window, cx));
        let link = |field: &LengthField,
                    by_width: bool,
                    window: &mut Window,
                    cx: &mut Context<EditorShell>| {
            cx.subscribe_in(
                &field.input,
                window,
                move |shell: &mut EditorShell, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        shell.keep_ratio(by_width, window, cx);
                    }
                },
            )
        };
        let linked = [
            link(&width, true, window, cx),
            link(&height, false, window, cx),
        ];
        ObjectLayoutForm {
            tab: Tab::Position,
            unit: MeasurementUnit::Inches,
            shown: None,
            wanted: None,
            across: LengthField::new(window, cx),
            down: LengthField::new(window, cx),
            distances: std::array::from_fn(|_| LengthField::new(window, cx)),
            height,
            width,
            rotation: field(window, cx),
            _linked: linked,
        }
    }

    /// The fields read together; an error for text that is no length or no turn, for a distance
    /// below zero and for a size of nothing.
    fn read(&self, cx: &App) -> Result<Wanted, ()> {
        let (layout, before) = self.shown.as_ref().ok_or(())?;
        let mut wanted = self.wanted.ok_or(())?;
        // A field that shows the length as it was gives it back to the last unit.
        let read = |field: &LengthField, own: Length| -> Result<Length, ()> {
            let typed = field.length(self.unit, cx)?.ok_or(())?;
            if typed == twips(own) {
                return Ok(own);
            }
            Length::from_twips(i64::from(typed)).ok_or(())
        };
        let offset_of = |place: Option<Length>| place.unwrap_or(Length::ZERO);
        let (own_across, own_down) = (
            match before.position.across.1 {
                AxisPlace::Offset(at) => Some(at),
                AxisPlace::Align(_) => None,
            },
            match before.position.down.1 {
                AxisPlace::Offset(at) => Some(at),
                AxisPlace::Align(_) => None,
            },
        );
        if layout.properties.wrap.floats() {
            if let AxisPlace::Offset(_) = wanted.position.across.1 {
                let at = read(&self.across, offset_of(own_across))?;
                wanted.position.across.1 = AxisPlace::Offset(at);
            }
            if let AxisPlace::Offset(_) = wanted.position.down.1 {
                let at = read(&self.down, offset_of(own_down))?;
                wanted.position.down.1 = AxisPlace::Offset(at);
            }
        }
        if wanted.wrap.floats() {
            let own = before.distances;
            let [top, bottom, left, right] = &self.distances;
            wanted.distances = Edges {
                left: read(left, own.left)?,
                top: read(top, own.top)?,
                right: read(right, own.right)?,
                bottom: read(bottom, own.bottom)?,
            };
            let each = wanted.distances;
            if [each.left, each.top, each.right, each.bottom]
                .iter()
                .any(|side| *side < Length::ZERO)
            {
                return Err(());
            }
        }
        wanted.size = (
            read(&self.width, before.size.0)?,
            read(&self.height, before.size.1)?,
        );
        // A line that lies level or upright has a side of nothing, and keeps it.
        let fits = |side: Length, own: Length| side > Length::ZERO || side == own;
        if !fits(wanted.size.0, before.size.0) || !fits(wanted.size.1, before.size.1) {
            return Err(());
        }
        let turn = text_of(&self.rotation, cx);
        if *turn != *turn_text(before.rotation) {
            wanted.rotation = parse_turn(&turn).ok_or(())?;
        }
        Ok(wanted)
    }
}

/// The first values of the dialog's fields for an object of `layout`: a position that the markup
/// gives as parts of a page shows as its place on the page, and stays unless the person changes it.
fn first(layout: &ObjectLayout) -> Wanted {
    let own = &layout.properties;
    let position = layout.position.unwrap_or_else(|| {
        ObjectPosition::new(
            (AcrossFrom::Page, AxisPlace::Offset(layout.on_page.0)),
            (DownFrom::Page, AxisPlace::Offset(layout.on_page.1)),
        )
    });
    Wanted {
        wrap: own.wrap,
        position,
        sides: layout.sides,
        distances: layout.distances,
        size: (own.width, own.height),
        rotation: own.rotation,
        keeps_aspect: layout.keeps_aspect,
    }
}

/// The name that `names` gives `value`.
fn name_of<T: Copy + PartialEq>(names: &[(T, MessageKey)], value: T, cx: &App) -> SharedString {
    let found = names.iter().find(|(known, _)| *known == value);
    found.map_or_else(SharedString::default, |(_, key)| t(cx, *key))
}

fn names<T: Copy>(names: &[(T, MessageKey)], cx: &App) -> Vec<(T, SharedString)> {
    names
        .iter()
        .map(|(value, key)| (*value, t(cx, *key)))
        .collect()
}

impl EditorShell {
    pub(super) fn open_object_layout(
        &mut self,
        state: &ChromeState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(layout) = (self.target.object_layout)(cx) else {
            self.dialogs.focus.focus(window, cx);
            return;
        };
        let unit = state.view.unit;
        let wanted = first(&layout);
        let form = &mut self.dialogs.object_layout;
        form.unit = unit;
        // An object in line with the text has its first choice on the second tab.
        form.tab = if layout.properties.wrap.floats() {
            Tab::Position
        } else {
            Tab::Wrapping
        };
        form.wanted = Some(wanted);
        let offsets = (
            match wanted.position.across.1 {
                AxisPlace::Offset(at) => at,
                AxisPlace::Align(_) => Length::ZERO,
            },
            match wanted.position.down.1 {
                AxisPlace::Offset(at) => at,
                AxisPlace::Align(_) => Length::ZERO,
            },
        );
        form.across.show(Some(twips(offsets.0)), unit, window, cx);
        form.down.show(Some(twips(offsets.1)), unit, window, cx);
        let own = wanted.distances;
        for (field, side) in
            (form.distances.iter_mut()).zip([own.top, own.bottom, own.left, own.right])
        {
            field.show(Some(twips(side)), unit, window, cx);
        }
        form.width
            .show(Some(twips(wanted.size.0)), unit, window, cx);
        form.height
            .show(Some(twips(wanted.size.1)), unit, window, cx);
        set_text(&form.rotation, turn_text(wanted.rotation), window, cx);
        form.shown = Some((layout, wanted));
        self.focus_layout_tab(window, cx);
    }

    /// Puts the focus into the first field of the open tab, or on the dialog for a tab of
    /// choices.
    fn focus_layout_tab(&self, window: &mut Window, cx: &mut Context<Self>) {
        let form = &self.dialogs.object_layout;
        if form.tab == Tab::Size {
            focus_field(&form.height.input, window, cx);
        } else {
            self.dialogs.focus.focus(window, cx);
        }
    }

    /// Gives the other side of the size its share when the person types one, while the ratio of
    /// the two stays.
    fn keep_ratio(&mut self, by_width: bool, window: &mut Window, cx: &mut Context<Self>) {
        let form = &mut self.dialogs.object_layout;
        let (Some((_, before)), Some(wanted)) = (&form.shown, form.wanted) else {
            return;
        };
        let (typed, other) = if by_width {
            (&form.width, &mut form.height)
        } else {
            (&form.height, &mut form.width)
        };
        if !wanted.keeps_aspect || !typed.input.read(cx).focus_handle(cx).is_focused(window) {
            return;
        }
        let (width, height) = (before.size.0.points_f64(), before.size.1.points_f64());
        let ratio = if by_width {
            height / width
        } else {
            width / height
        };
        if let Ok(Some(side)) = typed.length(form.unit, cx)
            && ratio.is_finite()
            && side > 0
        {
            let share = (f64::from(side) * ratio).round().max(1.0) as i32;
            other.show(Some(share), form.unit, window, cx);
        }
    }

    pub(super) fn apply_object_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = &self.dialogs.object_layout;
        let Some((_, before)) = form.shown.as_ref() else {
            self.close_dialog(window, cx);
            return;
        };
        let Ok(wanted) = form.read(cx) else {
            self.dialog_message(t(cx, MessageKey::EditorDialogInvalidMeasurement), cx);
            return;
        };
        let changes = changes(before, &wanted);
        if changes.is_empty() {
            self.close_dialog(window, cx);
            return;
        }
        let command = EditorCommand::ChangeSelectedObject(ObjectAction::Change(changes));
        self.apply_from_dialog(command, window, cx);
    }

    /// Changes the dialog's choices by `change`.
    fn choose_layout(&mut self, change: impl FnOnce(&mut Wanted), cx: &mut Context<Self>) {
        if let Some(wanted) = &mut self.dialogs.object_layout.wanted {
            change(wanted);
            cx.notify();
        }
    }

    /// Sets a check box of the Position tab. Move object with text counts the height from the
    /// paragraph or from the page, and the object stays where it is.
    fn choose_position(
        &mut self,
        choice: Choice,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = &mut self.dialogs.object_layout;
        let (Some(wanted), Some((layout, _))) = (&mut form.wanted, &form.shown) else {
            return;
        };
        let position = &mut wanted.position;
        match choice {
            Choice::Lock => position.lock_anchor = on,
            Choice::Overlap => position.allow_overlap = on,
            Choice::InCell => position.in_cell = on,
            Choice::WithText => {
                let (from, top) = match layout.with_text.filter(|_| on) {
                    Some((_, top)) => (DownFrom::Paragraph, top),
                    None if on => return,
                    None => (DownFrom::Page, layout.on_page.1),
                };
                position.down = (from, AxisPlace::Offset(top));
                form.down.show(Some(twips(top)), form.unit, window, cx);
            }
        }
        cx.notify();
    }

    /// Gives the size fields the picture's own size, and no turn.
    fn reset_layout_size(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = &mut self.dialogs.object_layout;
        let own = form.shown.as_ref().and_then(|(layout, _)| layout.own_size);
        if let Some((width, height)) = own {
            form.width.show(Some(twips(width)), form.unit, window, cx);
            form.height.show(Some(twips(height)), form.unit, window, cx);
            set_text(&form.rotation, turn_text(0), window, cx);
            cx.notify();
        }
    }

    pub(super) fn render_object_layout(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let form = &self.dialogs.object_layout;
        let (Some((layout, _)), Some(wanted)) = (form.shown.clone(), form.wanted) else {
            return div().into_any_element();
        };
        let tab = form.tab;
        let tabs = TABS.map(|(each, id, name)| {
            tagged(
                id,
                Button::new(id)
                    .ghost()
                    .small()
                    .selected(each == tab)
                    .label(t(cx, name))
                    .on_click(cx.listener(move |shell, _, window, cx| {
                        shell.dialogs.object_layout.tab = each;
                        shell.focus_layout_tab(window, cx);
                        cx.notify();
                    })),
            )
        });
        let body = match tab {
            Tab::Position if layout.properties.wrap.floats() => self.position_tab(&wanted, cx),
            Tab::Position => div()
                .debug_selector(|| "layout-needs-wrapping".to_owned())
                .text_color(ChromeTheme::palette(cx).muted.hsla())
                .child(t(cx, MessageKey::EditorDialogLayoutNeedsWrapping)),
            Tab::Wrapping => self.wrapping_tab(&wanted, cx),
            Tab::Size => self.size_tab(&layout, &wanted, cx),
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_1()
                    .pb_1()
                    .border_b_1()
                    .border_color(ChromeTheme::palette(cx).line.hsla())
                    .children(tabs),
            )
            .child(div().min_h(px(BODY_HEIGHT)).child(body))
            .into_any_element()
    }

    fn position_tab(&self, wanted: &Wanted, cx: &mut Context<Self>) -> gpui::Div {
        let form = &self.dialogs.object_layout;
        let position = wanted.position;
        let (across_from, across) = position.across;
        let (down_from, down) = position.down;
        let across_side = match across {
            AxisPlace::Align(side) => Some(side),
            AxisPlace::Offset(_) => None,
        };
        let down_side = match down {
            AxisPlace::Align(side) => Some(side),
            AxisPlace::Offset(_) => None,
        };
        let across_kind = kind_of_place(
            ["layout-across-side-kind", "layout-across-offset-kind"],
            across_side.is_some(),
            |wanted, side| {
                wanted.position.across.1 = if side {
                    AxisPlace::Align(AcrossAlign::Left)
                } else {
                    AxisPlace::Offset(Length::ZERO)
                };
            },
            cx,
        );
        let down_kind = kind_of_place(
            ["layout-down-side-kind", "layout-down-offset-kind"],
            down_side.is_some(),
            |wanted, side| {
                let down = &mut wanted.position.down;
                if side && down.0 == DownFrom::Paragraph {
                    // Word offers no side of a paragraph.
                    down.0 = DownFrom::Margin;
                }
                down.1 = if side {
                    AxisPlace::Align(DownAlign::Top)
                } else {
                    AxisPlace::Offset(Length::ZERO)
                };
            },
            cx,
        );
        let across_place = match across_side {
            Some(side) => choice_list(
                "layout-across-side",
                names(&ACROSS_SIDES, cx),
                Some(side),
                name_of(&ACROSS_SIDES, side, cx),
                |shell, side, _, cx| {
                    shell.choose_layout(
                        |wanted| wanted.position.across.1 = AxisPlace::Align(side),
                        cx,
                    );
                },
                cx,
            ),
            None => length_input("layout-across-offset", &form.across),
        };
        let down_place = match down_side {
            Some(side) => choice_list(
                "layout-down-side",
                names(&DOWN_SIDES, cx),
                Some(side),
                name_of(&DOWN_SIDES, side, cx),
                |shell, side, _, cx| {
                    shell.choose_layout(
                        |wanted| wanted.position.down.1 = AxisPlace::Align(side),
                        cx,
                    );
                },
                cx,
            ),
            None => length_input("layout-down-offset", &form.down),
        };
        let across_area = choice_list(
            "layout-across-area",
            names(&ACROSS_AREAS, cx),
            Some(across_from),
            name_of(&ACROSS_AREAS, across_from, cx),
            |shell, from, _, cx| {
                shell.choose_layout(|wanted| wanted.position.across.0 = from, cx);
            },
            cx,
        );
        let mut down_areas = names(&DOWN_AREAS, cx);
        if down_side.is_some() {
            down_areas.retain(|(from, _)| *from != DownFrom::Paragraph);
        }
        let down_area = choice_list(
            "layout-down-area",
            down_areas,
            Some(down_from),
            name_of(&DOWN_AREAS, down_from, cx),
            |shell, from, _, cx| {
                shell.choose_layout(|wanted| wanted.position.down.0 = from, cx);
            },
            cx,
        );
        let muted = ChromeTheme::palette(cx).muted.hsla();
        let relative = t(cx, MessageKey::EditorDialogLayoutRelativeTo);
        let row = |place: gpui::Div, area: gpui::Div| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(div().w(px(160.0)).child(place))
                .child(div().text_color(muted).child(relative.clone()))
                .child(area)
        };
        let with_text = matches!(down_from, DownFrom::Paragraph | DownFrom::Line);
        let box_of = |id: &'static str, name: MessageKey, on: bool, choice: Choice| {
            tagged(
                id,
                Checkbox::new(id)
                    .label(t(cx, name))
                    .checked(on)
                    .on_click(cx.listener(move |shell, on: &bool, window, cx| {
                        shell.choose_position(choice, *on, window, cx);
                    })),
            )
        };
        let boxes = [
            box_of(
                "layout-with-text",
                MessageKey::EditorObjectMoveWithText,
                with_text,
                Choice::WithText,
            ),
            box_of(
                "layout-overlap",
                MessageKey::EditorDialogLayoutAllowOverlap,
                position.allow_overlap,
                Choice::Overlap,
            ),
            box_of(
                "layout-lock-anchor",
                MessageKey::EditorDialogLayoutLockAnchor,
                position.lock_anchor,
                Choice::Lock,
            ),
            box_of(
                "layout-in-cell",
                MessageKey::EditorDialogLayoutInCell,
                position.in_cell,
                Choice::InCell,
            ),
        ];
        let [with_text, overlap, lock, in_cell] = boxes;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(heading(MessageKey::EditorDialogLayoutHorizontal, cx))
            .child(across_kind)
            .child(row(across_place, across_area))
            .child(heading(MessageKey::EditorDialogLayoutVertical, cx).pt_2())
            .child(down_kind)
            .child(row(down_place, down_area))
            .child(
                div()
                    .pt_2()
                    .flex()
                    .flex_row()
                    .gap_4()
                    .child(div().flex().flex_col().gap_2().child(with_text).child(lock))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(overlap)
                            .child(in_cell),
                    ),
            )
    }

    fn wrapping_tab(&self, wanted: &Wanted, cx: &mut Context<Self>) -> gpui::Div {
        let form = &self.dialogs.object_layout;
        let wraps = WRAPS.map(|wrap| {
            let (name, icon) = wrap_face(wrap);
            let id = SharedString::from(format!("layout-wrap-{wrap:?}"));
            div()
                .debug_selector({
                    let id = id.clone();
                    move || id.to_string()
                })
                .child(
                    Button::new(id)
                        .ghost()
                        .p_0()
                        .size(px(40.0))
                        .tooltip(t(cx, name))
                        .selected(wanted.wrap == wrap)
                        .child(icon.flat(size::LARGE_ICON, cx))
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            shell.choose_layout(|wanted| wanted.wrap = wrap, cx);
                        })),
                )
        });
        let sides = beside(wanted.wrap).then(|| {
            let list = choice_list(
                "layout-sides",
                names(&TEXT_SIDES, cx),
                Some(wanted.sides),
                name_of(&TEXT_SIDES, wanted.sides, cx),
                |shell, sides, _, cx| shell.choose_layout(|wanted| wanted.sides = sides, cx),
                cx,
            );
            labeled(t(cx, MessageKey::EditorDialogLayoutWrapSides), list, cx)
        });
        let distances = wanted.wrap.floats().then(|| {
            let [top, bottom, left, right] = &form.distances;
            let pair =
                |one: (MessageKey, &'static str, &LengthField),
                 other: (MessageKey, &'static str, &LengthField)| {
                    div().flex().flex_row().gap_4().children([one, other].map(
                        |(name, id, field)| {
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .w(px(64.0))
                                        .text_color(ChromeTheme::palette(cx).muted.hsla())
                                        .child(t(cx, name)),
                                )
                                .child(length_input(id, field))
                        },
                    ))
                };
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(heading(MessageKey::EditorDialogLayoutDistance, cx))
                .child(pair(
                    (
                        MessageKey::EditorDialogPageSetupTop,
                        "layout-distance-top",
                        top,
                    ),
                    (
                        MessageKey::EditorDialogPageSetupLeft,
                        "layout-distance-left",
                        left,
                    ),
                ))
                .child(pair(
                    (
                        MessageKey::EditorDialogPageSetupBottom,
                        "layout-distance-bottom",
                        bottom,
                    ),
                    (
                        MessageKey::EditorDialogPageSetupRight,
                        "layout-distance-right",
                        right,
                    ),
                ))
        });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(heading(MessageKey::EditorDialogLayoutWrapStyle, cx))
            .child(div().flex().flex_row().gap_1().children(wraps))
            .children(sides)
            .children(distances)
    }

    fn size_tab(
        &self,
        layout: &ObjectLayout,
        wanted: &Wanted,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let form = &self.dialogs.object_layout;
        let unit = form.unit;
        let own = layout.own_size.map(|(width, height)| {
            crate::chrome::measure::paper_text(twips(width), twips(height), unit)
        });
        let lock = tagged(
            "layout-lock-aspect",
            Checkbox::new("layout-lock-aspect")
                .label(t(cx, MessageKey::EditorDialogLayoutLockAspect))
                .checked(wanted.keeps_aspect)
                .on_click(cx.listener(|shell, on: &bool, _, cx| {
                    let on = *on;
                    shell.choose_layout(|wanted| wanted.keeps_aspect = on, cx);
                })),
        );
        let reset = tagged(
            "layout-reset",
            Button::new("layout-reset")
                .outline()
                .small()
                .label(t(cx, MessageKey::CommonReset))
                .disabled(own.is_none())
                .on_click(cx.listener(|shell, _, window, cx| shell.reset_layout_size(window, cx))),
        );
        let original = own.map(|own| {
            labeled(
                t(cx, MessageKey::EditorDialogLayoutOriginalSize),
                div().child(own),
                cx,
            )
        });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(labeled(
                t(cx, MessageKey::EditorDialogLayoutHeight),
                length_input("layout-height", &form.height),
                cx,
            ))
            .child(labeled(
                t(cx, MessageKey::EditorDialogLayoutWidth),
                length_input("layout-width", &form.width),
                cx,
            ))
            .child(labeled(
                t(cx, MessageKey::EditorDialogLayoutRotation),
                tagged(
                    "layout-rotation",
                    div().w(px(96.0)).child(Input::new(&form.rotation).small()),
                ),
                cx,
            ))
            .child(lock)
            .children(original)
            .child(div().flex().flex_row().child(reset))
    }
}

/// The choice between a side of an area and a distance from its start, whose radio buttons have
/// the names `ids`; a pick runs `pick` with whether it is the side.
fn kind_of_place(
    ids: [&'static str; 2],
    aligns: bool,
    pick: fn(&mut Wanted, bool),
    cx: &mut Context<EditorShell>,
) -> gpui::Div {
    let [side, offset] = ids;
    let radios = [
        (side, MessageKey::EditorDialogLayoutAlignment, true),
        (offset, MessageKey::EditorDialogLayoutOffset, false),
    ]
    .map(|(id, name, is_side)| {
        tagged(
            id,
            Radio::new(id)
                .label(t(cx, name))
                .checked(is_side == aligns)
                .on_click(cx.listener(move |shell, _: &bool, _, cx| {
                    shell.choose_layout(|wanted| pick(wanted, is_side), cx);
                })),
        )
    });
    div().flex().flex_row().gap_3().children(radios)
}

fn length_input(id: &'static str, field: &LengthField) -> gpui::Div {
    tagged(
        id,
        div().w(px(96.0)).child(Input::new(&field.input).small()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inch(count: i64) -> Length {
        Length::from_points(count * 72).unwrap()
    }

    fn wanted() -> Wanted {
        Wanted {
            wrap: ObjectWrap::Square,
            position: ObjectPosition::new(
                (AcrossFrom::Column, AxisPlace::Offset(inch(1))),
                (DownFrom::Paragraph, AxisPlace::Offset(Length::ZERO)),
            ),
            sides: WrapSides::Left,
            distances: Edges {
                left: inch(1),
                top: Length::ZERO,
                right: inch(1),
                bottom: Length::ZERO,
            },
            size: (inch(2), inch(1)),
            rotation: 0,
            keeps_aspect: true,
        }
    }

    #[test]
    fn a_dialog_left_as_it_was_changes_nothing() {
        assert_eq!(changes(&wanted(), &wanted()), []);
    }

    #[test]
    fn a_new_wrap_comes_first_and_one_without_text_beside_it_takes_both_sides() {
        let mut after = wanted();
        after.wrap = ObjectWrap::TopAndBottom;
        after.distances.top = inch(1);
        after.keeps_aspect = false;
        let found = changes(&wanted(), &after);
        let [
            ObjectChange::Wrap {
                wrap: ObjectWrap::TopAndBottom,
                at: None,
            },
            ObjectChange::TextWrapping {
                sides: WrapSides::Both,
                distances,
            },
            ObjectChange::KeepAspect(false),
        ] = found.as_slice()
        else {
            panic!("{found:?}")
        };
        assert_eq!(distances.top, inch(1));
    }

    #[test]
    fn an_object_in_line_takes_no_position_and_no_distances() {
        let mut before = wanted();
        before.wrap = ObjectWrap::InLine;
        let mut after = before;
        after.position.lock_anchor = true;
        after.distances.left = Length::ZERO;
        assert_eq!(changes(&before, &after), []);
        after.wrap = ObjectWrap::Square;
        let found = changes(&before, &after);
        assert!(
            !found
                .iter()
                .any(|one| matches!(one, ObjectChange::Position(_)))
        );
    }

    #[test]
    fn a_turn_reads_with_and_without_its_sign_and_stays_within_a_full_turn() {
        assert_eq!(parse_turn("30°"), Some(1_800_000));
        assert_eq!(parse_turn(" 12,5 "), Some(750_000));
        assert_eq!(parse_turn("-90"), Some(16_200_000));
        assert_eq!(parse_turn("360"), Some(0));
        assert_eq!(parse_turn("a"), None);
        assert_eq!(turn_text(750_000), "12.5°");
    }
}
