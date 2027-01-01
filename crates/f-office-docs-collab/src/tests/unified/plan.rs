//! The random edits of a unified session, each made again from its seed on another copy of the
//! same document.

use f_office::transaction::{
    Affinity, BreakKind, BuiltInStyle, Edit, EditPosition, EditRange, FirstLine, ParagraphProperty,
    RunProperty, SourceDocument,
};
use f_office::{Alignment, Underline};

use super::super::moves::moving;
use super::super::random::{
    Seeded, definition_edits, object_edit, place, random_edit, review_edit, span,
};

/// The kind of an edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// Text, paragraphs, tables, links and formatting.
    Any,
    /// Text typed, put in the place of other text or taken away.
    Text,
    /// The formatting of characters, of paragraph marks and of paragraphs.
    Format,
    /// The styles, the lists and Word's switch of Track Changes.
    Definitions,
    /// Comments, replies, and reviews of a range or of a person.
    Review,
    /// The review of one listed change.
    Card,
    /// Text moved to another place of its story.
    Move,
    /// Pictures and shapes, which a commenter never changes.
    Object,
}

/// An edit that its kind and its seed give on each copy of one document.
#[derive(Clone, Copy, Debug)]
pub(super) struct Plan {
    pub(super) kind: Kind,
    pub(super) seed: u64,
}

impl Plan {
    /// A random plan.
    pub(super) fn random(seeded: &mut Seeded) -> Self {
        let kind = match seeded.below(100) {
            0..20 => Kind::Any,
            20..38 => Kind::Text,
            38..45 => Kind::Move,
            45..68 => Kind::Format,
            68..73 => Kind::Definitions,
            73..88 => Kind::Review,
            _ => Kind::Card,
        };
        let seed = seeded.next();
        Self { kind, seed }
    }

    /// A random plan of a document with pictures.
    pub(super) fn with_pictures(seeded: &mut Seeded) -> Self {
        if seeded.chance(70) {
            return Self::random(seeded);
        }
        let (kind, seed) = (Kind::Object, seeded.next());
        Self { kind, seed }
    }

    /// A random plan of what a commenter may do anywhere: text or formatting.
    pub(super) fn suggestion(seeded: &mut Seeded) -> Self {
        let kind = [Kind::Text, Kind::Format, Kind::Move][seeded.below(3)];
        let seed = seeded.next();
        Self { kind, seed }
    }

    /// Its edits of `source`, whose person has the name `name`; none where it has no place.
    pub(super) fn edits(self, source: &SourceDocument, name: &str) -> Vec<Edit> {
        let seeded = &mut Seeded(self.seed);
        match self.kind {
            Kind::Any => random_edit(seeded, source).into_iter().collect(),
            Kind::Text => vec![text_edit(seeded, source)],
            Kind::Format => vec![format_edit(seeded, source)],
            Kind::Definitions => definition_edits(seeded, source),
            Kind::Review => review_edit(seeded, source).into_iter().collect(),
            Kind::Card => card_edit(seeded, source, name).into_iter().collect(),
            Kind::Move => move_edits(seeded, source).unwrap_or_default(),
            Kind::Object => object_edit(seeded, source).into_iter().collect(),
        }
    }
}

/// An edit of the text of one paragraph.
fn text_edit(seeded: &mut Seeded, source: &SourceDocument) -> Edit {
    const TEXTS: [&str; 8] = ["a", "ab ", "third", "\u{e9}Q", "9", "\t", "x\ny", "first "];
    let (paragraph, text, at) = place(seeded, source);
    let caret = super::super::random::byte(&text, at);
    let on = EditPosition::typing(paragraph, caret);
    let new = TEXTS[seeded.below(TEXTS.len())].to_owned();
    match seeded.below(10) {
        0..4 => Edit::ReplaceText {
            range: EditRange::caret(on),
            text: new,
        },
        4..6 => Edit::ReplaceText {
            range: span(seeded, source),
            text: String::new(),
        },
        6..8 => Edit::ReplaceText {
            range: span(seeded, source),
            text: new,
        },
        8 => Edit::SplitParagraph { at: on },
        _ => Edit::InsertBreak {
            at: on,
            kind: BreakKind::Line,
        },
    }
}

/// The edits that move text to another place, in the same story for most.
fn move_edits(seeded: &mut Seeded, source: &SourceDocument) -> Option<Vec<Edit>> {
    let taken = span(seeded, source);
    let (paragraph, text, at) = place(seeded, source);
    let at = EditPosition::typing(paragraph, super::super::random::byte(&text, at));
    let is_empty =
        (taken.start.paragraph, taken.start.offset) == (taken.end.paragraph, taken.end.offset);
    let within = source.order(taken.start, at).is_le() && source.order(at, taken.end).is_le();
    if is_empty || within || source.copy(taken).is_err() {
        return None;
    }
    Some(moving(source, taken, at))
}

/// An edit of the formatting.
fn format_edit(seeded: &mut Seeded, source: &SourceDocument) -> Edit {
    let (paragraph, _, _) = place(seeded, source);
    let caret = EditRange::caret(EditPosition::new(paragraph, 0, Affinity::After));
    let range = span(seeded, source);
    let run = |seeded: &mut Seeded| match seeded.below(9) {
        0 => RunProperty::Bold(Some(true)),
        1 => RunProperty::Bold(None),
        2 => RunProperty::Italic(Some(seeded.chance(70))),
        3 => RunProperty::Underline(Some(Underline::Single)),
        4 => RunProperty::Underline(None),
        5 => RunProperty::Color(Some("00B050".to_owned())),
        6 => RunProperty::Size(Some([20, 28][seeded.below(2)])),
        7 => RunProperty::Strike(Some(true)),
        _ => RunProperty::Shading(Some("FFFF00".to_owned())),
    };
    let whole = |seeded: &mut Seeded| match seeded.below(9) {
        0 => ParagraphProperty::Alignment(Some(Alignment::Center)),
        1 => ParagraphProperty::Alignment(None),
        2 => ParagraphProperty::SpaceBefore(Some(240)),
        3 => ParagraphProperty::SpaceAfter(None),
        4 => ParagraphProperty::IndentStart(Some(720)),
        5 => ParagraphProperty::FirstLine(Some(FirstLine::Indent(360))),
        6 => ParagraphProperty::KeepNext(Some(true)),
        7 => ParagraphProperty::PageBreakBefore(Some(seeded.chance(50))),
        _ => ParagraphProperty::Style(BuiltInStyle::Heading(1).id()),
    };
    match seeded.below(12) {
        0..5 => Edit::SetRunProperties {
            range,
            properties: (0..=seeded.below(2)).map(|_| run(seeded)).collect(),
        },
        5..8 => Edit::SetParagraphProperties {
            range: caret,
            properties: (0..=seeded.below(2)).map(|_| whole(seeded)).collect(),
        },
        8 => Edit::SetMarkProperties {
            paragraph,
            properties: vec![run(seeded)],
        },
        9 => Edit::ClearRunProperties { range },
        10 => Edit::ClearParagraphProperties { range: caret },
        _ => Edit::CopyFormatting {
            from: caret.start,
            to: range,
            paragraphs: seeded.chance(50),
        },
    }
}

/// The acceptance or the rejection of one listed change, as its card makes it, mostly of one
/// that carries the name `name`.
fn card_edit(seeded: &mut Seeded, source: &SourceDocument, name: &str) -> Option<Edit> {
    let mut changes = source.tracked_changes();
    if seeded.chance(60) {
        changes.retain(|change| change.author == name);
    }
    let change = changes.get(seeded.below(changes.len().max(1)))?;
    let (range, scope) = (change.shown, Some(change.kind.scope()));
    Some(if seeded.chance(40) {
        Edit::AcceptRevisions { range, scope }
    } else {
        Edit::RejectRevisions { range, scope }
    })
}
