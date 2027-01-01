//! Random sessions of several copies: people who type, delete, format, split and join
//! paragraphs, change tables, put tables in cells, merge cells, distribute, fit, resize and move
//! tables, add styles and lists, turn Word's switch of Track Changes on and
//! off, suggest changes, accept and reject them, comment, reply, resolve
//! and undo and redo, an agent whose edits of a file the room's copy
//! merges, and updates that arrive late, twice, out of order or never, and copies that go
//! offline and join again by their state vectors. At each checkpoint every copy holds the same
//! document, and its file opens again as that document. The room reads each update before it
//! takes it, and finds that it names no one but its sender.

use std::collections::VecDeque;

use f_office::LinkTarget;
use f_office::transaction::{
    Affinity, Block, BuiltInStyle, CaptionPlace, CellDeletion, CellProperty, CellTextDirection,
    ChangeScope, Edit, EditPosition, EditRange, GroupMember, HeaderPages, HistoryMode,
    LevelDefinition, ListDefinition, NewCaption, NewShape, NewTable, NodeKey, ObjectKind,
    ObjectPlace, ParagraphProperty, RunProperty, SectionProperty, ShapeKind, SourceDocument,
    StoryKey, TableFit, ThreadComment,
};
use f_office::{Alignment, Limits, MarkupMode};
use f_office_docs::editor::SourceHost;
use loro::{ExportMode, ID, LoroDoc};
use proptest::prelude::*;

use super::objects::{every_edit, inches, picture, with_pictures};
use super::{Room, agent, document, stories_in_order, tables};
use crate::doc::open_source;
use crate::{Attribution, BatchId, CollabDoc, CollabError};

/// The copies of a session: the room's copy, which merges the agent's edits, a browser and a
/// desktop.
const COPIES: usize = 3;
/// The sessions, each from its own seed.
const SESSIONS: u64 = 48;
/// The threads that run the sessions.
const THREADS: u64 = 8;
/// The steps of a session.
const STEPS: usize = 90;
/// The steps between two checkpoints.
const CHECKPOINT: usize = 30;
/// The actors of the copies, as large as the random peer IDs of real copies, so that the lists
/// that the copies add take large numbers in the files of the checkpoints: the last copy's
/// numbers start in the last block, 2,047 below the largest 32-bit signed integer.
const ACTORS: [u64; COPIES] = [
    0x7f3a_91c2_5e04_d1b7,
    0x0c88_2f61_9ab3_4e25,
    0xd419_6a0e_77fa_85e3,
];

/// A generator of random numbers from a seed (`SplitMix64`).
pub(super) struct Seeded(pub(super) u64);

impl Seeded {
    pub(super) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number below `count`, which is not zero.
    pub(super) fn below(&mut self, count: usize) -> usize {
        usize::try_from(self.next() % count as u64).unwrap()
    }

    /// Whether an event of `percent` in a hundred happens.
    pub(super) fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

/// The byte of the character `chars` of the text `text`.
pub(super) fn byte(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(at, _)| at)
}

/// A random place in a random paragraph of `source`: of the body or of a cell, or, half of the
/// time in a document that has some, of a header, a footer, a note or a text box.
pub(super) fn place(seeded: &mut Seeded, source: &SourceDocument) -> (NodeKey, String, usize) {
    let stories = stories_in_order(source);
    let story = if stories.len() > 1 && seeded.chance(50) {
        stories[1 + seeded.below(stories.len() - 1)]
    } else {
        StoryKey::Body
    };
    let paragraphs = source.story_paragraphs(story);
    let paragraph = paragraphs[seeded.below(paragraphs.len())];
    let text = source.text(paragraph).unwrap().text().to_owned();
    let at = seeded.below(text.chars().count() + 1);
    (paragraph, text, at)
}

/// A random range within one paragraph of `source`.
pub(super) fn span(seeded: &mut Seeded, source: &SourceDocument) -> EditRange {
    let (paragraph, text, from) = place(seeded, source);
    let count = text.chars().count();
    let to = (from + 1 + seeded.below(12)).min(count);
    EditRange::new(
        EditPosition::new(paragraph, byte(&text, from), Affinity::After),
        EditPosition::new(paragraph, byte(&text, to), Affinity::Before),
    )
}

/// Two paragraphs of the body of `source`, one right after the other, if it has any.
fn neighbors(seeded: &mut Seeded, source: &SourceDocument) -> Option<(NodeKey, NodeKey)> {
    let blocks = source.body_blocks();
    let pairs: Vec<(NodeKey, NodeKey)> = blocks
        .windows(2)
        .filter_map(|pair| match pair {
            [Block::Paragraph(first), Block::Paragraph(second)] => Some((*first, *second)),
            _ => None,
        })
        .collect();
    (!pairs.is_empty()).then(|| pairs[seeded.below(pairs.len())])
}

/// A random cell of the first table of `source`, if it has one.
fn table_cell(seeded: &mut Seeded, source: &SourceDocument) -> Option<(NodeKey, usize)> {
    let table = *tables(source).first()?;
    let rows = source.table_elements(table).ok()?.rows;
    let row = &rows[seeded.below(rows.len())];
    let cell = row.cells.get(seeded.below(row.cells.len().max(1)))?;
    Some((cell.cell, rows.len()))
}

/// Text of one to four characters.
fn words(seeded: &mut Seeded) -> String {
    const LETTERS: [char; 8] = ['a', 'b', 'x', 'y', ' ', 'é', 'Q', '9'];
    (0..=seeded.below(4))
        .map(|_| LETTERS[seeded.below(LETTERS.len())])
        .collect()
}

/// A random run property.
fn run_property(seeded: &mut Seeded) -> RunProperty {
    match seeded.below(5) {
        0 => RunProperty::Bold(Some(seeded.chance(70))),
        1 => RunProperty::Italic(Some(true)),
        2 => RunProperty::Color(Some("FF0000".to_owned())),
        3 => RunProperty::Color(Some("0000FF".to_owned())),
        _ => RunProperty::Color(None),
    }
}

/// A random edit of `source`, if one fits it.
pub(super) fn random_edit(seeded: &mut Seeded, source: &SourceDocument) -> Option<Edit> {
    Some(match seeded.below(26) {
        23..=25 => return story_edit(seeded, source),
        0..=6 => {
            let (paragraph, text, at) = place(seeded, source);
            Edit::ReplaceText {
                range: EditRange::caret(EditPosition::typing(paragraph, byte(&text, at))),
                text: words(seeded),
            }
        }
        7..=9 => Edit::ReplaceText {
            range: span(seeded, source),
            text: if seeded.chance(30) {
                words(seeded)
            } else {
                String::new()
            },
        },
        10 => {
            let (first, second) = neighbors(seeded, source)?;
            let one = source.text(first).ok()?.text().to_owned();
            let two = source.text(second).ok()?.text().to_owned();
            let from = seeded.below(one.chars().count() + 1);
            let to = seeded.below(two.chars().count() + 1);
            Edit::ReplaceText {
                range: EditRange::new(
                    EditPosition::new(first, byte(&one, from), Affinity::After),
                    EditPosition::new(second, byte(&two, to), Affinity::Before),
                ),
                text: String::new(),
            }
        }
        11..=12 => Edit::SetRunProperties {
            range: span(seeded, source),
            properties: vec![run_property(seeded)],
        },
        13 => {
            let (paragraph, text, at) = place(seeded, source);
            Edit::SplitParagraph {
                at: EditPosition::typing(paragraph, byte(&text, at)),
            }
        }
        14 => {
            let (first, second) = neighbors(seeded, source)?;
            Edit::MergeParagraphs { first, second }
        }
        15 => {
            let (paragraph, _, _) = place(seeded, source);
            let at = EditPosition::new(paragraph, 0, Affinity::After);
            let property = if seeded.chance(50) {
                let alignment = [Alignment::Center, Alignment::End, Alignment::Both];
                ParagraphProperty::Alignment(Some(alignment[seeded.below(alignment.len())]))
            } else {
                ParagraphProperty::SpaceAfter(Some(u32::try_from(seeded.below(4)).unwrap() * 120))
            };
            Edit::SetParagraphProperties {
                range: EditRange::caret(at),
                properties: vec![property],
            }
        }
        case @ 16..=21 => return table_edit(seeded, source, case),
        _ => Edit::SetHyperlink {
            range: span(seeded, source),
            target: LinkTarget::External("https://example.com/".to_owned()),
            style: None,
            tooltip: None,
        },
    })
}

/// The random edit of a table of `source` that the case `case` of [`random_edit`], from 16 to
/// 21, names, if one fits it.
fn table_edit(seeded: &mut Seeded, source: &SourceDocument, case: usize) -> Option<Edit> {
    Some(match case {
        16 => {
            let (cell, _) = table_cell(seeded, source)?;
            Edit::InsertRows {
                cell,
                below: seeded.chance(50),
                count: 1,
            }
        }
        17 => {
            let (cell, rows) = table_cell(seeded, source)?;
            if rows < 2 {
                return None;
            }
            Edit::DeleteRows {
                first: cell,
                last: cell,
            }
        }
        18 => {
            let (cell, _) = table_cell(seeded, source)?;
            Edit::InsertColumns {
                cell,
                right: seeded.chance(50),
                count: 1,
            }
        }
        19 => {
            let (cell, _) = table_cell(seeded, source)?;
            let paragraph = source.cell_contents(cell)?.start.paragraph;
            let size = (1 + seeded.below(2), 1 + seeded.below(2));
            Edit::InsertTable {
                at: EditPosition::new(paragraph, 0, Affinity::After),
                table: NewTable::new(size.0, size.1, 2400),
            }
        }
        20 => {
            let (first, _) = table_cell(seeded, source)?;
            let (last, _) = table_cell(seeded, source)?;
            Edit::MergeCells { first, last }
        }
        _ => table_control(seeded, source)?,
    })
}

/// A random edit of a picture or a shape of `source`: a new picture, one copied to another place,
/// or a change of one that no tracked change deleted.
pub(super) fn object_edit(seeded: &mut Seeded, source: &SourceDocument) -> Option<Edit> {
    let (paragraph, text, at) = place(seeded, source);
    let at = EditPosition::typing(paragraph, byte(&text, at));
    let mut drawings = source.drawings();
    drawings.retain(|drawing| {
        source
            .object_properties(*drawing)
            .is_some_and(|held| !held.deleted)
    });
    if drawings.is_empty() || seeded.chance(25) {
        return Some(if seeded.chance(50) {
            picture(at, u8::try_from(seeded.below(6)).unwrap())
        } else {
            new_shape(seeded, at)
        });
    }
    if seeded.chance(20) {
        return group_edit(seeded, source, &drawings, paragraph);
    }
    if seeded.chance(8) {
        return Some(new_caption(seeded, source, paragraph));
    }
    let object = drawings[seeded.below(drawings.len())];
    if seeded.chance(10) {
        return Some(Edit::Paste {
            range: EditRange::caret(at),
            fragment: source.copy_object(object).ok()?,
            format: f_office::transaction::PasteFormat::KeepSource,
        });
    }
    if seeded.chance(10) {
        let to = f_office::transaction::ObjectPlace::InText(at);
        return Some(Edit::MoveObject { object, to });
    }
    let holder = if seeded.chance(30) && paragraph.part() == object.part() {
        paragraph
    } else {
        source.paragraph_around(object)?
    };
    let mut edits = every_edit(object, holder);
    Some(edits.swap_remove(seeded.below(edits.len())))
}

/// The edit that draws a random shape at `at` in its line, or beside its paragraph.
fn new_shape(seeded: &mut Seeded, at: EditPosition) -> Edit {
    let kinds = [
        ShapeKind::Rectangle,
        ShapeKind::Oval,
        ShapeKind::Arrow,
        ShapeKind::TextBox,
        ShapeKind::TextBox,
    ];
    let kind = kinds[seeded.below(kinds.len())];
    let at = if seeded.chance(30) {
        ObjectPlace::InText(at)
    } else {
        beside(seeded, at.paragraph)
    };
    let shape = NewShape::new(kind, inches(150), inches(75));
    Edit::InsertShape { at, shape }
}

/// A random place on the page beside `paragraph`.
fn beside(seeded: &mut Seeded, paragraph: NodeKey) -> ObjectPlace {
    let mut side = || inches(i64::try_from(seeded.below(5)).unwrap() * 50);
    ObjectPlace::WithText {
        paragraph,
        left: side(),
        top: side(),
    }
}

/// A random edit that puts some of `drawings` into a group held by `paragraph`, or takes a group
/// apart.
fn group_edit(
    seeded: &mut Seeded,
    source: &SourceDocument,
    drawings: &[NodeKey],
    paragraph: NodeKey,
) -> Option<Edit> {
    let held = |drawing: &NodeKey| source.object_properties(*drawing).unwrap();
    let groups = drawings
        .iter()
        .filter(|one| held(one).kind == ObjectKind::Group);
    let groups: Vec<NodeKey> = groups.copied().collect();
    if let Some(object) = groups.get(seeded.below(groups.len().max(1)))
        && seeded.chance(50)
    {
        let at = beside(seeded, source.paragraph_around(*object)?);
        return Some(Edit::UngroupObject {
            object: *object,
            at,
        });
    }
    let mut floating: Vec<NodeKey> = drawings
        .iter()
        .filter(|one| held(one).wrap.floats() && one.part() == paragraph.part())
        .copied()
        .collect();
    while floating.len() > 2 && seeded.chance(60) {
        floating.remove(seeded.below(floating.len()));
    }
    let mut members = Vec::new();
    for object in floating {
        let mut side = || inches(i64::try_from(seeded.below(6)).unwrap() * 40);
        members.push(GroupMember::new(object, side(), side()));
    }
    let at = beside(seeded, paragraph);
    Some(Edit::GroupObjects { members, at })
}

/// The edit that gives `paragraph` or the first table of `source` a caption.
fn new_caption(seeded: &mut Seeded, source: &SourceDocument, paragraph: NodeKey) -> Edit {
    let table = source
        .body_blocks()
        .into_iter()
        .find_map(|block| match block {
            Block::Table(node) => Some(node),
            _ => None,
        });
    let (label, place) = match table.filter(|_| seeded.chance(40)) {
        Some(table) => ("Table", CaptionPlace::Above(table)),
        None => ("Figure", CaptionPlace::Below(paragraph)),
    };
    let caption = NewCaption::new(label.to_owned(), words(seeded), place);
    Edit::InsertCaption { caption }
}

/// Whether `edit` makes a story, takes one away or changes a section, which is no suggestion that
/// a commenter makes.
pub(super) const fn is_no_suggestion(edit: &Edit) -> bool {
    matches!(
        edit,
        Edit::InsertFootnote { .. }
            | Edit::InsertEndnote { .. }
            | Edit::InsertHeader { .. }
            | Edit::InsertFooter { .. }
            | Edit::RemoveHeader { .. }
            | Edit::RemoveFooter { .. }
            | Edit::SetSectionProperties { .. }
    )
}

/// A random edit that makes a story or takes one away: a note, or a header or a footer of a
/// section.
fn story_edit(seeded: &mut Seeded, source: &SourceDocument) -> Option<Edit> {
    let paragraphs = source.paragraphs();
    let paragraph = paragraphs[seeded.below(paragraphs.len())];
    let text = source.text(paragraph).ok()?.text().to_owned();
    let at = seeded.below(text.chars().count() + 1);
    let at = EditPosition::typing(paragraph, byte(&text, at));
    let pages = [HeaderPages::Default, HeaderPages::First][seeded.below(2)];
    Some(match seeded.below(10) {
        8..=9 => Edit::SetSectionProperties {
            range: EditRange::caret(at),
            properties: vec![SectionProperty::Columns {
                count: 1 + u16::try_from(seeded.below(3)).unwrap(),
                space: 360,
            }],
        },
        0..=2 => Edit::InsertFootnote { at },
        3 => Edit::InsertEndnote { at },
        4..=5 => Edit::InsertHeader { at, pages },
        6 => Edit::InsertFooter { at, pages },
        _ => Edit::RemoveHeader { at, pages },
    })
}

/// A random edit of the first table of `source` by Word's table controls and commands: its
/// columns distributed, the table fitted, resized or moved, cells split or deleted, the table
/// split, header rows set or a text direction, if it has a table.
fn table_control(seeded: &mut Seeded, source: &SourceDocument) -> Option<Edit> {
    let (first, _) = table_cell(seeded, source)?;
    let (last, _) = table_cell(seeded, source)?;
    let step = |count: usize| i32::try_from(count).unwrap() - 2;
    Some(match seeded.below(9) {
        0 => Edit::DistributeColumns { first, last },
        1 => Edit::FitTable {
            table: first,
            fit: [TableFit::Contents, TableFit::Window, TableFit::FixedWidths][seeded.below(3)],
        },
        2 => Edit::ResizeTable {
            table: first,
            width: 4000 + 500 * u32::try_from(seeded.below(8)).unwrap(),
        },
        3 => Edit::MoveTable {
            table: first,
            x: step(seeded.below(5)) * 360,
            y: step(seeded.below(5)) * 120,
        },
        4 => Edit::SplitCells {
            first,
            last,
            columns: 1 + seeded.below(2),
            rows: 1 + seeded.below(2),
            merge: seeded.chance(50),
        },
        5 => Edit::DeleteCells {
            first,
            last,
            deletion: [
                CellDeletion::ShiftLeft,
                CellDeletion::ShiftUp,
                CellDeletion::EntireRows,
                CellDeletion::EntireColumns,
            ][seeded.below(4)],
        },
        6 => Edit::SplitTable { cell: first },
        7 => Edit::SetHeaderRows {
            first,
            last,
            repeat: seeded.chance(50),
        },
        _ => Edit::SetCellProperties {
            cells: vec![first],
            properties: vec![CellProperty::TextDirection(
                [None, Some(CellTextDirection::BottomToTop)][seeded.below(2)],
            )],
        },
    })
}

/// A random edit of the review of `source`: a new comment, a reply, a resolution or a removal of
/// one, or an acceptance or a rejection of tracked changes.
pub(super) fn review_edit(seeded: &mut Seeded, source: &SourceDocument) -> Option<Edit> {
    let threads = source.comment_threads();
    let on = threads.get(seeded.below(threads.len().max(1)));
    let comment = |comment: &ThreadComment| comment.id.clone();
    Some(match seeded.below(10) {
        0..=1 => Edit::AddComment {
            range: span(seeded, source),
            text: words(seeded),
            date: Some(format!("2026-12-30T10:00:0{}Z", seeded.below(10))),
        },
        2 => Edit::ReplyToComment {
            comment: comment(&on?.comment),
            text: words(seeded),
            date: None,
        },
        3 => Edit::ResolveComment {
            comment: comment(&on?.comment),
            resolved: !on?.resolved,
        },
        4 => Edit::DeleteComment {
            comment: comment(on?.replies.first().unwrap_or(&on?.comment)),
        },
        5..=6 => Edit::AcceptRevisions {
            range: span(seeded, source),
            scope: scope(seeded),
        },
        7 => Edit::RejectRevisions {
            range: span(seeded, source),
            scope: scope(seeded),
        },
        8 => {
            let changes = source.tracked_changes();
            let change = changes.get(seeded.below(changes.len().max(1)))?;
            Edit::CommentOnRevision {
                range: change.shown,
                text: words(seeded),
                date: None,
            }
        }
        _ => Edit::ReviewAll {
            author: seeded
                .chance(70)
                .then(|| NAMES[seeded.below(COPIES)].to_owned()),
            accept: seeded.chance(50),
        },
    })
}

/// Random edits of the definitions of `source`: a heading style that a paragraph takes, which
/// the first edit adds to the styles part, a new list of a paragraph, or Word's switch of Track
/// Changes turned the other way.
pub(super) fn definition_edits(seeded: &mut Seeded, source: &SourceDocument) -> Vec<Edit> {
    let (paragraph, _, _) = place(seeded, source);
    let at = EditRange::caret(EditPosition::new(paragraph, 0, Affinity::After));
    match seeded.below(3) {
        0 => {
            let level = u8::try_from(4 + seeded.below(3)).unwrap();
            vec![
                Edit::AddStyle {
                    style: BuiltInStyle::Heading(level),
                },
                Edit::SetParagraphProperties {
                    range: at,
                    properties: vec![ParagraphProperty::Style(Some(format!("Heading{level}")))],
                },
            ]
        }
        1 => vec![Edit::NewList {
            range: at,
            list: ListDefinition::new(vec![LevelDefinition::new("decimal", "%1.", 1, (720, 360))]),
        }],
        _ => vec![Edit::SetTrackRevisions {
            on: !source.tracks_revisions(),
        }],
    }
}

/// The scope of a review of one listed change, or none.
fn scope(seeded: &mut Seeded) -> Option<ChangeScope> {
    [
        None,
        Some(ChangeScope::Text),
        Some(ChangeScope::Characters),
        Some(ChangeScope::Paragraphs),
    ][seeded.below(4)]
}

/// An update on its way from one copy to another.
struct Frame {
    to: usize,
    update: Vec<u8>,
}

/// An agent's edit of a file of the room's copy, which the room merges some steps later.
struct AgentJob {
    version: Vec<u8>,
    file: Vec<u8>,
}

/// One random session.
struct Session {
    seeded: Seeded,
    room: Room,
    frames: VecDeque<Frame>,
    offline: [bool; COPIES],
    agent: Option<AgentJob>,
    batches: Vec<BatchId>,
    /// The room's own copy, which reads whom each update names before it takes it.
    server: CollabDoc,
    /// Whether the document has pictures, which the copies edit too.
    pictures: bool,
}

/// Whom the update `update` names on `doc`.
pub(super) fn claims_of(doc: &mut CollabDoc, update: &[u8]) -> Vec<Attribution> {
    let claims = doc.update_attributions(update).unwrap().unwrap();
    serde_json::from_str(&claims).unwrap()
}

/// The name of the person of each copy: two people of one name are two.
const NAMES: [&str; COPIES] = ["Ada", "Bo", "Ada"];

/// Whom copy `copy` signs as: two accounts and a guest.
fn signer(copy: usize) -> Attribution {
    match copy {
        0 => Attribution::user("account-0"),
        1 => Attribution::unverified(),
        _ => Attribution::user("account-2"),
    }
}

impl Session {
    fn new(seed: u64, pictures: bool) -> Self {
        let mut docx = document(
            &["first paragraph", "", "third one", "the last"],
            Some((2, 2)),
        );
        if pictures {
            docx = with_pictures(&docx);
        }
        let mut room = Room::new(&docx, &ACTORS);
        for (copy, client) in room.clients.iter_mut().enumerate() {
            SourceHost::set_revision_author(client, Some(NAMES[copy].to_owned()));
            client.set_attribution(signer(copy));
            client.set_clock(|| Some("2026-12-30T10:00:00Z".to_owned()));
        }
        let server = CollabDoc::load(&room.clients[0].doc().export_snapshot().unwrap()).unwrap();
        Self {
            seeded: Seeded(seed),
            room,
            server,
            frames: VecDeque::new(),
            offline: [false; COPIES],
            agent: None,
            batches: Vec::new(),
            pictures,
        }
    }

    /// Puts the new updates of copy `from` on their way to the other copies.
    fn send(&mut self, from: usize) {
        for update in self.room.take(from) {
            self.check_claims(from, &update);
            for to in (0..COPIES).filter(|&to| to != from) {
                self.frames.push_back(Frame {
                    to,
                    update: update.clone(),
                });
            }
        }
    }

    /// Checks that the update `update` of copy `from` names no one but the person of the copy,
    /// or the agent whose edits the copy merges, and gives it to the room's copy. The room may
    /// read another name where someone else typed at the same time into the text that an undo
    /// brings back: then the version that the person saw reads none.
    fn check_claims(&mut self, from: usize, update: &[u8]) {
        let own = |claims: &[Attribution]| {
            claims
                .iter()
                .all(|claim| *claim == signer(from) || (from == 0 && *claim == agent()))
        };
        let claims = claims_of(&mut self.server, update);
        if !own(&claims) {
            let seen = claims_of(&mut self.seen_by(from, update), update);
            assert!(own(&seen), "copy {from} names {seen:?}");
        }
        self.server.apply_update(update).unwrap();
    }

    /// The version of copy `from` before its operations `update`.
    fn seen_by(&self, from: usize, update: &[u8]) -> CollabDoc {
        let doc = self.room.clients[from].doc().loro();
        let start = LoroDoc::decode_import_blob_meta(update, false)
            .unwrap()
            .partial_start_vv;
        let mut version = doc.oplog_vv();
        for (actor, counter) in start.iter() {
            version.set_end(ID::new(*actor, *counter));
        }
        let earlier = doc.fork_at(&doc.vv_to_frontiers(&version)).unwrap();
        CollabDoc::load(&earlier.export(ExportMode::Snapshot).unwrap()).unwrap()
    }

    /// One random step.
    fn step(&mut self) {
        let copy = self.seeded.below(COPIES);
        match self.seeded.below(20) {
            0..=8 => self.edit(copy),
            9..=13 => self.deliver(),
            14 => {
                let _ = SourceHost::undo(self.room.client(copy)).unwrap();
            }
            15 => {
                let _ = SourceHost::redo(self.room.client(copy)).unwrap();
            }
            16 => self.agent(),
            17 => {
                if let Some(batch) = self.batches.last().cloned()
                    && self.room.clients[copy].doc().holds_batch(&batch)
                {
                    self.room.client(copy).undo_agent_batch(&batch).unwrap();
                }
            }
            18 if self.seeded.chance(50) => self.show(copy),
            18 => self.offline[copy] = !self.offline[copy],
            _ => self.check_file(copy),
        }
        self.send(copy);
        self.send(0);
    }

    /// Makes copy `copy` show its tracked changes, or hide them, or show the original.
    fn show(&mut self, copy: usize) {
        let modes = [
            MarkupMode::InlineMarkup,
            MarkupMode::NoMarkup,
            MarkupMode::Original,
        ];
        let mode = modes[self.seeded.below(modes.len())];
        SourceHost::set_markup_mode(self.room.client(copy), mode).unwrap();
    }

    /// A random edit of copy `copy`.
    fn edit(&mut self, copy: usize) {
        let client = self.room.client(copy);
        let edits: Vec<Edit> = if self.pictures && self.seeded.chance(40) {
            object_edit(&mut self.seeded, client.source())
                .into_iter()
                .collect()
        } else if self.seeded.chance(6) {
            definition_edits(&mut self.seeded, client.source())
        } else if self.seeded.chance(30) {
            review_edit(&mut self.seeded, client.source())
                .into_iter()
                .collect()
        } else {
            random_edit(&mut self.seeded, client.source())
                .into_iter()
                .collect()
        };
        if edits.is_empty() {
            return;
        }
        SourceHost::set_own_tracking(client, self.seeded.chance(40));
        match SourceHost::apply(client, &edits, None, HistoryMode::New) {
            Ok(_) | Err(CollabError::Engine(_)) => {}
            Err(error) => panic!("the edit failed: {error:?}"),
        }
    }

    /// Gives one update on its way to its copy: the first, or another out of order; once, or
    /// twice; or drops it.
    fn deliver(&mut self) {
        let waiting: Vec<usize> = (0..self.frames.len())
            .filter(|&index| !self.offline[self.frames[index].to])
            .collect();
        if waiting.is_empty() {
            return;
        }
        let index = if self.seeded.chance(70) {
            waiting[0]
        } else {
            waiting[self.seeded.below(waiting.len())]
        };
        let Some(frame) = self.frames.remove(index) else {
            return;
        };
        if self.seeded.chance(5) {
            return;
        }
        self.room
            .client(frame.to)
            .apply_update(&frame.update)
            .unwrap();
        // The pictures that the update names come after it, now or with a later one.
        if self.pictures && self.seeded.chance(60) {
            self.room.fetch(frame.to);
        }
        if self.seeded.chance(10) {
            self.frames.push_back(frame);
        }
    }

    /// Starts an agent's edit of the room's copy's file, or merges the one that waits.
    fn agent(&mut self) {
        if let Some(job) = self.agent.take() {
            let (batch, _) = self
                .room
                .client(0)
                .merge_agent_docx(&job.version, &job.file, &agent())
                .unwrap();
            self.batches.push(batch.id);
            return;
        }
        let doc = self.room.clients[0].doc();
        let version = doc.export_version();
        let file = doc.export_docx().unwrap();
        let mut source = open_source(&file).unwrap();
        source.set_revision_author(Some("Helper".to_owned()));
        source.set_own_tracking(self.seeded.chance(50));
        for _ in 0..=self.seeded.below(4) {
            let edits: Vec<Edit> = if self.pictures && self.seeded.chance(40) {
                object_edit(&mut self.seeded, &source).into_iter().collect()
            } else if self.seeded.chance(15) {
                definition_edits(&mut self.seeded, &source)
            } else {
                random_edit(&mut self.seeded, &source).into_iter().collect()
            };
            let _ = source.apply(&edits, None, HistoryMode::New);
        }
        let file = source.write_package(&file, &Limits::default()).unwrap();
        self.agent = Some(AgentJob { version, file });
    }

    /// Checks that the file of copy `copy` opens again as the document that the copy shows.
    fn check_file(&self, copy: usize) {
        let client = &self.room.clients[copy];
        let file = open_source(&client.doc().export_docx().unwrap()).unwrap();
        assert_eq!(
            super::dump(&file),
            super::dump(client.source()),
            "copy {copy}"
        );
    }

    /// Brings every copy online and gives each the operations that it lacks by its state
    /// vector, as copies that join a room again do, and checks that all hold one document.
    fn checkpoint(&mut self) {
        self.offline = [false; COPIES];
        for to in 0..COPIES {
            for from in (0..COPIES).filter(|&from| from != to) {
                let known = self.room.clients[to].doc().export_state_vector();
                let missing = self.room.clients[from]
                    .doc()
                    .export_updates_since(&known)
                    .unwrap();
                self.room.client(to).apply_update(&missing).unwrap();
            }
        }
        for copy in 0..COPIES {
            self.room.take(copy);
        }
        for copy in 0..COPIES {
            self.room.fetch(copy);
            assert_eq!(self.room.clients[copy].missing_media(), []);
        }
        self.room.check();
    }
}

/// Writes the file `docx` of the checkpoint after step `step` of the session of seed `seed` of
/// the kind `room`
/// into the folder that the variable `F_OFFICE_COLLAB_CHECKPOINTS` names, if it names one, so
/// that Word can open the files of every checkpoint.
pub(super) fn keep_checkpoint(room: &str, seed: u64, step: usize, docx: &[u8]) {
    if let Some(folder) = std::env::var_os("F_OFFICE_COLLAB_CHECKPOINTS") {
        let path = std::path::Path::new(&folder).join(format!("{room}-{seed:03}-{step:03}.docx"));
        std::fs::write(path, docx).unwrap();
    }
}

/// Runs the session of seed `seed`, of a document with pictures where `pictures`, and checks each
/// of its checkpoints.
fn run(seed: u64, pictures: bool) {
    let mut session = Session::new(0xC011_AB00 + seed, pictures);
    for step in 1..=STEPS {
        session.step();
        if step % CHECKPOINT == 0 {
            session.checkpoint();
            let docx = session.room.clients[0].doc().export_docx().unwrap();
            let kind = if pictures { "pictures" } else { "room" };
            keep_checkpoint(kind, seed, step, &docx);
        }
    }
}

/// Runs the sessions of the seeds below `count` at the same time, on [`THREADS`] threads, of
/// documents with pictures where `pictures`.
fn run_all(count: u64, pictures: bool) {
    let failed: Vec<u64> = std::thread::scope(|scope| {
        let parts: Vec<_> = (0..THREADS)
            .map(|part| {
                scope.spawn(move || {
                    (part..count)
                        .step_by(usize::try_from(THREADS).unwrap())
                        .filter(|&seed| std::panic::catch_unwind(|| run(seed, pictures)).is_err())
                        .collect::<Vec<u64>>()
                })
            })
            .collect();
        parts
            .into_iter()
            .flat_map(|part| part.join().unwrap())
            .collect()
    });
    assert_eq!(failed, [0; 0], "the seeds of the sessions that failed");
}

#[test]
fn random_sessions_end_with_one_document_on_every_copy() {
    run_all(SESSIONS, false);
}

#[test]
fn random_sessions_with_pictures_end_with_one_document_on_every_copy() {
    run_all(SESSIONS, true);
}

#[test]
#[ignore = "takes minutes: run it after a change of the crate"]
fn many_random_sessions_end_with_one_document_on_every_copy() {
    run_all(960, false);
}

#[test]
#[ignore = "takes minutes: run it after a change of the crate"]
fn many_random_sessions_with_pictures_end_with_one_document_on_every_copy() {
    run_all(960, true);
}

/// The seeds of the sessions that the variable `F_OFFICE_COLLAB_SEEDS` names, with commas between
/// them, to run again the ones that the long runs found.
pub(super) fn named_seeds() -> Vec<u64> {
    let named = std::env::var("F_OFFICE_COLLAB_SEEDS").unwrap_or_default();
    let seeds = named.split(',').filter(|seed| !seed.is_empty());
    seeds.map(|seed| seed.parse().unwrap()).collect()
}

#[test]
#[ignore = "runs the sessions of the seeds that a variable names"]
fn the_named_random_sessions_with_pictures() {
    for seed in named_seeds() {
        let passed = std::panic::catch_unwind(|| run(seed, true)).is_ok();
        println!("seed {seed} passed: {passed}");
    }
}

/// Text typed within a deletion of another person of the same name took the deletion's mark.
#[test]
fn the_session_of_the_seed_418_ends_with_one_document() {
    run(418, false);
}

/// An endnote stood in the text twice, and the copy lost sight of the one that stayed.
#[test]
fn the_session_of_the_seed_557_ends_with_one_document() {
    run(557, false);
}

/// A comment lost its place with a cell that an undo took away, and the copy that wrote the cell
/// again did not show it until the next update.
#[test]
fn the_session_of_the_seed_502_ends_with_one_document() {
    run(502, false);
}

/// A range whose tracked changes went and came again took the deletion of a floating picture in
/// it along.
#[test]
fn the_picture_sessions_of_the_seeds_25_and_26_end_with_one_document() {
    run(25, true);
    run(26, true);
}

/// Text typed between two copies of one picture took the mark of the pictures.
#[test]
fn the_picture_sessions_of_the_seeds_11_and_30_end_with_one_document() {
    run(11, true);
    run(30, true);
}

/// A new picture beside one that someone turned took the turn.
#[test]
fn the_picture_sessions_of_the_seeds_72_and_84_end_with_one_document() {
    run(72, true);
    run(84, true);
}

/// Text came next to a floating picture that a tracked change deleted, where the edit engine
/// writes none.
#[test]
fn the_picture_session_of_the_seed_577_ends_with_one_document() {
    run(577, true);
}

/// One drawing stood in the text twice, and both let float took one ID.
#[test]
fn the_picture_session_of_the_seed_119_ends_with_one_document() {
    run(119, true);
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 24,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// Each number is the seed of one step, so that a session that fails shrinks to the few
    /// steps that make it fail.
    #[test]
    fn any_steps_of_three_copies_end_with_one_document(
        steps in prop::collection::vec(any::<u64>(), 1..60),
        pictures in any::<bool>(),
    ) {
        let mut session = Session::new(0, pictures);
        for step in steps {
            session.seeded = Seeded(step);
            session.step();
        }
        session.checkpoint();
        session.check_file(0);
    }
}
