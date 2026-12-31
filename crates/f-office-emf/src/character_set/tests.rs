//! Tests of the character sets and their code pages.

use super::{ByteAdvances, CharacterSet, CodePage, DecodedText, latin1, tables};

/// The text of `set` with the number of bytes of each of its characters.
fn decoded(set: CharacterSet, text: &str, lengths: &[usize]) -> DecodedText {
    DecodedText {
        text: text.to_owned(),
        lengths: lengths.to_vec(),
        byte_advances: set.byte_advances(),
    }
}

/// The text of `set` of bytes that each read as one character.
fn single_bytes(set: CharacterSet, text: &str) -> DecodedText {
    decoded(set, text, &vec![1; text.chars().count()])
}

/// The values of MS-WMF 2.1.1.5 read as their sets with the code pages of MS-WMF 2.3.3.5;
/// `DEFAULT_CHARSET`, `MAC_CHARSET` and a value that the enumeration does not name read as
/// ANSI.
#[test]
fn reads_each_character_set_with_its_code_page() {
    let sets = [
        (0, CharacterSet::Ansi, 1252),
        (1, CharacterSet::Ansi, 1252),
        (2, CharacterSet::Symbol, 42),
        (77, CharacterSet::Ansi, 1252),
        (3, CharacterSet::Ansi, 1252),
        (0x80, CharacterSet::ShiftJis, 932),
        (0x81, CharacterSet::Hangul, 949),
        (0x82, CharacterSet::Johab, 1361),
        (0x86, CharacterSet::Gb2312, 936),
        (0x88, CharacterSet::ChineseBig5, 950),
        (0xA1, CharacterSet::Greek, 1253),
        (0xA2, CharacterSet::Turkish, 1254),
        (0xA3, CharacterSet::Vietnamese, 1258),
        (0xB1, CharacterSet::Hebrew, 1255),
        (0xB2, CharacterSet::Arabic, 1256),
        (0xBA, CharacterSet::Baltic, 1257),
        (0xCC, CharacterSet::Russian, 1251),
        (0xDE, CharacterSet::Thai, 874),
        (0xEE, CharacterSet::EastEurope, 1250),
        (0xFF, CharacterSet::Oem, 437),
    ];
    for (value, set, code_page) in sets {
        assert_eq!(CharacterSet::of(value), set, "{value:#04x}");
        assert_eq!(set.code_page(), code_page, "{set:?}");
    }
}

/// Each single-byte page reads a byte from 0x80 on by its own table, and the bytes below 0x80
/// as ASCII.
#[test]
fn decodes_each_single_byte_page_by_its_table() {
    let letters = [
        (CharacterSet::Ansi, 0x80, '\u{20AC}'),
        (CharacterSet::Ansi, 0x82, '\u{201A}'),
        (CharacterSet::Oem, 0x80, '\u{00C7}'),
        (CharacterSet::Thai, 0xA1, '\u{0E01}'),
        (CharacterSet::EastEurope, 0xA5, '\u{0104}'),
        (CharacterSet::Russian, 0xC0, '\u{0410}'),
        (CharacterSet::Greek, 0xC1, '\u{0391}'),
        (CharacterSet::Greek, 0xE2, '\u{03B2}'),
        (CharacterSet::Turkish, 0xD0, '\u{011E}'),
        (CharacterSet::Hebrew, 0xE0, '\u{05D0}'),
        (CharacterSet::Arabic, 0xC7, '\u{0627}'),
        (CharacterSet::Baltic, 0xC0, '\u{0104}'),
        (CharacterSet::Vietnamese, 0xD2, '\u{0309}'),
    ];
    for (set, byte, letter) in letters {
        let text = format!("A{letter}");
        assert_eq!(
            set.decode(&[b'A', byte]),
            single_bytes(set, &text),
            "{set:?}"
        );
    }
}

/// A byte that Microsoft's table of a code page for others leaves out reads as Windows reads
/// it: a C1 control character in 1252, a character of private use in 1253, and in 932 the
/// byte 0x80 as U+0080 and 0xA0 as a character of private use.
#[test]
fn reads_the_bytes_that_other_tables_leave_out_as_windows_does() {
    let ansi = CharacterSet::Ansi.decode(&[0x81, b'b']);
    assert_eq!(ansi, single_bytes(CharacterSet::Ansi, "\u{0081}b"));
    let greek = CharacterSet::Greek.decode(&[0xAA]);
    assert_eq!(greek, single_bytes(CharacterSet::Greek, "\u{F8F9}"));
    let japanese = CharacterSet::ShiftJis.decode(&[0x80, 0xA0]);
    assert_eq!(
        japanese,
        single_bytes(CharacterSet::ShiftJis, "\u{0080}\u{F8F0}")
    );
}

/// Each page of one or two bytes for each character reads a lead byte and the byte after it
/// as one character of its rows, and a byte from 0x80 on that is not a lead byte by its single
/// bytes: the half-width katakana of Shift JIS and the euro sign of GB 2312.
#[test]
fn decodes_each_double_byte_page_by_its_rows() {
    let lines: [(CharacterSet, &[u8], &str, &[usize]); 5] = [
        (
            CharacterSet::ShiftJis,
            &[0x41, 0x93, 0xFA, 0xB1],
            "A\u{65E5}\u{FF71}",
            &[1, 2, 1],
        ),
        (
            CharacterSet::Hangul,
            &[0xC7, 0xD1, 0x81, 0x41],
            "\u{D55C}\u{AC02}",
            &[2, 2],
        ),
        (
            CharacterSet::Johab,
            &[0xD0, 0x65, 0xF7, 0xDB],
            "\u{D55C}\u{97D3}",
            &[2, 2],
        ),
        (
            CharacterSet::Gb2312,
            &[0xD6, 0xD0, 0x81, 0x40, 0x80],
            "\u{4E2D}\u{4E02}\u{20AC}",
            &[2, 2, 1],
        ),
        (
            CharacterSet::ChineseBig5,
            &[0xA4, 0xA4, 0xBA, 0x7E],
            "\u{4E2D}\u{6F22}",
            &[2, 2],
        ),
    ];
    for (set, bytes, text, lengths) in lines {
        assert_eq!(set.decode(bytes), decoded(set, text, lengths), "{set:?}");
    }
}

/// A pair that the page does not list, a lead byte before a byte below its row and a lead
/// byte at the text's end read as the page's default character: the katakana middle dot in
/// 932 and the question mark in the other pages. The lead byte takes the byte after it in each
/// case but the last.
#[test]
fn reads_a_pair_that_its_page_does_not_list_as_its_default_character() {
    let japanese = CharacterSet::ShiftJis.decode(&[0x85, 0x41, 0x81, 0x20, b'A', 0x93]);
    let expected = decoded(
        CharacterSet::ShiftJis,
        "\u{30FB}\u{30FB}A\u{30FB}",
        &[2, 2, 1, 1],
    );
    assert_eq!(japanese, expected);
    let lines: [(CharacterSet, [u8; 3]); 4] = [
        (CharacterSet::Gb2312, [0x81, 0x7F, 0xD6]),
        (CharacterSet::Hangul, [0x81, 0x5B, 0xC7]),
        (CharacterSet::ChineseBig5, [0xA4, 0x7F, 0xA4]),
        (CharacterSet::Johab, [0x84, 0x20, 0xD0]),
    ];
    for (set, bytes) in lines {
        assert_eq!(set.decode(&bytes), decoded(set, "??", &[2, 1]), "{set:?}");
    }
}

/// A character of two bytes advances by the sum of its bytes' advances, and a character of one
/// byte by its byte's; the characters of Johab text take the advances in order, one each.
#[test]
fn advances_a_character_by_the_sum_of_its_bytes_but_in_johab() {
    let text = CharacterSet::ShiftJis.decode(&[0x41, 0x93, 0xFA, 0xB1]);
    assert_eq!(text.advances(&[8.0, 12.0, 7.0, 8.0]), [8.0, 19.0, 8.0]);
    let greek = CharacterSet::Greek.decode(&[0xC1, 0xC2]);
    assert_eq!(greek.advances(&[5.0, 6.0]), [5.0, 6.0]);
    let johab = CharacterSet::Johab.decode(&[b'A', 0xD0, 0x65, 0xF7, 0xDB, b'B']);
    assert_eq!(johab.byte_advances, ByteAdvances::InOrder);
    assert_eq!(
        johab.advances(&[8.0, 12.0, 7.0, 12.0, 7.0, 8.0]),
        [8.0, 12.0, 7.0, 12.0]
    );
    assert_eq!(johab.advances(&[8.0, 12.0]), [8.0, 12.0, 0.0, 0.0]);
}

/// A symbol font's byte reads as the character at U+F000 plus the byte.
#[test]
fn reads_a_symbol_byte_at_f000_and_up() {
    let text = CharacterSet::Symbol.decode(&[0x41, 0xAA]);
    assert_eq!(text, single_bytes(CharacterSet::Symbol, "\u{F041}\u{F0AA}"));
}

#[test]
fn ansi_and_default_charset_use_symbol_encoding_for_symbol_faces() {
    for (face, charset_value, byte, expected) in [
        ("Symbol", 1, 0xB4, "\u{F0B4}"),
        ("Symbol", 0, 0xB4, "\u{F0B4}"),
        ("Symbol", 2, 0xB4, "\u{F0B4}"),
        ("symbol", 1, 0xB4, "\u{F0B4}"),
        ("Wingdings", 1, 0x4A, "\u{F04A}"),
        ("Wingdings 2", 0, 0x50, "\u{F050}"),
        ("Wingdings 3", 1, 0x61, "\u{F061}"),
        ("Webdings", 1, 0x68, "\u{F068}"),
        ("Times New Roman", 1, 0xB4, "\u{00B4}"),
        ("Symbol", 128, 0xB4, "ｴ"),
    ] {
        let decoded = CharacterSet::of(charset_value)
            .for_face(charset_value, face)
            .decode(&[byte]);
        assert_eq!(decoded.text, expected, "{face} charset={charset_value}");
    }
}

/// A face name reads as Latin-1, so that 0x80 to 0x9F stay the characters of their numbers.
#[test]
fn reads_a_face_name_as_latin1() {
    assert_eq!(latin1(&[b'A', 0x80, 0xE9]), "A\u{80}\u{E9}");
}

/// Whether each row of `page` has a lead byte from 0x80 on and ends inside the trail bytes.
fn rows_fit(page: &CodePage) -> bool {
    page.rows.iter().all(|(lead, first, row)| {
        *lead >= 0x80 && usize::from(*first) + row.chars().count() <= 0x100
    })
}

/// The tables hold each page once, in the order of the numbers, each with the 128 characters
/// of its single bytes and its rows in the order of their lead bytes, each row inside the
/// trail bytes.
#[test]
fn holds_each_page_once_with_its_bytes_in_order() {
    let numbers: Vec<u16> = tables::CODE_PAGES.iter().map(|page| page.number).collect();
    assert!(numbers.is_sorted_by(|a, b| a < b), "{numbers:?}");
    for page in &tables::CODE_PAGES {
        assert_eq!(page.singles.chars().count(), 128, "{}", page.number);
        let sorted = page.rows.is_sorted_by(|(a, _, _), (b, _, _)| a < b);
        assert!(sorted && rows_fit(page), "{}", page.number);
    }
}

/// Every page that a character set names, but the symbol one, is among the tables.
#[test]
fn holds_a_table_for_each_page_of_a_character_set() {
    for value in 0..=u8::MAX {
        let set = CharacterSet::of(value);
        let page = CodePage::numbered(set.code_page());
        assert_eq!(page.is_some(), set != CharacterSet::Symbol, "{set:?}");
    }
}
