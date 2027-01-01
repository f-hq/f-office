//! Several selected objects, which Word takes with Ctrl and a click on each: they move and go
//! together, and Group makes them one object. The last one clicked is the one that the dialogs
//! and the pictures' commands show.

use f_office_units::Edges;
use gpui::{Context, Window};

use super::geometry::Frame;
use super::{frame_of, length};
use crate::contract::{
    EditorCommand, GroupMember, NodeKey, ObjectAction, ObjectChange, ObjectKind, PlacedObject,
    StoryKey,
};
use crate::view::EditorView;

impl EditorView {
    /// The selected objects with their pages, the last one clicked at the end.
    pub(crate) fn selected_objects(&self) -> Vec<(usize, PlacedObject)> {
        let Some(last) = self.selected_object() else {
            return Vec::new();
        };
        let others = self.objects.also.iter();
        others
            .filter_map(|(node, page)| self.find_object(*node, *page))
            .chain([last])
            .collect()
    }

    /// Adds the object under a press with Ctrl at `at` to the selected ones, or takes it from
    /// them; whether an object lies there. An object in line with the text is selected alone, as
    /// in Word.
    pub(crate) fn toggle_object(
        &mut self,
        at: (f64, f64),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((page, object)) = self.object_at(at) else {
            return false;
        };
        let mut chosen = self.selected_objects();
        let floats =
            |object: &PlacedObject| object.properties.wrap.floats() && !object.properties.deleted;
        if !floats(&object) || !chosen.iter().all(|(_, other)| floats(other)) {
            chosen.clear();
        }
        match chosen
            .iter()
            .position(|(_, other)| other.node == object.node)
        {
            Some(at) => {
                chosen.remove(at);
            }
            None => chosen.push((page, object)),
        }
        self.select_objects(chosen, window, cx);
        true
    }

    /// Selects `objects`, the last one as the one that the dialogs show; none for no object.
    pub(super) fn select_objects(
        &mut self,
        mut objects: Vec<(usize, PlacedObject)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((page, last)) = objects.pop() else {
            self.drop_object_choice();
            cx.notify();
            return;
        };
        self.select_object(page, &last, window, cx);
        self.objects.also = (objects.into_iter())
            .map(|(page, object)| (object.node, page))
            .collect();
    }

    /// Whether the press at `at` lies on one of several selected objects, which it keeps.
    pub(super) fn holds_choice(&self, object: NodeKey) -> bool {
        !self.objects.also.is_empty()
            && (self.selected_objects().iter()).any(|(_, chosen)| chosen.node == object)
    }

    /// The command that makes `changes_of` each selected object in one step.
    pub(super) fn change_each(
        &self,
        changes_of: impl Fn((usize, &PlacedObject)) -> Option<Vec<ObjectChange>>,
    ) -> Option<EditorCommand> {
        let chosen = self.selected_objects();
        let mut objects = Vec::with_capacity(chosen.len());
        for (page, object) in &chosen {
            objects.push((object.node, changes_of((*page, object))?));
        }
        if objects.len() == 1 {
            let (object, changes) = objects.pop()?;
            return Some(EditorCommand::EditObject { object, changes });
        }
        Some(EditorCommand::EditObjects(objects))
    }

    /// The command that puts the selected objects into one group; none for fewer than two, and
    /// for objects that stand on several pages.
    pub(super) fn group_command(&self) -> Option<EditorCommand> {
        let chosen = self.selected_objects();
        let (page, last) = chosen.last()?;
        let fits = |(on, object): &(usize, PlacedObject)| {
            let own = &object.properties;
            on == page && own.wrap.floats() && !own.deleted
        };
        if chosen.len() < 2 || !chosen.iter().all(fits) {
            return None;
        }
        let members: Vec<GroupMember> = chosen
            .iter()
            .map(|(_, object)| {
                let Edges { left, top, .. } = object.bounds;
                GroupMember::new(object.node, left, top)
            })
            .collect();
        // The group covers each of them after its turn.
        let corner = chosen
            .iter()
            .fold((f64::MAX, f64::MAX), |corner, (_, object)| {
                let bounds = frame_of(object).bounds();
                (corner.0.min(bounds.left), corner.1.min(bounds.top))
            });
        let at = self.doc.object_place(
            *page,
            (length(corner.0), length(corner.1)),
            last.properties.moves_with_text,
        )?;
        Some(EditorCommand::GroupObjects { members, at })
    }

    /// Whether Group and Ungroup can run on the selected objects now.
    pub(crate) fn can_group(&self) -> (bool, bool) {
        let one = self.objects.also.is_empty();
        let group = !one && self.can_lay_out(ObjectAction::Group) && self.group_command().is_some();
        let ungroup = one
            && self.can_lay_out(ObjectAction::Ungroup)
            && self.selected_object().is_some_and(|(_, object)| {
                let own = &object.properties;
                own.kind == ObjectKind::Group && own.wrap.floats() && !own.deleted
            });
        (group, ungroup)
    }

    /// The drawings of the document before `command`, when it makes new ones that are then
    /// selected.
    pub(crate) fn drawings_before(&self, command: &EditorCommand) -> Option<Vec<NodeKey>> {
        let makes = match command {
            EditorCommand::InsertShape(_) | EditorCommand::GroupObjects { .. } => true,
            EditorCommand::EditObject { changes, .. } => {
                matches!(changes.as_slice(), [ObjectChange::Ungroup(_)])
            }
            _ => false,
        };
        makes.then(|| self.doc.source().drawings())
    }

    /// Selects the drawings that the document did not hold `before`, unless the caret went into
    /// the text of a new text box.
    pub(crate) fn choose_new_objects(&mut self, before: &[NodeKey]) {
        let story = self.doc.session().active_story();
        if matches!(story, StoryKey::TextBox(_)) {
            return;
        }
        let page = self.viewport.current_page();
        let drawings = self.doc.source().drawings().into_iter();
        let new: Vec<(NodeKey, usize)> = drawings
            .filter(|node| !before.contains(node))
            .filter_map(|node| Some((node, self.find_object(node, page)?.0)))
            .collect();
        self.choose_nodes(new);
    }

    /// The frames in the viewport of the selected objects but the last one, `by` away from their
    /// places, in points of their pages.
    pub(super) fn other_frames(&self, by: (f64, f64)) -> Vec<Frame> {
        let mut chosen = self.selected_objects();
        chosen.pop();
        chosen
            .iter()
            .filter_map(|(page, object)| self.frame_in_viewport(*page, frame_of(object).moved(by)))
            .collect()
    }
}
