//! The edit check of the round trip: one patch operation of each [`Case`] on a document, at
//! the block that a fixed rule chooses from the document's text blocks, each made alone on the
//! file as it was with [`crate::edit::apply`], and what the new file gives ([`Made`]). The rules
//! read no document text into the edit list but the word that a range of text names, and the
//! XML of the paragraph that a remove expects.

use std::sync::OnceLock;

use f_office_opc::{CONTENT_TYPES_PART, Limits, Package, relationships_part};
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder as _};

use crate::edit::{
    self, At, Comment, EditFault, EditLimits, EditOptions, Edited, Inline, Operation, PatchFault,
    Payload, Position, TextFault, TrackChanges, Verb, WholePartFault,
};
use crate::{
    Address, Document, Error, FontDatabase, Options, TextBlock, TextBlockKind, Warned, Warning,
};

/// The text that [`Case::AddText`] adds after its word.
const ADDED: &str = " [added]";

/// The text and the author of the comment of [`Case::Comment`] and [`Case::CommentText`].
const COMMENT: (&str, &str) = ("Comment of the edit check", "Edit check");

/// The text that describes the picture of [`Case::InlineAfter`] and [`Case::InlineAppend`].
const DESCR: &str = "Gray image of the edit check";

/// The width and the height in pixels of the picture of [`Case::InlineAfter`], a PNG file
/// without a resolution: 25 by 12.5 inches at the 96 pixels per inch that `inline` then takes,
/// wider than the column of any page that Word makes, so that `inline` makes it as wide as its
/// column.
const IMAGE_PIXELS: (u32, u32) = (2_400, 1_200);

/// The gray of every pixel of the picture of [`Case::InlineAfter`].
const IMAGE_GRAY: u8 = 0xc0;

/// The fewest characters of the word that [`Case::ReplaceText`] replaces.
const MIN_WORD_CHARS: usize = 4;

/// A case of the edit check: one patch operation, with the rule that chooses its block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Case {
    /// In the first paragraph of the document, in the order of the text blocks, whose text
    /// holds a word (letters and digits) of at least four characters only once, replaces the
    /// range of text of the first such word with the word in brackets. A word next to a brace,
    /// which may be part of a marker such as `{PAGE}`, does not count.
    ReplaceText,
    /// Adds ` [added]` after the word that [`Case::ReplaceText`] chooses, in its paragraph.
    AddText,
    /// Removes the word that [`Case::ReplaceText`] chooses, in its paragraph.
    RemoveText,
    /// Removes, by its address and with its XML as `expect`, the first paragraph of the body
    /// whose text is not empty, among the blocks of the body after its first block and before
    /// its last.
    RemoveParagraph,
    /// Comments on all of the first paragraph of the body whose text is not empty.
    Comment,
    /// Comments on the word that [`Case::ReplaceText`] chooses, in its paragraph.
    CommentText,
    /// Adds a picture of a PNG image of 2,400 by 1,200 gray pixels without a resolution after
    /// the paragraph that [`Case::Comment`] chooses, at its own size, which `inline` makes as
    /// wide as the column.
    InlineAfter,
    /// Adds the picture of [`Case::InlineAfter`] at the end of the paragraph that
    /// [`Case::Comment`] chooses.
    InlineAppend,
}

impl Case {
    /// Every case, in the order of the counts.
    pub const ALL: [Self; 8] = [
        Self::ReplaceText,
        Self::AddText,
        Self::RemoveText,
        Self::RemoveParagraph,
        Self::Comment,
        Self::CommentText,
        Self::InlineAfter,
        Self::InlineAppend,
    ];

    /// The name of the case in the counts.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::ReplaceText => "replace-text",
            Self::AddText => "add-text",
            Self::RemoveText => "remove-text",
            Self::RemoveParagraph => "remove-paragraph",
            Self::Comment => "comment",
            Self::CommentText => "comment-text",
            Self::InlineAfter => "inline-after",
            Self::InlineAppend => "inline-append",
        }
    }

    /// The operation that the rule chooses in the file `docx`, whose text blocks are `blocks`,
    /// or none when no block fits it.
    #[must_use]
    pub fn operation(self, docx: &[u8], blocks: &[TextBlock]) -> Option<Operation> {
        let word =
            || replace_word(blocks).map(|(block, word)| (block.address.clone(), word.to_owned()));
        match self {
            Self::ReplaceText => word().map(|(at, word)| {
                let with = format!("[{word}]");
                text_operation(Verb::Replace, at, word, Some(Payload::Value(with)), None)
            }),
            Self::AddText => word().map(|(at, word)| {
                text_operation(
                    Verb::Add,
                    at,
                    word,
                    Some(Payload::Value(ADDED.to_owned())),
                    Some(Position::After),
                )
            }),
            Self::RemoveText => {
                word().map(|(at, word)| text_operation(Verb::Remove, at, word, None, None))
            }
            Self::RemoveParagraph => remove_paragraph(docx, blocks),
            Self::Comment => first_text_paragraph(blocks).map(|at| comment(at, None)),
            Self::CommentText => word().map(|(at, word)| comment(at, Some(word))),
            Self::InlineAfter => inline(blocks, Position::After),
            Self::InlineAppend => inline(blocks, Position::Append),
        }
    }

    /// Whether the operation changes or adds parts other than the main document part: the
    /// comments part, or the image part, with the main part's relationships and the content
    /// types.
    const fn adds_parts(self) -> bool {
        matches!(
            self,
            Self::Comment | Self::CommentText | Self::InlineAfter | Self::InlineAppend
        )
    }
}

/// An operation of the verb `verb` on the range `text` of the paragraph at `at`.
fn text_operation(
    verb: Verb,
    at: Address,
    text: String,
    payload: Option<Payload>,
    pos: Option<Position>,
) -> Operation {
    let mut operation = Operation::new(verb);
    operation.at = Some(At::Address(at));
    operation.text = Some(text);
    operation.payload = payload;
    operation.pos = pos;
    operation
}

/// The comment of [`Case::Comment`] at `at`, on the range `text` when given.
fn comment(at: Address, text: Option<String>) -> Operation {
    let (value, author) = COMMENT;
    let mut operation = Operation::new(Verb::Add);
    operation.at = Some(At::Address(at));
    operation.text = text;
    operation.payload = Some(Payload::Comment(Comment::new(
        author.to_owned(),
        value.to_owned(),
    )));
    operation
}

/// The picture of [`Case::InlineAfter`] at `pos` of the paragraph that [`Case::Comment`]
/// chooses.
fn inline(blocks: &[TextBlock], pos: Position) -> Option<Operation> {
    let at = first_text_paragraph(blocks)?;
    let image = edit::image_file(check_image()?.to_vec(), &EditLimits::default()).ok()?;
    let mut operation = Operation::new(Verb::Add);
    operation.at = Some(At::Address(at));
    operation.pos = Some(pos);
    operation.payload = Some(Payload::Inline(Inline::new(image, DESCR.to_owned())));
    Some(operation)
}

/// The operation of [`Case::RemoveParagraph`] in the file `docx`: its `expect` is the XML of the
/// paragraph's element, by the source span of its block.
fn remove_paragraph(docx: &[u8], blocks: &[TextBlock]) -> Option<Operation> {
    let body: Vec<&TextBlock> = blocks
        .iter()
        .filter(|block| block.address.steps().len() == 1)
        .collect();
    let inner = body.get(1..body.len().saturating_sub(1))?;
    let (block, _, _) = inner
        .iter()
        .filter_map(|block| paragraph(block))
        .find(|(_, _, text)| !text.is_empty())?;
    let package = Package::open(docx, &Limits::default()).ok()?;
    let main = package.main_document().ok()?;
    let xml = package.part(&main)?.get(block.source.clone()?)?;
    let mut operation = Operation::new(Verb::Remove);
    operation.at = Some(At::Address(block.address.clone()));
    operation.expect = Some(String::from_utf8_lossy(xml).into_owned());
    Some(operation)
}

/// What one operation of the check gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditOutcome {
    /// The rule found no block for the case.
    NoAddress,
    /// `apply` refused the operation, for the fault of this kind, such as `text-not-found`.
    Refused(String),
    /// `apply` made the operation.
    Made(Made),
}

/// What a made operation gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Made {
    /// Whether the new file lays out.
    pub lays_out: bool,
    /// Whether the new file's text blocks are those that the operation makes: none when the
    /// operation gives no expected blocks, as a remove of a paragraph's XML, and false when the
    /// new file does not lay out.
    pub blocks_confirmed: Option<bool>,
    /// Whether the new file opens with every part of the file before and the bytes of each part
    /// that the operation does not change, and adds no part that the operation does not add:
    /// a comment and a picture change the main part's relationships part and the content types
    /// part, a comment also the comments part, which it adds when the file has none, and a
    /// picture adds its image part. A comment and a tracked change also write the people part.
    pub other_parts_kept: bool,
    /// Whether the operation warned that a note stays in its part ([`Warning::NoteKept`]).
    pub note_kept: bool,
}

/// Lays out `docx` for its text blocks, makes the operation of each case alone on it, and lays
/// out each new file.
///
/// # Errors
///
/// Returns the error of the layout of `docx`.
pub fn edits(
    docx: &[u8],
    fonts: &FontDatabase,
    options: &Options,
) -> Result<Vec<(Case, EditOutcome)>, Error> {
    edits_with_mode(docx, fonts, options, false)
}

/// Lays out `docx` for its text blocks, makes the operation of each case alone on it with
/// tracked changes enabled (and `enable_in_settings: true`), lays out each new file, and checks
/// `AcceptAll` and `RejectAll` round-trip text invariants.
///
/// # Errors
///
/// Returns the error of the layout of `docx`.
pub fn edits_tracked(
    docx: &[u8],
    fonts: &FontDatabase,
    options: &Options,
) -> Result<Vec<(Case, EditOutcome)>, Error> {
    edits_with_mode(docx, fonts, options, true)
}

fn edits_with_mode(
    docx: &[u8],
    fonts: &FontDatabase,
    options: &Options,
    track_changes: bool,
) -> Result<Vec<(Case, EditOutcome)>, Error> {
    let before = Document::open(docx, fonts, options)?;
    let blocks = before.value.text_blocks();
    Ok(Case::ALL
        .into_iter()
        .map(|case| {
            let outcome =
                case.operation(docx, blocks)
                    .map_or(EditOutcome::NoAddress, |operation| {
                        check(
                            docx,
                            blocks,
                            (case, operation),
                            (fonts, options),
                            track_changes,
                        )
                    });
            (case, outcome)
        })
        .collect())
}

/// Makes the operation `operation` of `case` on `docx`, whose text blocks are `blocks`, and
/// checks the new file.
fn check(
    docx: &[u8],
    blocks: &[TextBlock],
    (case, operation): (Case, Operation),
    (fonts, options): (&FontDatabase, &Options),
    track_changes: bool,
) -> EditOutcome {
    let target = options.configuration.target.unwrap_or_default();
    let mut edit_options = EditOptions::default();
    if track_changes {
        let mut tc = TrackChanges::new("Edit check".to_owned());
        tc.date = Some("2026-12-07T00:00:00Z".to_owned());
        tc.enable_in_settings = true;
        edit_options.track_changes = Some(tc);
    }
    match edit::apply(docx, blocks, &[operation], target, &edit_options) {
        Err(error) => EditOutcome::Refused(fault_kind(&error.fault)),
        Ok(edited) => EditOutcome::Made(made(
            docx,
            blocks,
            case,
            &edited,
            (fonts, options),
            track_changes,
        )),
    }
}

/// What the new file of a made operation of `case` gives.
fn made(
    docx: &[u8],
    before_blocks: &[TextBlock],
    case: Case,
    edited: &Warned<Edited>,
    (fonts, options): (&FontDatabase, &Options),
    track_changes: bool,
) -> Made {
    let after = Document::open(&edited.value.docx, fonts, options).ok();
    let mut blocks_confirmed = edited.value.expected.as_ref().map(|expected| {
        after
            .as_ref()
            .is_some_and(|after| expected.compare(after.value.text_blocks()).is_ok())
    });
    if track_changes && let Some(ref after_doc) = after {
        // Verify AcceptAll preserves the exact accepted text blocks and RejectAll restores the
        // original accepted text blocks (on documents that started without pre-existing revisions).
        let target = options.configuration.target.unwrap_or_default();
        let accept_op = {
            let mut op = Operation::new(Verb::Accept);
            op.at = Some(At::AllRevisions);
            op
        };
        let accept_matches = edit::apply(
            &edited.value.docx,
            after_doc.value.text_blocks(),
            &[accept_op],
            target,
            &EditOptions::default(),
        )
        .ok()
        .and_then(|acc| Document::open(&acc.value.docx, fonts, options).ok())
        .is_some_and(|acc_doc| {
            block_texts(acc_doc.value.text_blocks()) == block_texts(after_doc.value.text_blocks())
        });
        let reject_matches = if before_blocks_clean(docx) {
            let reject_op = {
                let mut op = Operation::new(Verb::Reject);
                op.at = Some(At::AllRevisions);
                op
            };
            edit::apply(
                &edited.value.docx,
                after_doc.value.text_blocks(),
                &[reject_op],
                target,
                &EditOptions::default(),
            )
            .ok()
            .and_then(|rej| Document::open(&rej.value.docx, fonts, options).ok())
            .is_some_and(|rej_doc| {
                block_texts(rej_doc.value.text_blocks()) == block_texts(before_blocks)
            })
        } else {
            true
        };
        if !accept_matches || !reject_matches {
            blocks_confirmed = Some(false);
        }
    }
    Made {
        lays_out: after.is_some(),
        blocks_confirmed,
        other_parts_kept: other_parts_kept(case, docx, &edited.value.docx, track_changes),
        note_kept: edited
            .warnings
            .iter()
            .any(|(warning, _)| *warning == Warning::NoteKept),
    }
}

fn block_texts(blocks: &[TextBlock]) -> Vec<&str> {
    blocks
        .iter()
        .filter_map(|b| match &b.kind {
            TextBlockKind::Paragraph { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn before_blocks_clean(docx: &[u8]) -> bool {
    let Ok(pkg) = Package::open(docx, &Limits::default()) else {
        return false;
    };
    let Ok(main) = pkg.main_document() else {
        return false;
    };
    let Some(bytes) = pkg.part(&main) else {
        return false;
    };
    let Ok(s) = std::str::from_utf8(bytes) else {
        return false;
    };
    !s.contains(":ins") && !s.contains(":del") && !s.contains("PrChange") && !s.contains(":move")
}

/// Whether `after` opens with every part of `before`, by name, and with the bytes of each part
/// that the operation of `case` does not change, and holds no part but those and the parts that
/// it adds. Every case changes the main document part. A comment and a picture also change the
/// main part's relationships part (or add it, when the file had none), the content types part
/// and, for a comment, the part that the main part's comments relationship names; a comment
/// adds that part when the file had none, and a picture adds its image part. A comment and a
/// tracked change also change the people part, which names their author, or add it.
fn other_parts_kept(case: Case, before: &[u8], after: &[u8], track_changes: bool) -> bool {
    let limits = Limits::default();
    let (Ok(before), Ok(after)) = (
        Package::open(before, &limits),
        Package::open(after, &limits),
    ) else {
        return false;
    };
    let Ok(main) = before.main_document() else {
        return false;
    };
    let comment = matches!(case, Case::Comment | Case::CommentText);
    // The parts beside the comments part or the image part that the operation writes, by their
    // relationships: it adds each that the file lacks.
    let mut changed: Vec<String> = [
        ("/commentsExtended", comment),
        ("/settings", track_changes),
        ("/people", comment || track_changes),
    ]
    .into_iter()
    .filter(|&(_, writes)| writes)
    .filter_map(|(suffix, _)| related_part(&after, &main, suffix))
    .collect();
    let lacked = |name: &str| before.part(name).is_none();
    let mut added = changed.iter().filter(|name| lacked(name)).count();
    if case.adds_parts() {
        added += 1;
        changed.extend(related_part(&after, &main, "/comments"));
    }
    if added > 0 {
        let relationships = relationships_part(&main);
        added += usize::from(lacked(&relationships));
        changed.extend([relationships, CONTENT_TYPES_PART.to_owned()]);
    }
    changed.push(main);
    let is_changed = |name: &str| changed.iter().any(|part| part.eq_ignore_ascii_case(name));
    after.part_names().count() <= before.part_names().count() + added
        && before.part_names().all(|name| {
            after.part(name).is_some()
                && (is_changed(name) || before.part(name) == after.part(name))
        })
}

/// The name of the part that the relationship of `main` ending with `suffix` names, if any.
fn related_part(package: &Package, main: &str, suffix: &str) -> Option<String> {
    package
        .relationships(main)
        .ok()?
        .relationships
        .iter()
        .find(|relationship| !relationship.external && relationship.rel_type.ends_with(suffix))
        .map(|relationship| relationship.target.clone())
}

/// The paragraphs of the body outside tables, each with its style and text.
fn body_paragraphs(blocks: &[TextBlock]) -> impl Iterator<Item = (&TextBlock, Option<&str>, &str)> {
    blocks
        .iter()
        .filter(|block| block.address.steps().len() == 1)
        .filter_map(paragraph)
}

/// The block with its style and text, when it is a paragraph.
fn paragraph(block: &TextBlock) -> Option<(&TextBlock, Option<&str>, &str)> {
    match &block.kind {
        TextBlockKind::Paragraph { style, text } => Some((block, style.as_deref(), text)),
        _ => None,
    }
}

/// The address of the first paragraph of the body whose text is not empty.
fn first_text_paragraph(blocks: &[TextBlock]) -> Option<Address> {
    body_paragraphs(blocks)
        .find(|(_, _, text)| !text.is_empty())
        .map(|(block, _, _)| block.address.clone())
}

/// The paragraph and the word of [`Case::ReplaceText`].
fn replace_word(blocks: &[TextBlock]) -> Option<(&TextBlock, &str)> {
    blocks
        .iter()
        .filter_map(paragraph)
        .find_map(|(block, _, text)| once_word(text).map(|word| (block, word)))
}

/// The PNG file of [`Case::InlineAfter`], made once.
fn check_image() -> Option<&'static [u8]> {
    static FILE: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    FILE.get_or_init(|| {
        let (width, height) = IMAGE_PIXELS;
        let pixels = vec![IMAGE_GRAY; usize::try_from(u64::from(width) * u64::from(height)).ok()?];
        let mut file = Vec::new();
        PngEncoder::new(&mut file)
            .write_image(&pixels, width, height, ExtendedColorType::L8)
            .ok()?;
        Some(file)
    })
    .as_deref()
}

/// The first word of `text`, a run of letters and digits, of at least [`MIN_WORD_CHARS`]
/// characters that `text` holds only once and that no brace touches.
fn once_word(text: &str) -> Option<&str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= MIN_WORD_CHARS)
        .find(|word| {
            let mut found = text.match_indices(word);
            match (found.next(), found.next()) {
                (Some((start, _)), None) => {
                    !text[..start].ends_with('{') && !text[start + word.len()..].starts_with('}')
                }
                _ => false,
            }
        })
}

/// The kind of an operation's fault, for the counts: a short name, with the element's name for
/// a range of text that crosses an element, and the kind of the first error for a list that adds
/// errors of the package check.
fn fault_kind(fault: &EditFault) -> String {
    let kind = match fault {
        EditFault::Patch(fault) => return patch_kind(fault),
        EditFault::TooManyEdits { .. } => "too-many-edits",
        EditFault::Package(_) => "package",
        EditFault::Configuration(_) => "configuration",
        EditFault::XmlTooLarge { .. } => "xml-too-large",
        EditFault::FileTooLarge { .. } => "file-too-large",
        EditFault::Write(_) => "write",
        EditFault::Layout(_) => "layout",
        EditFault::AddsErrors(findings) => {
            let first = findings.first().map_or("", |finding| finding.kind.name());
            return format!("adds {first}");
        }
    };
    kind.to_owned()
}

/// The kind of a fault of the patch, as [`fault_kind`] names it.
fn patch_kind(fault: &PatchFault) -> String {
    let kind = match fault {
        PatchFault::Text(TextFault::CrossesElement { element }) => {
            return format!("match crosses {element}");
        }
        PatchFault::Text(TextFault::CrossesEdge { element }) => {
            return format!("match crosses the edge of {element}");
        }
        PatchFault::Shape(_) => "shape",
        PatchFault::MainPart(_) => "main-part",
        PatchFault::NoSuchPart(_) => "no-such-part",
        PatchFault::WholePart(WholePartFault::Exists(_)) => "part-exists",
        PatchFault::PartNotXml(_) => "part-not-xml",
        PatchFault::PartNotUtf8(_) => "part-not-utf8",
        PatchFault::UndeclaredPathPrefix(_) => "undeclared-path-prefix",
        PatchFault::NoRoot(_) => "no-root",
        PatchFault::RootElement => "root-element",
        PatchFault::NoMatch { .. } => "no-match",
        PatchFault::Ambiguous { .. } => "ambiguous",
        PatchFault::AddressOutsideMain => "address-outside-main",
        PatchFault::NoBlock(_) => "no-block",
        PatchFault::OutsideBody(_) => "outside-body",
        PatchFault::WrongKind { .. } => "wrong-kind",
        PatchFault::BlockWithoutElement(_) => "block-without-element",
        PatchFault::NoPrefix => "no-prefix",
        PatchFault::ExpectNotXml(_) => "expect-not-xml",
        PatchFault::ExpectNotOneElement => "expect-not-one-element",
        PatchFault::ExpectDiffers => "expect-differs",
        PatchFault::XmlNotValid(_) => "xml-not-valid",
        PatchFault::Overlap { .. } => "overlap",
        PatchFault::PartBroken(_) => "part-broken",
        PatchFault::Text(TextFault::Empty) => "empty-text",
        PatchFault::Text(TextFault::NotFound) => "text-not-found",
        PatchFault::Text(TextFault::NotFoundOutsideEquations) => "text-not-found-outside-equations",
        PatchFault::Text(TextFault::Ambiguous { .. }) => "text-ambiguous",
        PatchFault::BadCharacter(_) => "bad-character",
        PatchFault::NewXml(_) => "new-xml",
        PatchFault::EmptyAuthor => "empty-author",
        PatchFault::InvalidDate(_) => "invalid-date",
        PatchFault::EmptyDescr => "empty-descr",
        PatchFault::ImageSize => "image-size",
        PatchFault::NoFreeId(_) => "no-free-id",
        PatchFault::Part { .. } => "part",
        _ => "other",
    };
    kind.to_owned()
}

#[cfg(test)]
mod tests;
