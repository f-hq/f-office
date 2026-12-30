//! Characterization tests of the parts that the redline writes itself, beside the edits that it
//! plans: every part of the original that the redline changes, frozen as it writes it now, for
//! each pass that writes a part of its own. The passes are the cut of the content controls that
//! only the original holds, the import of the relationships of inserted content, the new
//! numbers of colliding bookmarks, the hyperlinks that a change touches as hyperlink fields,
//! and the markup of a copied element with the namespaces that it declares; the comment tests
//! freeze the anchors of the comments. They freeze the output, which no rendering of Word
//! checked, so that a writer that takes their place writes the same. The frozen listing stands
//! in `writes_frozen_parts.txt` beside this file, as `frozen_listing` writes it.

use f_office_docx::testing::{changed_parts, frozen_listing};

use super::super::redline;
use super::{
    STRICT_PARAGRAPH, bookmarked, inserted_relationships, linked_document, make_docx, p, party,
};
use crate::edit::{EditLimits, TrackChanges};

/// The parts of `original` that its redline with `revised` by the author `Reviewer` changes.
fn redlined_parts(original: &[u8], revised: &[u8]) -> String {
    let track = TrackChanges::new("Reviewer".to_owned());
    let edited = redline(original, revised, &track, EditLimits::default())
        .unwrap()
        .value
        .docx;
    changed_parts(original, &edited).unwrap()
}

/// Each redline that runs a pass that writes a part itself: what it holds, the original and
/// the revised document.
fn redlines() -> Vec<(&'static str, Vec<u8>, Vec<u8>)> {
    let end = p("See you there.");
    let monday = p("We meet on Monday.");
    let (imported, importing) = inserted_relationships();
    vec![
        (
            "a content control that only the original holds",
            make_docx(&format!("{}{end}", party("Acme", " Ltd.", true))),
            make_docx(&format!("{}{end}", party("Acme", " Ltd.", false))),
        ),
        (
            "a change across the edge of a content control that only the original holds",
            make_docx(&format!("{}{end}", party("Acme Ltd", ".", true))),
            make_docx(&format!("{}{end}", party("Beta Inc", ".", false))),
        ),
        (
            "inserted content with relationships of other IDs",
            imported,
            importing,
        ),
        (
            "a replaced paragraph in a bookmark",
            bookmarked("anchor"),
            bookmarked("column"),
        ),
        (
            "a change of the text of a hyperlink",
            linked_document("guide"),
            linked_document("short guide"),
        ),
        (
            "an added paragraph that declares a Strict namespace",
            make_docx(&format!("{monday}{end}")),
            make_docx(&format!("{monday}{STRICT_PARAGRAPH}{end}")),
        ),
        (
            "a removed paragraph that declares a Strict namespace",
            make_docx(&format!("{monday}{STRICT_PARAGRAPH}{end}")),
            make_docx(&format!("{monday}{end}")),
        ),
    ]
}

#[test]
fn the_redline_writes_the_frozen_parts_of_each_pass_that_writes_a_part_itself() {
    let found: Vec<(&str, String)> = redlines()
        .into_iter()
        .map(|(name, original, revised)| (name, redlined_parts(&original, &revised)))
        .collect();
    // The people part ends its XML declaration with CR LF, which the listing holds as LF.
    let listing = frozen_listing(&found).replace("\r\n", "\n");
    assert!(
        listing.trim() == include_str!("writes_frozen_parts.txt").trim(),
        "{listing}"
    );
}
