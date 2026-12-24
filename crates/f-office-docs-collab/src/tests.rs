//! Tests of the shared document and the room client: copies of one document that edit it at the
//! same time, take each other's updates in any order and end with the same document.

mod cases;
mod random;

use std::fmt::Write as _;

use f_office::transaction::{
    Affinity, Block, Commit, Edit, EditPosition, EditRange, HistoryMode, NewTable, NodeKey,
    PropertyElement, RunProperty, SourceDocument,
};
use f_office::{BlankDocument, Limits, blank_document};
use f_office_docs::editor::SourceHost;

use crate::content::paragraph_of;
use crate::doc::open_source;
use crate::{CollabDoc, CollabHost};

/// A copy of the document in a room.
pub(super) type Client = CollabHost<SourceDocument>;

/// The width of the tables of the tests, in twentieths of a point.
const TABLE_WIDTH: u32 = 9000;

/// A document made from a blank document, with the paragraphs `paragraphs` and, after them, a
/// table of `table` rows and columns whose cells hold their row and column.
pub(super) fn document(paragraphs: &[&str], table: Option<(usize, usize)>) -> Vec<u8> {
    let blank = blank_document(&BlankDocument::default()).unwrap();
    let mut source = open_source(&blank).unwrap();
    for (index, text) in paragraphs.iter().enumerate() {
        if index > 0 {
            let last = body_paragraphs(&source)[index - 1];
            let end = source.text(last).unwrap().text().len();
            let at = EditPosition::new(last, end, Affinity::Before);
            source.apply(&[Edit::SplitParagraph { at }], None, HistoryMode::New).unwrap();
        }
        let paragraph = body_paragraphs(&source)[index];
        let at = EditRange::caret(typing(&source, paragraph, 0));
        replace(&mut source, at, text);
    }
    if let Some((rows, columns)) = table {
        let last = *body_paragraphs(&source).last().unwrap();
        let end = source.text(last).unwrap().text().len();
        let at = EditPosition::new(last, end, Affinity::Before);
        let table = NewTable::new(rows, columns, TABLE_WIDTH);
        source.apply(&[Edit::InsertTable { at, table }], None, HistoryMode::New).unwrap();
        let node = tables(&source)[0];
        let elements = source.table_elements(node).unwrap();
        for (row, cells) in elements.rows.iter().enumerate() {
            for (column, cell) in cells.cells.iter().enumerate() {
                let paragraph = cell_paragraphs(&source, cell.cell)[0];
                let at = EditRange::caret(typing(&source, paragraph, 0));
                replace(&mut source, at, &format!("r{row}c{column}"));
            }
        }
    }
    source.write_package(&blank, &Limits::default()).unwrap()
}

/// Replaces `range` of `source` with `text`, in the source's own history.
fn replace(source: &mut SourceDocument, range: EditRange, text: &str) {
    let edit = Edit::ReplaceText {
        range,
        text: text.to_owned(),
    };
    source.apply(&[edit], None, HistoryMode::New).unwrap();
}

/// The paragraphs of the body of `source`, outside its tables.
pub(super) fn body_paragraphs(source: &SourceDocument) -> Vec<NodeKey> {
    source
        .body_blocks()
        .into_iter()
        .filter_map(|block| match block {
            Block::Paragraph(node) => Some(node),
            _ => None,
        })
        .collect()
}

/// The tables of the body of `source`.
pub(super) fn tables(source: &SourceDocument) -> Vec<NodeKey> {
    source
        .body_blocks()
        .into_iter()
        .filter_map(|block| match block {
            Block::Table(node) => Some(node),
            _ => None,
        })
        .collect()
}

/// The paragraphs of the cell `cell` of `source`.
pub(super) fn cell_paragraphs(source: &SourceDocument, cell: NodeKey) -> Vec<NodeKey> {
    source
        .cell_blocks(cell)
        .unwrap()
        .into_iter()
        .filter_map(|block| match block {
            Block::Paragraph(node) => Some(node),
            _ => None,
        })
        .collect()
}

/// The texts of the paragraphs of the body of `source`, outside its tables.
pub(super) fn texts(source: &SourceDocument) -> Vec<String> {
    body_paragraphs(source)
        .into_iter()
        .map(|paragraph| source.text(paragraph).unwrap().text().to_owned())
        .collect()
}

/// The place after the `chars` first characters of `paragraph` of `source`, on the side that
/// text typed there joins.
pub(super) fn typing(source: &SourceDocument, paragraph: NodeKey, chars: usize) -> EditPosition {
    let at = position_on(source, paragraph, chars, Affinity::Before);
    EditPosition::typing(paragraph, at.offset)
}

/// The place after the `chars` first characters of `paragraph` of `source`, on the side
/// `affinity`.
pub(super) fn position_on(
    source: &SourceDocument,
    paragraph: NodeKey,
    chars: usize,
    affinity: Affinity,
) -> EditPosition {
    let map = source.text(paragraph).unwrap();
    let text = map.text();
    let offset = text.char_indices().nth(chars).map_or(text.len(), |(at, _)| at);
    EditPosition::new(paragraph, offset, affinity)
}

/// The number of characters before `position` in its paragraph of `source`.
pub(super) fn chars_before(source: &SourceDocument, position: EditPosition) -> usize {
    let map = source.text(position.paragraph).unwrap();
    map.text()[..position.offset].chars().count()
}

/// The range of the body of `client` from character `from` of its paragraph `first` to
/// character `to` of its paragraph `last`: the place where text typed there goes when the two
/// are one.
pub(super) fn range(client: &Client, (first, from): (usize, usize), (last, to): (usize, usize)) -> EditRange {
    let source = client.source();
    let paragraphs = body_paragraphs(source);
    if (first, from) == (last, to) {
        return EditRange::caret(typing(source, paragraphs[first], from));
    }
    EditRange::new(
        position_on(source, paragraphs[first], from, Affinity::After),
        position_on(source, paragraphs[last], to, Affinity::Before),
    )
}

/// Runs `edit` on `client` as a step of its own history.
pub(super) fn edit(client: &mut Client, edit: Edit) -> Commit {
    SourceHost::apply(client, &[edit], None, HistoryMode::New).unwrap()
}

/// Types `text` at character `at` of paragraph `paragraph` of the body of `client`.
pub(super) fn type_at(client: &mut Client, paragraph: usize, at: usize, text: &str) {
    let range = range(client, (paragraph, at), (paragraph, at));
    edit(
        client,
        Edit::ReplaceText {
            range,
            text: text.to_owned(),
        },
    );
}

/// Types `text` one character after the other at character `at` of paragraph `paragraph`,
/// each character after the one before it, or before it when `backward`.
pub(super) fn type_each(client: &mut Client, paragraph: usize, at: usize, text: &str, backward: bool) {
    for (index, ch) in text.chars().enumerate() {
        let place = if backward { at } else { at + index };
        type_at(client, paragraph, place, &ch.to_string());
    }
}

/// Deletes from character `from` of paragraph `first` to character `to` of paragraph `last` of
/// the body of `client`.
pub(super) fn delete(client: &mut Client, first: (usize, usize), last: (usize, usize)) {
    let range = range(client, first, last);
    edit(
        client,
        Edit::ReplaceText {
            range,
            text: String::new(),
        },
    );
}

/// Sets `properties` on characters `from` to `to` of paragraph `paragraph` of the body of
/// `client`.
pub(super) fn format(client: &mut Client, paragraph: usize, (from, to): (usize, usize), properties: Vec<RunProperty>) {
    let range = range(client, (paragraph, from), (paragraph, to));
    edit(client, Edit::SetRunProperties { range, properties });
}

/// Splits paragraph `paragraph` of the body of `client` after its character `at`.
pub(super) fn enter(client: &mut Client, paragraph: usize, at: usize) {
    let at = range(client, (paragraph, at), (paragraph, at)).start;
    edit(client, Edit::SplitParagraph { at });
}

/// The copies of one document in a room, each with its own actor.
pub(super) struct Room {
    pub(super) clients: Vec<Client>,
}

impl Room {
    /// A room of the document `docx` with one copy for each of `actors`, each joined from the
    /// snapshot of the shared document.
    pub(super) fn new(docx: &[u8], actors: &[u64]) -> Self {
        let snapshot = CollabDoc::from_docx(docx).unwrap().export_snapshot().unwrap();
        let clients = actors
            .iter()
            .map(|&actor| join(&snapshot, actor))
            .collect();
        Self { clients }
    }

    /// The copy `index`.
    pub(super) fn client(&mut self, index: usize) -> &mut Client {
        &mut self.clients[index]
    }

    /// The updates that copy `index` made since the last call.
    pub(super) fn take(&mut self, index: usize) -> Vec<Vec<u8>> {
        self.clients[index].take_local_updates()
    }

    /// Gives the updates `updates` to copy `index`.
    pub(super) fn deliver(&mut self, index: usize, updates: &[Vec<u8>]) {
        for update in updates {
            self.clients[index].apply_update(update).unwrap();
        }
    }

    /// Gives each copy the updates that every other copy made since the last call.
    pub(super) fn sync(&mut self) {
        let updates: Vec<Vec<Vec<u8>>> = (0..self.clients.len()).map(|index| self.take(index)).collect();
        for (from, sent) in updates.iter().enumerate() {
            for to in 0..self.clients.len() {
                if to != from {
                    self.deliver(to, sent);
                }
            }
        }
    }

    /// Checks that every copy holds the same shared document and the same source, and that the
    /// DOCX file of the current version opens again as that source.
    pub(super) fn check(&self) {
        let first = &self.clients[0];
        let state = first.doc().loro().get_deep_value();
        let content = dump(first.source());
        for (index, client) in self.clients.iter().enumerate().skip(1) {
            assert_eq!(client.doc().loro().get_deep_value(), state, "copy {index}");
            assert_eq!(dump(client.source()), content, "copy {index}");
        }
        let exported = open_source(&first.doc().export_docx().unwrap()).unwrap();
        assert_eq!(dump(&exported), content, "the exported file");
    }
}

/// The copy of actor `actor` of the shared document of the snapshot `snapshot`, joined with a
/// source of the document's first version.
pub(super) fn join(snapshot: &[u8], actor: u64) -> Client {
    let mut doc = CollabDoc::load_snapshot(snapshot).unwrap();
    doc.set_actor(actor).unwrap();
    let source = open_source(&doc.base_docx().unwrap()).unwrap();
    let (client, _) = CollabHost::join(source, doc).unwrap();
    client
}

/// What the body of `source` holds, written out without its nodes, so that two sources of one
/// content give one text.
pub(super) fn dump(source: &SourceDocument) -> String {
    let mut out = String::new();
    dump_blocks(source, &source.body_blocks(), 0, &mut out);
    out
}

/// Writes the blocks `blocks` of `source` into `out`, indented by `depth`.
fn dump_blocks(source: &SourceDocument, blocks: &[Block], depth: usize, out: &mut String) {
    let indent = "  ".repeat(depth);
    for block in blocks {
        match *block {
            Block::Paragraph(node) => {
                let paragraph = paragraph_of(&source.paragraph_elements(node).unwrap());
                writeln!(out, "{indent}p {:?}", paragraph.properties).unwrap();
                for run in &paragraph.runs {
                    let text: String = run.chars.iter().collect();
                    writeln!(out, "{indent}  {text:?} {:?}", run.marks).unwrap();
                }
            }
            Block::Table(node) => {
                let table = source.table_elements(node).unwrap();
                let properties = sorted(&table.properties);
                writeln!(out, "{indent}table {properties:?} {:?}", table.columns).unwrap();
                for row in &table.rows {
                    let (properties, exceptions) = (sorted(&row.properties), sorted(&row.exceptions));
                    let (before, after) = (row.before, row.after);
                    writeln!(out, "{indent} row {before} {after} {properties:?} {exceptions:?}").unwrap();
                    for cell in &row.cells {
                        let properties = sorted(&cell.properties);
                        let (start, span, merge) = (cell.start, cell.span, cell.merge);
                        writeln!(out, "{indent}  cell {start} {span} {merge:?} {properties:?}").unwrap();
                        let blocks = source.cell_blocks(cell.cell).unwrap();
                        dump_blocks(source, &blocks, depth + 2, out);
                    }
                }
            }
            _ => writeln!(out, "{indent}other").unwrap(),
        }
    }
}

/// The names and markup of `elements`, in the order of their names.
fn sorted(elements: &[PropertyElement]) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = elements
        .iter()
        .map(|element| (element.name.clone(), element.markup.clone()))
        .collect();
    pairs.sort();
    pairs
}

#[test]
fn a_copy_that_joins_holds_the_first_version_and_its_file() {
    let docx = document(&["one", "two three"], Some((2, 2)));
    let room = Room::new(&docx, &[1, 2]);
    room.check();
    let original = open_source(&docx).unwrap();
    assert_eq!(dump(room.clients[0].source()), dump(&original));
}

#[test]
fn typed_text_reaches_the_other_copy_and_the_file() {
    let docx = document(&["one", "two three"], None);
    let mut room = Room::new(&docx, &[1, 2]);
    type_at(room.client(0), 1, 3, " and a half");
    room.sync();
    room.check();
    assert_eq!(texts(room.clients[1].source()), ["one", "two and a half three"]);
}
