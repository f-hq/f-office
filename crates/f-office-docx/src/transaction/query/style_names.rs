//! The names of styles as Word's style box shows them. The styles part writes the names of some
//! of Word's built-in styles in lower case, such as `header`, and Word shows them with capitals.

/// The names that Word shows with other words than the styles part writes.
const RENAMED: [(&str, &str); 6] = [
    ("annotation text", "Comment Text"),
    ("annotation reference", "Comment Reference"),
    ("annotation subject", "Comment Subject"),
    ("macro", "Macro Text"),
    ("table of authorities", "Table of Authorities"),
    ("table of figures", "Table of Figures"),
];

/// The names of built-in styles that the styles part writes in lower case.
const CAPITALIZED: [&str; 13] = [
    "header",
    "footer",
    "caption",
    "index heading",
    "footnote text",
    "footnote reference",
    "endnote text",
    "endnote reference",
    "envelope address",
    "envelope return",
    "page number",
    "line number",
    "toa heading",
];

/// The built-in styles of nine levels, whose names end in the level.
const LEVELED: [&str; 3] = ["heading", "toc", "index"];

/// The name that Word shows for the style whose name the styles part writes as `written`.
pub(super) fn shown_style_name(written: &str) -> String {
    if let Some((_, shown)) = RENAMED.iter().find(|(name, _)| *name == written) {
        return (*shown).to_owned();
    }
    let leveled = written.rsplit_once(' ').is_some_and(|(name, level)| {
        LEVELED.contains(&name) && matches!(level.as_bytes(), [b'1'..=b'9'])
    });
    if leveled || CAPITALIZED.contains(&written) {
        let words: Vec<String> = written.split(' ').map(capitalized).collect();
        return words.join(" ");
    }
    written.to_owned()
}

/// `word` with its first letter as a capital, and an abbreviation with all of them.
fn capitalized(word: &str) -> String {
    if matches!(word, "toc" | "toa") {
        return word.to_ascii_uppercase();
    }
    let mut letters = word.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::shown_style_name;

    #[test]
    fn a_built_in_style_has_the_name_that_word_shows_and_another_style_its_own() {
        for (written, shown) in [
            ("header", "Header"),
            ("footnote text", "Footnote Text"),
            ("heading 7", "Heading 7"),
            ("toc 1", "TOC 1"),
            ("toa heading", "TOA Heading"),
            ("annotation text", "Comment Text"),
            ("List Paragraph", "List Paragraph"),
            ("heading ten", "heading ten"),
            ("my body", "my body"),
        ] {
            assert_eq!(shown_style_name(written), shown);
        }
    }
}
