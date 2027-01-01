//! The drawings of the shared document (**Shared drawing**). One that stands in a line of text is
//! the mark [`OBJECT`] of its character, and one that floats, which takes no place in the text,
//! is a property of the paragraph that holds it, under a key with an ID of its own. Its value is
//! its whole markup. An edit that changes one part of it alone ([`ObjectPart`]) writes that part
//! under a key beside it, so that two people who change different parts at once both keep their
//! change; the bridge reads the two together as one markup. Beside a floating drawing stand the
//! tracked changes that inserted and deleted it.

use f_office::transaction::{ObjectMarkup, ObjectPart};

use crate::content::{Marks, NOTE_SEPARATOR, OBJECT};
use crate::stories::object_parts;

/// The start of the key of a floating drawing among the properties of its paragraph.
pub(crate) const FLOATING_KEY: &str = "d:";

/// The separator of the key of a drawing and the name of one of its parts.
const PART_SEPARATOR: char = '/';

/// The name of the tracked change that inserted a floating drawing.
pub(crate) const FLOATING_INSERTED: &str = "/ins";

/// The name of the tracked change that deleted a floating drawing.
pub(crate) const FLOATING_DELETED: &str = "/del";

/// The name of what a group says of the drawings that it took ([`crate::groups::Groups::value`]).
pub(crate) const FLOATING_MEMBERS: &str = "/of";

/// The names of the parts of a drawing in the keys.
const PARTS: [(ObjectPart, &str); ObjectPart::ALL.len()] = [
    (ObjectPart::Size, "size"),
    (ObjectPart::Reach, "reach"),
    (ObjectPart::Turn, "turn"),
    (ObjectPart::Crop, "crop"),
    (ObjectPart::Description, "alt"),
    (ObjectPart::Order, "order"),
    (ObjectPart::Place, "place"),
    (ObjectPart::Wrap, "wrap"),
    (ObjectPart::Picture, "picture"),
    (ObjectPart::Ratio, "ratio"),
    (ObjectPart::Look, "look"),
];

/// The key of the part `part` of the drawing of the key `drawing`.
pub(crate) fn part_key(drawing: &str, part: ObjectPart) -> String {
    let name = PARTS
        .iter()
        .find(|(known, _)| *known == part)
        .map_or("", |(_, name)| *name);
    format!("{drawing}{PART_SEPARATOR}{name}")
}

/// The keys of the parts of a drawing in a line of text.
pub(crate) fn mark_part_keys() -> impl Iterator<Item = String> {
    ObjectPart::ALL
        .into_iter()
        .map(|part| part_key(OBJECT, part))
}

/// The key of the drawing and the part that the key `key` names, when it is the key of a part.
fn part_of_key(key: &str) -> Option<(&str, ObjectPart)> {
    let (drawing, name) = key.split_once(PART_SEPARATOR)?;
    if drawing != OBJECT && !drawing.starts_with(FLOATING_KEY) {
        return None;
    }
    let part = PARTS.iter().find(|(_, known)| *known == name)?.0;
    Some((drawing, part))
}

/// Whether the key `key` of a mark is that of a part of a drawing in a line of text.
pub(crate) fn is_object_part(key: &str) -> bool {
    part_of_key(key).is_some_and(|(drawing, _)| drawing == OBJECT)
}

/// Whether the key `key` of a mark or of a property of a paragraph belongs to a drawing.
pub(crate) fn is_drawing_key(key: &str) -> bool {
    key == OBJECT || is_object_part(key) || is_floating_key(key)
}

/// Whether the key `key` of a property of a paragraph belongs to a floating drawing.
pub(crate) fn is_floating_key(key: &str) -> bool {
    key.starts_with(FLOATING_KEY)
}

/// Whether the key `key` is that of the floating drawing of the key `drawing`, or says something of
/// it.
pub(crate) fn is_drawing_of(key: &str, drawing: &str) -> bool {
    key.split_once(PART_SEPARATOR).map_or(key, |(own, _)| own) == drawing
}

/// Whether the key `key` of a property is that of a floating drawing itself.
pub(crate) fn is_floating(key: &str) -> bool {
    is_floating_key(key) && !key.contains(PART_SEPARATOR)
}

/// Whether the values of the key `key` are the tracked changes of a floating drawing.
pub(crate) fn is_floating_revision(key: &str) -> bool {
    is_floating_key(key) && (key.ends_with(FLOATING_INSERTED) || key.ends_with(FLOATING_DELETED))
}

/// The value of a drawing: the keys of its stories, as the value holds them, and its markup.
struct Value<'v> {
    keys: &'v str,
    object: ObjectMarkup,
}

impl<'v> Value<'v> {
    fn of(value: &'v str) -> Option<Self> {
        let keys = value
            .split_once(NOTE_SEPARATOR)
            .map_or("", |(keys, _)| keys);
        Some(Self {
            keys,
            object: ObjectMarkup::of(object_parts(value).1)?,
        })
    }

    fn write(&self) -> String {
        let markup = self.object.markup();
        if self.keys.is_empty() {
            markup
        } else {
            format!("{}{NOTE_SEPARATOR}{markup}", self.keys)
        }
    }
}

/// Gives each drawing of `marks`, the marks of a character or the properties of a paragraph as
/// the shared document holds them, the parts that stand beside it, and takes away the parts and
/// the tracked changes of a drawing that is gone.
pub(crate) fn fold(marks: &mut Marks) {
    if !marks.keys().any(|key| key.contains(PART_SEPARATOR)) {
        return;
    }
    let beside: Vec<(String, String)> = marks
        .iter()
        .filter(|(key, _)| part_of_key(key).is_some())
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    for (key, value) in beside {
        marks.remove(&key);
        let Some((drawing, part)) = part_of_key(&key) else {
            continue;
        };
        if let Some(held) = marks.get_mut(drawing)
            && let Some(mut whole) = Value::of(held)
        {
            whole.object.set(part, value);
            let written = whole.write();
            *held = written;
        }
    }
    let orphans: Vec<String> = marks
        .keys()
        .filter(|key| is_floating_revision(key) || key.ends_with(FLOATING_MEMBERS))
        .filter(|key| {
            key.split_once(PART_SEPARATOR)
                .is_some_and(|(drawing, _)| !marks.contains_key(drawing))
        })
        .cloned()
        .collect();
    for key in orphans {
        marks.remove(&key);
    }
}

/// The parts by which the drawing of the value `new` differs from that of the value `old`, with
/// their values in `new`: none when the two differ in more than their parts, so that one is not
/// the other after an edit of its parts.
pub(crate) fn changed_parts(old: &str, new: &str) -> Option<Vec<(ObjectPart, String)>> {
    if old == new {
        return Some(Vec::new());
    }
    let (old, new) = (Value::of(old)?, Value::of(new)?);
    let same = old.object.undeclared_shell() == new.object.undeclared_shell();
    if old.keys != new.keys || !same {
        return None;
    }
    Some(
        ObjectPart::ALL
            .into_iter()
            .filter(|part| old.object.value(*part) != new.object.value(*part))
            .map(|part| (part, new.object.value(part).to_owned()))
            .collect(),
    )
}

/// What the value `value` of a drawing says, without the number that each copy gives the drawing:
/// its stories, its markup with the namespaces that it declares, and each of its parts. The value
/// itself for one that is no drawing.
pub(crate) fn unnumbered(value: &str) -> String {
    let Some(read) = Value::of(value) else {
        return value.to_owned();
    };
    let mut said = format!("{}{NOTE_SEPARATOR}{}", read.keys, read.object.shell());
    for part in ObjectPart::ALL {
        said.push(NOTE_SEPARATOR);
        said.push_str(read.object.value(part));
    }
    said
}

/// Whether the drawings of the values `old` and `new` are the same.
pub(crate) fn same(old: &str, new: &str) -> bool {
    changed_parts(old, new).is_some_and(|parts| parts.is_empty())
}

/// An object of a text by its value, which is the same object as another one when no more than
/// its parts differ (**Held object**).
#[derive(Clone, Debug)]
pub(crate) struct HeldObject {
    /// Its value.
    pub(crate) value: String,
    /// The value without the parts of a drawing.
    shell: Option<String>,
}

impl HeldObject {
    pub(crate) fn new(value: String) -> Self {
        let shell = Value::of(&value).map(|read| {
            let shell = read.object.undeclared_shell();
            format!("{}{NOTE_SEPARATOR}{shell}", read.keys)
        });
        Self { value, shell }
    }
}

impl PartialEq for HeldObject {
    fn eq(&self, other: &Self) -> bool {
        match (&self.shell, &other.shell) {
            (Some(own), Some(other)) => own == other,
            (None, None) => self.value == other.value,
            _ => false,
        }
    }
}

impl Eq for HeldObject {}

/// A change of the shared values of one drawing: a key with its new value, or none to remove it.
type Change = (String, Option<String>);

/// The changes that make the drawing of the key `key` the value `wanted`, or take it away, where
/// the shared document holds the values `stored` beside other ones: the parts that differ alone,
/// or the whole drawing, whose parts then stand in it.
pub(crate) fn changes(key: &str, stored: &Marks, wanted: Option<&str>) -> Vec<Change> {
    let mut held: Marks = stored
        .iter()
        .filter(|(known, _)| {
            *known == key || part_of_key(known).is_some_and(|(drawing, _)| drawing == key)
        })
        .map(|(known, value)| (known.clone(), value.clone()))
        .collect();
    let beside: Vec<String> = held.keys().filter(|known| *known != key).cloned().collect();
    fold(&mut held);
    let current = held.get(key);
    let mut changes = Vec::new();
    let Some(wanted) = wanted else {
        if current.is_some() {
            changes.push((key.to_owned(), None));
        }
        return changes;
    };
    if let Some(parts) = current.and_then(|current| changed_parts(current, wanted)) {
        for (part, value) in parts {
            changes.push((part_key(key, part), Some(value)));
        }
        return changes;
    }
    changes.push((key.to_owned(), Some(wanted.to_owned())));
    changes.extend(beside.into_iter().map(|part| (part, None)));
    changes
}

#[cfg(test)]
mod tests {
    use f_office::transaction::{MarkupText, ObjectPart};

    use super::{HeldObject, changed_parts, changes, fold, part_key, same};
    use crate::content::{Marks, OBJECT};

    /// An inline picture of the size `size` with the description `alt`.
    fn picture(size: u32, alt: &str) -> String {
        format!(
            concat!(
                r#"<w:drawing><wp:inline><wp:extent cx="{0}" cy="{0}"/><wp:docPr id="1" name="P" descr="{1}"/>"#,
                r#"<a:graphic><a:graphicData uri="u"/></a:graphic></wp:inline></w:drawing>"#,
            ),
            size, alt
        )
    }

    #[test]
    fn the_parts_beside_a_drawing_stand_in_its_value() {
        let extent = r#"<wp:extent cx="9" cy="9"/>"#;
        let mut marks = Marks::from([
            (OBJECT.to_owned(), picture(5, "old")),
            (part_key(OBJECT, ObjectPart::Size), extent.to_owned()),
            (part_key(OBJECT, ObjectPart::Description), "new".to_owned()),
            (part_key("d:1", ObjectPart::Size), extent.to_owned()),
            ("d:1/del".to_owned(), "{}".to_owned()),
        ]);
        fold(&mut marks);
        assert_eq!(marks.keys().collect::<Vec<_>>(), [OBJECT]);
        assert!(same(&marks[OBJECT], &picture(9, "new")));
    }

    #[test]
    fn an_edit_of_a_part_changes_the_part_alone() {
        let stored = Marks::from([(OBJECT.to_owned(), picture(5, "old"))]);
        let found = changes(OBJECT, &stored, Some(&picture(5, "new")));
        assert_eq!(found, [("o/alt".to_owned(), Some("new".to_owned()))]);
        assert_eq!(changes(OBJECT, &stored, Some(&picture(5, "old"))), []);
    }

    #[test]
    fn a_drawing_says_all_but_its_number() {
        let own = picture(5, "a");
        let said = super::unnumbered(&own);
        assert_eq!(
            super::unnumbered(&own.replace(r#"id="1""#, r#"id="9""#)),
            said
        );
        let others = [
            picture(6, "a"),
            picture(5, "b"),
            own.replace("<w:drawing>", r#"<w:drawing xmlns:a="u:other">"#),
            own.replace(r#"name="P""#, r#"name="Q""#),
            format!("textbox:1\u{1f}{own}"),
        ];
        assert!(others.iter().all(|other| super::unnumbered(other) != said));
        assert_eq!(super::unnumbered("1"), "1");
    }

    #[test]
    fn a_markup_declares_what_it_uses_and_is_the_same_with_and_without() {
        let scope = [("wp", "u:wp"), ("w", "u:w"), ("a", "u:a"), ("x", "u:x")]
            .map(|(prefix, uri)| (prefix.to_owned(), uri.to_owned()));
        let own = picture(5, "a > b");
        let declared = |markup: &str| MarkupText::of(markup).unwrap().declared(&scope);
        let whole = declared(&own);
        assert!(
            whole.starts_with(
                r#"<w:drawing xmlns:wp="u:wp" xmlns:w="u:w" xmlns:a="u:a"><wp:inline>"#
            )
        );
        assert_eq!(declared(&whole), whole);
        assert!(same(&own, &whole));
        assert_eq!(HeldObject::new(own), HeldObject::new(whole));
    }

    #[test]
    fn another_drawing_takes_the_parts_beside_the_old_one_away() {
        let stored = Marks::from([
            (OBJECT.to_owned(), picture(5, "old")),
            ("o/alt".to_owned(), "new".to_owned()),
        ]);
        let other = picture(5, "x").replace("name=\"P\"", "name=\"Q\"");
        assert_eq!(
            changes(OBJECT, &stored, Some(&other)),
            [
                (OBJECT.to_owned(), Some(other.clone())),
                ("o/alt".to_owned(), None)
            ]
        );
        assert_eq!(changed_parts(&picture(5, "x"), &other), None);
        assert_ne!(HeldObject::new(picture(5, "x")), HeldObject::new(other));
        assert_eq!(
            HeldObject::new(picture(5, "x")),
            HeldObject::new(picture(7, "y"))
        );
    }
}
