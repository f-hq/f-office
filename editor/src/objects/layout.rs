//! What the Layout dialog and Save as Picture read of the selected object.

use f_office_units::{Edges, Length};

use super::{frame_of, length};
use crate::contract::{ObjectPlace, ObjectPosition, ObjectProperties, SavedPicture, WrapSides};
use crate::view::EditorView;

/// What the Layout dialog shows of an object first.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectLayout {
    /// What its markup says of it.
    pub properties: ObjectProperties,
    /// Its position; none in line with the text, and for a place that counts in parts of a page.
    pub position: Option<ObjectPosition>,
    /// The sides on which text runs, and its distances from the text.
    pub sides: WrapSides,
    /// The distance of the text from each edge.
    pub distances: Edges<Length>,
    /// Whether the ratio of its width and its height stays.
    pub keeps_aspect: bool,
    /// The size of its picture at its own resolution.
    pub own_size: Option<(Length, Length)>,
    /// Its place from the left edge and the top of its page.
    pub on_page: (Length, Length),
    /// Its place from the column and the top of the paragraph that holds it; none where the
    /// pages show no text beside it.
    pub with_text: Option<(Length, Length)>,
}

impl EditorView {
    /// What the Layout dialog shows of the selected object first.
    #[must_use]
    pub fn object_layout(&self) -> Option<ObjectLayout> {
        let (page, object) = self.selected_object()?;
        let source = self.doc.source();
        let (sides, distances) = source.text_wrapping(object.node).unwrap_or((
            WrapSides::Both,
            Edges {
                left: Length::ZERO,
                top: Length::ZERO,
                right: Length::ZERO,
                bottom: Length::ZERO,
            },
        ));
        let corner = frame_of(&object).upright();
        let with_text = match self.floating_place(page, frame_of(&object), true) {
            Some(ObjectPlace::WithText { left, top, .. }) => Some((left, top)),
            _ => None,
        };
        Some(ObjectLayout {
            position: source.object_position(object.node),
            sides,
            distances,
            keeps_aspect: source.keeps_aspect(object.node),
            own_size: self.doc.session().picture_size(object.node),
            on_page: (length(corner.left), length(corner.top)),
            with_text,
            properties: object.properties,
        })
    }

    /// The file of the selected picture, as the document holds it.
    #[must_use]
    pub fn selected_picture(&self) -> Option<SavedPicture> {
        let (_, object) = self.selected_object()?;
        self.doc.source().saved_picture(object.node)
    }
}
