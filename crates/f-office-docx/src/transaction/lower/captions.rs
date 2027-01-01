//! Captions: a paragraph of the style of captions with a label, a number from a field of its
//! sequence (`SEQ`), and a text, above or below a paragraph or a table, or in a text box beside a
//! floating drawing. The later numbers of the sequence follow a new caption, as in Word.

use f_office_xml::{NodeKey, XmlPart, escaped};

use super::super::markup::{
    check_no_paragraph_break, check_unlocked, elements_within, index_in_parent, w_name,
};
use super::super::object_layout::{CaptionPlace, NewCaption};
use super::super::objects::{ObjectPlace, child, extent};
use super::super::stories::{box_contents, story_of};
use super::super::{
    BlockChange, BuiltInStyle, Edit, EditPosition, EditRange, ParagraphProperty, Refusal, StoryKey,
};
use super::order::w_prefix;
use super::shapes::{Frame, FrameContent, FrameName, Standing};
use super::{Work, first_key, piece_of};
use crate::body::alternate_branch;
use crate::configuration::NumberSeparators;
use crate::fields_eval::{SeqTracker, parse_seq_field};
use crate::ns::{MC, W, WP};
use crate::text_source::Affinity;

/// The height of the text box of a caption in EMU, which grows with its text.
const BOX_HEIGHT: i64 = 228_600;

/// The look of the text box of a caption, as Word gives it: white, without an outline.
const BOX_LOOK: &str =
    r#"<a:solidFill><a:prstClr val="white"/></a:solidFill><a:ln><a:noFill/></a:ln>"#;

/// The properties of the text of that box, which has no margins and grows with its text.
const BOX_BODY: &str = concat!(
    r#"<wps:bodyPr rot="0" spcFirstLastPara="0" vertOverflow="overflow" horzOverflow="overflow" vert="horz" wrap="square""#,
    r#" lIns="0" tIns="0" rIns="0" bIns="0" numCol="1" spcCol="0" rtlCol="0" fromWordArt="0""#,
    r#" anchor="t" anchorCtr="0" forceAA="0" compatLnSpc="1"><a:prstTxWarp prst="textNoShape"><a:avLst/></a:prstTxWarp><a:spAutoFit/></wps:bodyPr>"#,
);

/// A field of a sequence in the text of a story.
struct SequenceField {
    paragraph: NodeKey,
    instruction: String,
    /// The text nodes of its result.
    result: Vec<NodeKey>,
}

/// Where a walk of the text stands in the fields around it.
#[derive(Default)]
struct OpenField {
    instruction: String,
    result: Vec<NodeKey>,
    separated: bool,
}

/// The fields of sequences of `part` in the order of its text, each from the branch of alternate
/// content that is shown, without those that a tracked change deleted.
fn sequence_fields(part: &XmlPart) -> Vec<SequenceField> {
    let mut found = Vec::new();
    let mut open: Vec<OpenField> = Vec::new();
    let mut paragraph = None;
    let mut stack: Vec<NodeKey> = part.root_element().ok().into_iter().collect();
    while let Some(node) = stack.pop() {
        if part.is(node, MC, "AlternateContent") {
            stack.extend(alternate_branch(part, node));
            continue;
        }
        if ["del", "moveFrom"]
            .iter()
            .any(|local| part.is(node, W, local))
        {
            continue;
        }
        if part.is(node, W, "p") {
            paragraph = Some(node);
        }
        let inner = |node: NodeKey| {
            part.children(node)
                .filter(|child| part.text(*child).is_some())
        };
        if part.is(node, W, "fldChar") {
            match part.attribute(node, Some(W), "fldCharType") {
                Some("begin") => open.push(OpenField::default()),
                Some("separate") => {
                    if let Some(field) = open.last_mut() {
                        field.separated = true;
                    }
                }
                Some("end") => {
                    let ended = open.pop().zip(paragraph);
                    found.extend(ended.and_then(|(field, paragraph)| sequence(paragraph, field)));
                }
                _ => {}
            }
        } else if part.is(node, W, "instrText") {
            if let Some(field) = open.last_mut() {
                (field.instruction).extend(inner(node).filter_map(|text| part.text(text)));
            }
        } else if part.is(node, W, "fldSimple") {
            let instruction = part.attribute(node, Some(W), "instr").unwrap_or_default();
            let texts = elements_within(part, node).filter(|inner| part.is(*inner, W, "t"));
            let field = OpenField {
                instruction: instruction.to_owned(),
                result: texts.flat_map(inner).collect(),
                separated: true,
            };
            found.extend(paragraph.and_then(|paragraph| sequence(paragraph, field)));
            continue;
        } else if part.is(node, W, "t") {
            if let Some(field) = open.last_mut().filter(|field| field.separated) {
                field.result.extend(inner(node));
            }
        }
        let from = stack.len();
        stack.extend(
            part.children(node)
                .filter(|child| part.name(*child).is_some()),
        );
        if let Some(added) = stack.get_mut(from..) {
            added.reverse();
        }
    }
    found
}

/// The field `field` of `paragraph` when it is one of a sequence.
fn sequence(paragraph: NodeKey, field: OpenField) -> Option<SequenceField> {
    parse_seq_field(&field.instruction)?;
    Some(SequenceField {
        paragraph,
        instruction: field.instruction,
        result: field.result,
    })
}

impl NewCaption {
    /// The name of the sequence of the label, which holds no space: Word writes a line in its
    /// place. None for a label that no field can name.
    fn sequence(&self) -> Option<String> {
        let label = self.label.trim();
        let names = |ch: char| !ch.is_control() && !matches!(ch, '"' | '\\');
        (!label.is_empty() && label.chars().all(names)).then(|| label.replace(' ', "_"))
    }
}

impl Work<'_> {
    /// Inserts the caption `caption`, and gives the caret after its text.
    pub(super) fn insert_caption(&mut self, caption: &NewCaption) -> Result<EditRange, Refusal> {
        let sequence = caption.sequence().ok_or(Refusal::InvalidValue)?;
        check_no_paragraph_break(&caption.text)?;
        let style = self.style_id(BuiltInStyle::Caption)?;
        let text = |w: &str, keeps: bool| caption_markup(w, (&style, keeps), &sequence, caption);
        let paragraph = match caption.place {
            CaptionPlace::Above(block) => self.caption_paragraph(block, 0, &|w| text(w, true))?,
            CaptionPlace::Below(block) => {
                // The figure stays on the page of its caption.
                if self.part.is(block, W, "p") {
                    let start = EditPosition::new(block, 0, Affinity::After);
                    self.format(&Edit::SetParagraphProperties {
                        range: EditRange::caret(start),
                        properties: vec![ParagraphProperty::KeepNext(Some(true))],
                    })?;
                }
                self.caption_paragraph(block, 1, &|w| text(w, false))?
            }
            CaptionPlace::Beside { object, at } => {
                self.caption_box((object, at), &|w| text(w, false))?
            }
        };
        self.number_sequence(&sequence, paragraph)?;
        let end = self.text_map(paragraph)?.text().len();
        let caret = EditPosition::new(paragraph, end, Affinity::Before);
        Ok(EditRange::caret(caret))
    }

    /// Puts the paragraph that `markup` gives for a prefix before the block `block`, or `after` it,
    /// as an insertion while the edits are tracked.
    fn caption_paragraph(
        &mut self,
        block: NodeKey,
        after: usize,
        markup: &dyn Fn(&str) -> String,
    ) -> Result<NodeKey, Refusal> {
        if !self.part.is(block, W, "p") && !self.part.is(block, W, "tbl") {
            return Err(Refusal::NoSuchElement);
        }
        match story_of(&self.part, block) {
            None | Some(StoryKey::Body | StoryKey::Header(_) | StoryKey::Footer(_)) => {}
            Some(_) => return Err(Refusal::NotInStory),
        }
        check_unlocked(&self.part, block)?;
        let parent = self.part.parent(block).ok_or(Refusal::NoSuchElement)?;
        let at = index_in_parent(&self.part, block).ok_or(Refusal::NoSuchElement)? + after;
        let w = w_prefix(&w_name(&self.part, parent, "p")?)?;
        let keys = self.part.replace_children(parent, at..at, &markup(&w))?;
        let paragraph = first_key(&keys)?;
        if self.tracks() {
            self.mark_inserted(paragraph)?;
            let runs: Vec<NodeKey> = (self.part.children(paragraph))
                .filter(|node| self.part.is(*node, W, "r"))
                .collect();
            let mark = self.own_mark()?;
            self.mark_stretch(&runs, Some(&mark), None)?;
        }
        self.changes
            .record(BlockChange::Inserted { node: paragraph });
        Ok(paragraph)
    }

    /// Puts a text box as wide as the drawing `object`, with the wrap of it, at `at`, whose text is
    /// the paragraph that `markup` gives for a prefix.
    fn caption_box(
        &mut self,
        (object, at): (NodeKey, ObjectPlace),
        markup: &dyn Fn(&str) -> String,
    ) -> Result<NodeKey, Refusal> {
        let parts = self.object_parts(object)?;
        if !parts.anchored || matches!(at, ObjectPlace::InText(_)) {
            return Err(Refusal::InvalidValue);
        }
        let holder = self.holder_of(at)?;
        let width = extent(&self.part, parts.holder).0.max(1);
        let content = w_name(&self.part, holder, "txbxContent")?;
        let w = w_prefix(&content)?;
        let shape = format!(
            concat!(
                r#"<wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{width}" cy="{height}"/></a:xfrm>"#,
                r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>{look}</wps:spPr>"#,
                r#"<wps:txbx><{content}>{text}</{content}></wps:txbx>{body}</wps:wsp>"#
            ),
            width = width,
            height = BOX_HEIGHT,
            look = BOX_LOOK,
            content = content,
            text = markup(&w),
            body = BOX_BODY,
        );
        let frame = Frame {
            content: FrameContent::Shape,
            name: FrameName::Numbered("Text Box"),
            alt: "",
            size: (width, BOX_HEIGHT),
        };
        let made = self.insert_drawing(at, (&frame, &shape), Standing::New)?;
        let anchor = child(&self.part, made, (WP, "anchor")).ok_or(Refusal::NoSuchElement)?;
        self.take_flow(parts.holder, anchor)?;
        let content = box_contents(&self.part, made).first().copied();
        content
            .and_then(|content| self.part.children(content).next())
            .ok_or(Refusal::NoSuchParagraph)
    }

    /// Gives the field of the new caption `new` its number in the sequence `sequence`, and the later
    /// ones theirs. While the edits are tracked the other captions keep their numbers until their
    /// fields are updated. Numbers that start again at a heading stay as they are.
    fn number_sequence(&mut self, sequence: &str, new: NodeKey) -> Result<(), Refusal> {
        let fields = sequence_fields(&self.part);
        let mut tracker = SeqTracker::new();
        let separators = NumberSeparators::default();
        for field in fields {
            let Some(read) = parse_seq_field(&field.instruction) else {
                continue;
            };
            if !read.identifier.eq_ignore_ascii_case(sequence) {
                continue;
            }
            let Some(number) = tracker.evaluate(&field.instruction, separators) else {
                continue;
            };
            let follows = !self.tracks() && read.reset_heading_level.is_none();
            if field.paragraph == new || follows {
                self.show_result(&field, &number)?;
            }
        }
        Ok(())
    }

    /// Shows `text` as the result of the field `field`, in the run of the result that it had.
    fn show_result(&mut self, field: &SequenceField, text: &str) -> Result<(), Refusal> {
        let held: String = (field.result.iter())
            .filter_map(|node| self.part.text(*node))
            .collect();
        if held == text || check_unlocked(&self.part, field.paragraph).is_err() {
            return Ok(());
        }
        for (index, node) in field.result.iter().enumerate() {
            let text = if index == 0 { text } else { "" };
            let length = self.part.text(*node).map_or(0, |held| held.len());
            let map = self.text_map(field.paragraph);
            let place = map.as_ref().ok().and_then(|map| {
                let (_, piece) = piece_of(map, *node).ok()?;
                Some(piece.start..piece.end())
            });
            self.part.replace_text(*node, 0..length, text)?;
            if let Some(place) = place {
                self.text_changed(field.paragraph, place, text.len());
            }
        }
        Ok(())
    }
}

/// The paragraph of `caption` with the style `style`, on the page of the next one when `keeps`,
/// whose elements have the prefix `w`. The number is that of the first caption of its sequence.
fn caption_markup(
    w: &str,
    (style, keeps): (&str, bool),
    sequence: &str,
    caption: &NewCaption,
) -> String {
    let run = |text: &str| {
        if text.is_empty() {
            String::new()
        } else {
            let text = escaped(text);
            format!(r#"<{w}r><{w}t xml:space="preserve">{text}</{w}t></{w}r>"#)
        }
    };
    let mark = |kind: &str| format!(r#"<{w}r><{w}fldChar {w}fldCharType="{kind}"/></{w}r>"#);
    format!(
        concat!(
            r#"<{w}p><{w}pPr><{w}pStyle {w}val="{style}"/>{keeps}</{w}pPr>{label}{begin}"#,
            r#"<{w}r><{w}instrText xml:space="preserve"> SEQ {sequence} \* ARABIC </{w}instrText></{w}r>{separate}"#,
            r#"<{w}r><{w}rPr><{w}noProof/></{w}rPr><{w}t>1</{w}t></{w}r>{end}{text}</{w}p>"#
        ),
        w = w,
        style = escaped(style),
        keeps = if keeps {
            format!("<{w}keepNext/>")
        } else {
            String::new()
        },
        label = run(&format!("{} ", caption.label.trim())),
        begin = mark("begin"),
        sequence = escaped(sequence),
        separate = mark("separate"),
        end = mark("end"),
        text = run(&caption.text),
    )
}
