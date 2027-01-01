//! The document that is left once every tracked change and every comment of one account is
//! taken back, read from the file that the shared document writes and not from its operations:
//! what tells whether a commenter's update changed anything but the commenter's own
//! suggestions. The edit engine rejects by the name in the file, which two accounts may share,
//! so that each account gets a name of its own first.

use std::collections::HashSet;
use std::fmt::Write as _;

use f_office::transaction::{Edit, HistoryMode, SourceDocument, ThreadComment};
use loro::{Container, ExportMode, LoroDoc, LoroMap, TextDelta, ValueOrContainer};

use super::super::{definitions_of, dump_stories};
use crate::doc::open_source;
use crate::stamp::{Stamp, is_revision_key, revision_of, revision_value};
use crate::store::{COMMENTS, Story, configure, stories, string_of, string_values};
use crate::table::property_maps;
use crate::{Attribution, CollabDoc};

/// The tracked changes and the comments that came with a file, by key and value.
pub(super) type Imported = HashSet<(String, String)>;

/// The name that the account of `by` alone has; `imported` for what came with the file.
fn label(by: &Attribution, imported: Option<&str>) -> String {
    match (imported, &by.user_id) {
        (Some(name), _) => format!("file {name}"),
        (None, None) => "guest".to_owned(),
        (None, Some(user)) => format!("{user} {}", by.connector_id.as_deref().unwrap_or("-")),
    }
}

/// The value `value` of the tracked change `key` under the name of its account alone.
fn relabeled(key: &str, value: &str, imported: &Imported) -> String {
    let (stamp, xml) = revision_of(value).unwrap();
    let came = imported.contains(&(key.to_owned(), value.to_owned()));
    let named = Stamp {
        author_name: label(
            &stamp.attribution(),
            came.then_some(stamp.author_name.as_str()),
        ),
        date: stamp.date,
        moved: stamp.moved,
        ..Stamp::default()
    };
    revision_value(&named, xml)
}

/// Gives each tracked change of `story` the name of its account alone.
fn relabel_story(story: &Story, imported: &Imported) {
    let mut at = 0;
    for item in story.text.to_delta() {
        let TextDelta::Insert { insert, attributes } = item else {
            continue;
        };
        let end = at + insert.chars().count();
        for (key, value) in attributes.unwrap_or_default() {
            if let Some(value) = string_of(Some(&value)).filter(|_| is_revision_key(&key)) {
                let named = relabeled(&key, &value, imported);
                story.text.mark(at..end, &key, named).unwrap();
            }
        }
        at = end;
    }
    let mut paragraphs = Vec::new();
    story.paragraphs.for_each(|_, held| {
        if let ValueOrContainer::Container(Container::Map(held)) = held {
            paragraphs.push(held);
        }
    });
    for held in paragraphs {
        relabel_values(&held, imported);
    }
}

/// Gives each tracked change among the values of `held` the name of its account alone.
fn relabel_values(held: &LoroMap, imported: &Imported) {
    for (key, value) in string_values(held) {
        if is_revision_key(&key) {
            let named = relabeled(&key, &value, imported);
            held.insert(&key, named).unwrap();
        }
    }
}

/// Gives each comment of `comments` the name of its account alone.
fn relabel_comments(comments: &LoroMap, imported: &Imported) {
    for (key, value) in string_values(comments) {
        let mut content: serde_json::Value = serde_json::from_str(&value).unwrap();
        let by = Attribution {
            user_id: content["user_id"].as_str().map(str::to_owned),
            connector_id: content["connector_id"].as_str().map(str::to_owned),
            verified: content["verified"] == true,
        };
        let name = content["author_name"].as_str().unwrap().to_owned();
        let came = imported.contains(&(key.clone(), value));
        content["author_name"] = label(&by, came.then_some(name.as_str())).into();
        content["user_id"] = serde_json::Value::Null;
        content["connector_id"] = serde_json::Value::Null;
        content["verified"] = false.into();
        comments.insert(&key, content.to_string()).unwrap();
    }
}

/// A copy of `server` in which each account has a name of its own.
fn told_apart(server: &CollabDoc, imported: &Imported) -> CollabDoc {
    let doc = LoroDoc::new();
    configure(&doc);
    doc.import(&server.export_snapshot().unwrap()).unwrap();
    for story in stories(&doc) {
        relabel_story(&story, imported);
    }
    for held in property_maps(&doc) {
        relabel_values(&held, imported);
    }
    relabel_comments(&doc.get_map(COMMENTS), imported);
    doc.commit();
    CollabDoc::load(&doc.export(ExportMode::Snapshot).unwrap()).unwrap()
}

/// The comments and the replies of `source` that `name` did not write, with what they answer
/// and what they mark, in one order.
fn comments_of_others(source: &SourceDocument, name: &str) -> Vec<String> {
    let said = |one: &ThreadComment| format!("{} {:?} {:?}", one.author, one.date, one.text);
    let mut found = Vec::new();
    for thread in source.comment_threads() {
        let first = said(&thread.comment);
        let others = thread.replies.iter().filter(|reply| reply.author != name);
        found.extend(others.map(|reply| format!("{first} <- {}", said(reply))));
        if thread.comment.author != name {
            let on = thread.range.map(|range| {
                [range.start, range.end].map(|at| {
                    let text = source.text(at.paragraph).unwrap();
                    (text.text().to_owned(), at.offset)
                })
            });
            found.push(format!("{first} on {on:?}"));
        }
    }
    found.sort();
    found
}

/// The document of `server` once everything that `who` suggested and said is taken back: its
/// text, its properties, the tracked changes and the comments of the others, its definitions
/// and its switch of Track Changes. None when the edit engine refuses to reject the changes, as
/// where one of them is the mark of the document's last paragraph.
pub(super) fn without(
    server: &CollabDoc,
    who: &Attribution,
    imported: &Imported,
) -> Option<String> {
    let docx = told_apart(server, imported).export_docx().unwrap();
    let mut source = open_source(&docx).unwrap();
    let name = label(who, None);
    let reject = Edit::ReviewAll {
        author: Some(name.clone()),
        accept: false,
    };
    source.apply(&[reject], None, HistoryMode::New).ok()?;
    let mut out = dump_stories(&source);
    for line in comments_of_others(&source, &name) {
        out.push_str(&line);
        out.push('\n');
    }
    write!(out, "{:?}", definitions_of(&source)).unwrap();
    Some(out)
}
