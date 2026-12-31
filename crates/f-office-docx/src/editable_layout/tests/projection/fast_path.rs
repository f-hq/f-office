//! Tests of the paragraphs that an edit lays out alone in place: one that starts its page with a
//! page break before it, one whose text a footer shows, and one with form fields.

use super::*;
use crate::testing::WordParts;

const STYLES: &str = concat!(
    r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/>"#,
    r#"<w:rPr><w:rFonts w:ascii="Carlito" w:hAnsi="Carlito"/><w:sz w:val="22"/></w:rPr></w:style>"#,
);

/// A document of `body` in the compatibility mode `mode`.
fn docx_in_mode(body: &str, mode: u8) -> Vec<u8> {
    let settings = format!(
        concat!(
            r#"<w:compat><w:compatSetting w:name="compatibilityMode" "#,
            r#"w:uri="http://schemas.microsoft.com/office/word" w:val="{}"/></w:compat>"#,
        ),
        mode
    );
    crate::testing::docx(body)
        .word_part("rStyles", "styles", "styles.xml", "styles", STYLES)
        .word_part(
            "rSettings",
            "settings",
            "settings.xml",
            "settings",
            &settings,
        )
        .zip()
        .unwrap()
}

/// Types a letter at the start of the paragraph `index` of the document `bytes`, takes it back
/// and makes the first letters bold, and checks after each edit that it laid out the paragraph
/// in place and that the pages are those of a layout from scratch.
fn check_edits_in_place(bytes: &[u8], index: usize, what: &str) {
    let fonts = test_fonts();
    let art = ArtPictures::default();
    let fonts = (&fonts, &art);
    let mut engine =
        EditableLayoutEngine::open_bytes(bytes, Options::default(), fonts, None).unwrap();
    let (key, _) = paragraph_of(&mut engine, index);
    let backspace = Edit::ReplaceText {
        range: EditRange::new(at(key, 0), at(key, 1)),
        text: String::new(),
    };
    for step in [typed_at_start(key), backspace, first_word_bold(key, 4)] {
        let update = edit(&mut engine, &[step], fonts);
        assert_eq!(update.fast_path_bailout, None, "{what}: {update:?}");
        assert!(update.fast_path, "{what}: {update:?}");
        check_fresh_written(&mut engine, fonts, bytes);
    }
}

/// A paragraph with a page break before it lays out in place, with and without space before, in
/// the modes that drop and that keep that space at the page's top: at the document's start,
/// where the break starts no page, and after a paragraph with and without space after.
#[test]
fn a_paragraph_that_starts_its_page_lays_out_in_place() {
    let paragraph = |properties: &str, text: &str| {
        format!("<w:p><w:pPr>{properties}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>")
    };
    for mode in [12, 14, 15] {
        for before in [0, 120, 480] {
            let heading = paragraph(
                &format!(r#"<w:pageBreakBefore/><w:spacing w:before="{before}" w:after="120"/>"#),
                "Heading",
            );
            let end = paragraph("", "The text under the heading.");
            let first = format!("{heading}{end}");
            check_edits_in_place(
                &docx_in_mode(&first, mode),
                0,
                &format!("mode {mode}, {before} twips before, at the start"),
            );
            for after in [0, 200] {
                let lead = paragraph(&format!(r#"<w:spacing w:after="{after}"/>"#), "Lead.");
                check_edits_in_place(
                    &docx_in_mode(&format!("{lead}{heading}{end}"), mode),
                    1,
                    &format!("mode {mode}, {before} twips before after {after} twips"),
                );
            }
        }
    }
}

/// Bold on a heading whose text the footers show changes none of that text and lays the heading
/// out in place; a letter typed in it changes what the footers show and leaves the fast path.
#[test]
fn a_heading_that_the_footers_show_lays_out_in_place_when_its_text_stays() {
    let heading =
        r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Chapter</w:t></w:r></w:p>"#;
    let body = format!("{}{heading}{}", paragraphs_body(2), paragraphs_body(2));
    let bytes = docx_with_footer_field(&body, r#"STYLEREF "Heading 1""#);
    let fonts = test_fonts();
    let art = ArtPictures::default();
    let fonts = (&fonts, &art);
    let mut engine =
        EditableLayoutEngine::open_bytes(&bytes, Options::default(), fonts, None).unwrap();
    let (key, _) = paragraph_of(&mut engine, 2);
    let update = edit(&mut engine, &[first_word_bold(key, 4)], fonts);
    assert!(update.fast_path, "{update:?}");
    check_fresh_written(&mut engine, fonts, &bytes);
    let update = edit(&mut engine, &[typed_at_start(key)], fonts);
    assert_eq!(
        update.fast_path_bailout,
        Some(FastPathBailout::StoryText),
        "{update:?}"
    );
    check_fresh_written(&mut engine, fonts, &bytes);
}

/// A paragraph with a check box, a text field and a drop-down list of a form lays out in place.
#[test]
fn a_paragraph_with_form_fields_lays_out_in_place() {
    let field = |data: &str, code: &str, result: &str| {
        format!(
            concat!(
                r#"<w:r><w:fldChar w:fldCharType="begin"><w:ffData><w:name w:val="f"/><w:enabled/>"#,
                r#"<w:calcOnExit w:val="0"/>{}</w:ffData></w:fldChar></w:r>"#,
                r#"<w:r><w:instrText xml:space="preserve"> {} </w:instrText></w:r>"#,
                r#"<w:r><w:fldChar w:fldCharType="separate"/></w:r>{}"#,
                r#"<w:r><w:fldChar w:fldCharType="end"/></w:r>"#,
            ),
            data, code, result
        )
    };
    let check_box = field(
        r#"<w:checkBox><w:sizeAuto/><w:default w:val="1"/></w:checkBox>"#,
        "FORMCHECKBOX",
        "",
    );
    let text = field("<w:textInput/>", "FORMTEXT", "<w:r><w:t>value</w:t></w:r>");
    let list = field(
        r#"<w:ddList><w:listEntry w:val="One"/><w:listEntry w:val="Two"/></w:ddList>"#,
        "FORMDROPDOWN",
        "",
    );
    for (what, fields) in [
        ("check box", &check_box),
        ("text field", &text),
        ("drop-down list", &list),
        ("all", &format!("{check_box}{text}{list}")),
    ] {
        let body = format!(
            r#"<w:p><w:r><w:t xml:space="preserve">Form </w:t></w:r>{fields}<w:r><w:t> end</w:t></w:r></w:p>{}"#,
            paragraphs_body(2)
        );
        check_edits_in_place(&docx_in_mode(&body, 15), 0, what);
    }
}
