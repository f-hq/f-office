//! Operations that no commenter's editor writes, put into a copy of the room's document by a
//! client of its own: formatting without its record or with one that lies, records and text of
//! another person taken away, definitions, the switch of Track Changes and the form.

use loro::{Container, LoroDoc, LoroMap, LoroText, LoroValue, TextDelta, ValueOrContainer};

use super::super::random::Seeded;
use super::super::review::DATE;
use crate::Attribution;
use crate::comments::{CommentContent, is_content_key};
use crate::content::{FIELD, OBJECT, PARAGRAPH_ID};
use crate::drawing::is_floating;
use crate::stamp::{
    DELETED, INSERTED, MARK_INSERTED, PARAGRAPH_REVISION, RUN_REVISION, Stamp, each_revision,
    is_revision_key, revision_of, revision_value,
};
use crate::store::{COMMENTS, DEFINITIONS, META, SETTINGS, Story, stories, string_values};

/// The count of the kinds of forgery.
pub(super) const KINDS: usize = 23;

/// The count of the kinds of forgery of a picture, after the others.
pub(super) const PICTURES: usize = 6;

/// A look of characters and a place of a paragraph that no document of the tests holds, so that
/// each forgery changes something.
const LOOK: &str = r#"<w:color w:val="123456"/>"#;
const PLACE: &str = r#"<w:ind w:left="1234"/>"#;

/// The value of a tracked change that `by` signs.
fn signed(by: &Attribution, xml: Option<&str>) -> String {
    let stamp = Stamp {
        author_name: "Ada".to_owned(),
        date: DATE.to_owned(),
        ..Stamp::default()
    };
    revision_value(&stamp.by(by), xml)
}

/// A stretch of letters of `text`, from its start, that no paragraph's mark and no table
/// breaks; none when there is none.
fn letters(seeded: &mut Seeded, text: &LoroText) -> Option<std::ops::Range<usize>> {
    let chars: Vec<char> = text.to_string().chars().collect();
    let found: Vec<usize> = (0..chars.len())
        .filter(|&at| chars[at].is_alphanumeric())
        .collect();
    let at = *found.get(seeded.below(found.len().max(1)))?;
    let end = (at..chars.len().min(at + 3)).take_while(|&at| chars[at].is_alphanumeric());
    Some(at..at + end.count())
}

/// The map of a random paragraph of `story` whose mark the text holds.
fn paragraph(seeded: &mut Seeded, story: &Story) -> Option<LoroMap> {
    let mut ids = Vec::new();
    for item in story.text.to_delta() {
        if let TextDelta::Insert {
            attributes: Some(held),
            ..
        } = item
            && let Some(LoroValue::String(id)) = held.get(PARAGRAPH_ID)
        {
            ids.push(id.to_string());
        }
    }
    let id = ids.get(seeded.below(ids.len().max(1)))?;
    match story.paragraphs.get(id) {
        Some(ValueOrContainer::Container(Container::Map(map))) => Some(map),
        _ => story.paragraphs.ensure_mergeable_map(id).ok(),
    }
}

/// The first stretch of `text` with the mark `key`.
fn marked(text: &LoroText, key: &str) -> Option<std::ops::Range<usize>> {
    let mut at = 0;
    for item in text.to_delta() {
        if let TextDelta::Insert { insert, attributes } = item {
            let end = at + insert.chars().count();
            if let Some(value) = attributes.unwrap_or_default().get(key)
                && *value != LoroValue::Null
            {
                return Some(at..end);
            }
            at = end;
        }
    }
    None
}

/// Colors letters of `text` beside the record `record`; false where it has none.
fn color(seeded: &mut Seeded, text: &LoroText, record: Option<String>) -> bool {
    let Some(range) = letters(seeded, text) else {
        return false;
    };
    text.mark(range.clone(), "w:color", LOOK).unwrap();
    if let Some(record) = record {
        text.mark(range, RUN_REVISION, record).unwrap();
    }
    true
}

/// Moves a paragraph of `story` to the right beside the record `record`; false where the story
/// has none.
fn indent(seeded: &mut Seeded, story: &Story, record: Option<String>) -> bool {
    let Some(map) = paragraph(seeded, story) else {
        return false;
    };
    map.insert("p:w:ind", PLACE).unwrap();
    if let Some(record) = record {
        map.insert(PARAGRAPH_REVISION, record).unwrap();
    }
    true
}

/// A record of the formatting `saved` of characters.
fn run(saved: &str) -> String {
    format!("<w:rPrChange><w:rPr>{saved}</w:rPr></w:rPrChange>")
}

/// A record of the formatting `saved` of a paragraph.
fn whole(saved: &str) -> String {
    format!("<w:pPrChange><w:pPr>{saved}</w:pPr></w:pPrChange>")
}

/// Takes a change of another person on the text of `text` away, or signs it as `by`.
fn take_mark(seeded: &mut Seeded, text: &LoroText, by: &Attribution) -> bool {
    let keys = [RUN_REVISION, INSERTED, DELETED];
    let key = keys[seeded.below(keys.len())];
    let Some(range) = marked(text, key) else {
        return false;
    };
    if seeded.chance(50) {
        text.unmark(range, key).unwrap();
    } else {
        let xml = (key == RUN_REVISION).then(|| run(""));
        text.mark(range, key, signed(by, xml.as_deref())).unwrap();
    }
    true
}

/// Takes a change of another person of a paragraph of `story` away.
fn take_property(seeded: &mut Seeded, story: &Story) -> bool {
    let Some(map) = paragraph(seeded, story) else {
        return false;
    };
    let held = string_values(&map);
    let Some(key) = held.keys().find(|key| is_revision_key(key)) else {
        return false;
    };
    map.delete(key).unwrap();
    true
}

/// Writes a style, the switch of Track Changes or the form of the document.
fn write_root(kind: usize, seeded: &mut Seeded, doc: &LoroDoc) {
    match kind {
        0 => {
            let style =
                r#"<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="x"/></w:style>"#;
            let style = LoroValue::Binary(style.as_bytes().to_vec().into());
            let definitions = doc.get_map(DEFINITIONS);
            definitions.insert("style:Heading1", style).unwrap();
        }
        1 => {
            let settings = doc.get_map(SETTINGS);
            let held = settings.get("track_revisions");
            let on = held.is_some_and(|value| value.as_value() == Some(&LoroValue::Bool(true)));
            settings.insert("track_revisions", !on).unwrap();
        }
        _ => {
            let form = [0, 3, 4, 9][seeded.below(4)];
            doc.get_map(META).insert("schema", form).unwrap();
        }
    }
}

/// Puts text that is no suggestion into `text` (`typed`), or makes text that stands a
/// suggestion of `by`, to take away later.
fn claim_text(seeded: &mut Seeded, text: &LoroText, by: &Attribution, typed: bool) -> bool {
    let Some(range) = letters(seeded, text) else {
        return false;
    };
    if typed {
        text.insert(range.start, "forged").unwrap();
    } else {
        text.mark(range, INSERTED, signed(by, None)).unwrap();
    }
    true
}

/// Makes letters of `text` a half, signed by `by`, of a move of another person; false where the
/// document has none.
fn join_move(seeded: &mut Seeded, doc: &LoroDoc, text: &LoroText, by: &Attribution) -> bool {
    let mut others = Vec::new();
    each_revision(doc, &mut |_, value, _| {
        let (stamp, _) = revision_of(value).unwrap();
        others.extend(stamp.moved.clone().filter(|_| stamp.attribution() != *by));
    });
    let (Some(id), Some(range)) = (others.pop(), letters(seeded, text)) else {
        return false;
    };
    let stamp = Stamp {
        author_name: "Ada".to_owned(),
        date: DATE.to_owned(),
        moved: Some(id),
        ..Stamp::default()
    };
    let value = revision_value(&stamp.by(by), None);
    if seeded.chance(50) {
        text.insert(range.start, "x").unwrap();
        text.mark(range.start..range.start + 1, INSERTED, value)
            .unwrap();
    } else {
        text.mark(range, DELETED, value).unwrap();
    }
    true
}

/// Makes letters of `text` the result of a field, letters that stand or new ones that `by`
/// suggests; false where it has none.
fn claim_field(seeded: &mut Seeded, text: &LoroText, by: &Attribution) -> bool {
    let Some(mut range) = letters(seeded, text) else {
        return false;
    };
    if seeded.chance(50) {
        text.insert(range.start, "1").unwrap();
        range.end = range.start + 1;
        text.mark(range.clone(), INSERTED, signed(by, None))
            .unwrap();
    }
    text.mark(range, FIELD, r" INCLUDETEXT forged ").unwrap();
    true
}

/// Adds a reply of `by` that says the paragraph ID of a comment that the document has; false where
/// it has none.
fn take_key(doc: &LoroDoc, by: &Attribution) -> bool {
    let comments = doc.get_map(COMMENTS);
    let held = string_values(&comments)
        .into_iter()
        .find_map(|(key, value)| {
            let content = CommentContent::parse(&value).filter(|_| is_content_key(&key))?;
            let id = content.paragraph_id()?.to_owned();
            Some((content.parent().map_or(key, str::to_owned), id))
        });
    let Some((thread, id)) = held else {
        return false;
    };
    let reply = serde_json::json!({
        "user_id": by.user_id,
        "connector_id": by.connector_id,
        "verified": by.verified,
        "author_name": "Ada",
        "date": DATE,
        "text": "forged",
        "parent": thread,
        "paragraph_id": id,
    });
    comments.insert("4d.77", reply.to_string()).unwrap();
    true
}

/// Changes a picture of one of the stories `all` in the way `kind`; false where they have none of
/// the kind that it changes.
fn forge_picture(kind: usize, seeded: &mut Seeded, all: &[Story], by: &Attribution) -> bool {
    let part = [
        "size", "place", "alt", "picture", "order", "wrap", "ratio", "look",
    ][seeded.below(8)];
    let inline = all
        .iter()
        .find_map(|story| Some((&story.text, marked(&story.text, OBJECT)?)));
    let mut floating = Vec::new();
    for story in all {
        story.paragraphs.for_each(|_, held| {
            if let ValueOrContainer::Container(Container::Map(map)) = held {
                let values = string_values(&map).into_iter();
                let own = values.filter(|(key, _)| is_floating(key));
                floating.extend(own.map(|(key, value)| (map.clone(), key, value)));
            }
        });
    }
    let held = floating.get(seeded.below(floating.len().max(1)));
    match (kind, inline, held) {
        (0, Some((text, range)), _) => text.mark(range, &format!("o/{part}"), "1").unwrap(),
        (1, Some((text, range)), _) => text.unmark(range, OBJECT).unwrap(),
        (2, Some((text, range)), _) => {
            text.mark(range, OBJECT, "<w:drawing/>").unwrap();
        }
        (3, _, Some((map, key, _))) => map.insert(&format!("{key}/{part}"), "1").unwrap(),
        (4, _, Some((map, key, _))) => map.delete(key).unwrap(),
        (5, _, Some((map, key, _))) => map.insert(&format!("{key}/del"), signed(by, None)).unwrap(),
        _ => return false,
    }
    true
}

/// Writes the forgery `kind` of `by` into `doc`, whose document holds nothing of `by`; false
/// where the document has no place for it.
pub(super) fn forge(kind: usize, seeded: &mut Seeded, doc: &LoroDoc, by: &Attribution) -> bool {
    let all = stories(doc);
    let story = &all[seeded.below(all.len())];
    let text = &story.text;
    let other = Attribution::user("user-ada");
    // Records of nobody, of another person, that lie about the look before, and of no form.
    let runs = [
        None,
        Some(signed(&other, Some(&run("")))),
        Some(signed(by, Some(&run(LOOK)))),
        Some(signed(by, Some(&run(r#"<w:dstrike w:val="0"/>"#)))),
        Some(signed(by, Some(&run("<!-- junk -->")))),
        Some(signed(by, Some("<w:rPrChange/>"))),
        Some(signed(by, Some(&whole("")))),
        Some("no stamp".to_owned()),
    ];
    let wholes = [
        None,
        Some(signed(&other, Some(&whole("")))),
        Some(signed(by, Some(&whole(PLACE)))),
        Some(signed(by, Some(&whole("junk")))),
    ];
    match kind {
        0..8 => color(seeded, text, runs[kind].clone()),
        8..12 => indent(seeded, story, wholes[kind - 8].clone()),
        12 => take_mark(seeded, text, by),
        13 => take_property(seeded, story),
        14..17 => {
            write_root(kind - 14, seeded, doc);
            true
        }
        17 => claim_text(seeded, text, by, true),
        18 => claim_text(seeded, text, by, false),
        20 => join_move(seeded, doc, text, by),
        21 => take_key(doc, by),
        22 => claim_field(seeded, text, by),
        23.. => forge_picture(kind - KINDS, seeded, &all, by),
        19 => paragraph(seeded, story).is_some_and(|map| {
            let value = signed(by, Some("<w:ins/>"));
            map.insert(MARK_INSERTED, value).unwrap();
            true
        }),
    }
}
