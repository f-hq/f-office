//! The character set of a WMF font and the code page that decodes its 8-bit text.
//!
//! MS-WMF 2.3.3.5 (`META_EXTTEXTOUT`, String) names the code page of each character set of
//! MS-WMF 2.1.1.5. Each page reads as Windows reads it, from the tables of Windows' own
//! conversion of a code page to Unicode that Microsoft published through the Unicode
//! Consortium (`MAPPINGS/VENDORS/MICSFT/WindowsBestFit`), which a generator writes into
//! `tables.rs`: the characters of the single bytes 0x80 to 0xFF, the characters of the trail
//! bytes of each lead byte of a page of one or two bytes for each character, and the page's
//! default character, which a pair that the page does not list and a lead byte without its
//! trail byte read as. Every page reads the bytes below 0x80 as ASCII.

use crate::codes;

mod tables;

/// A code page of 8-bit text, as Windows reads it.
struct CodePage {
    /// The page's number.
    number: u16,
    /// The character of a pair that the page does not list and of a lead byte at the text's
    /// end.
    default: char,
    /// The 128 characters of the single bytes 0x80 to 0xFF, with `default` for a lead byte.
    singles: &'static str,
    /// Each lead byte, in the order of the bytes, with the first trail byte of its row and the
    /// characters of its trail bytes from there on; a trail byte outside the row reads as
    /// `default`. A page of one byte for each character has none.
    rows: &'static [(u8, u8, &'static str)],
}

impl CodePage {
    /// The page of the number `number`, or `None` when the tables hold no such page.
    fn numbered(number: u16) -> Option<&'static Self> {
        tables::CODE_PAGES.iter().find(|page| page.number == number)
    }

    /// The row of the lead byte `byte`, its first trail byte and its characters, or `None` when
    /// `byte` is not a lead byte.
    fn row(&self, byte: u8) -> Option<(u8, &'static str)> {
        let at = self
            .rows
            .binary_search_by_key(&byte, |(lead, _, _)| *lead)
            .ok()?;
        self.rows.get(at).map(|(_, first, row)| (*first, *row))
    }

    /// The text of 8-bit bytes, with the number of bytes of each of its characters: a lead
    /// byte takes the byte after it as its trail byte, whatever it is, and reads as the default
    /// character alone at the text's end.
    fn decode(&self, bytes: &[u8]) -> (String, Vec<usize>) {
        let mut text = String::with_capacity(bytes.len());
        let mut lengths = Vec::with_capacity(bytes.len());
        let mut rest = bytes.iter().copied();
        while let Some(byte) = rest.next() {
            let (character, length) = match (byte.checked_sub(0x80), self.row(byte)) {
                (None, _) => (char::from(byte), 1),
                (Some(_), Some((first, row))) => match rest.next() {
                    Some(trail) => (self.pair(first, row, trail), 2),
                    None => (self.default, 1),
                },
                (Some(index), None) => {
                    let single = self.singles.chars().nth(usize::from(index));
                    (single.unwrap_or(self.default), 1)
                }
            };
            text.push(character);
            lengths.push(length);
        }
        (text, lengths)
    }

    /// The character of the trail byte `trail` in the row `row`, whose first trail byte is
    /// `first`.
    fn pair(&self, first: u8, row: &str, trail: u8) -> char {
        trail
            .checked_sub(first)
            .and_then(|index| row.chars().nth(usize::from(index)))
            .unwrap_or(self.default)
    }
}

/// How the advances of the bytes of 8-bit text (`Dx`, one for each byte, MS-WMF 2.3.3.5) give
/// the advance of each of its characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ByteAdvances {
    /// A character advances by the sum of the advances of its bytes.
    Summed,
    /// The characters take the advances in order, one each, whatever the number of their
    /// bytes, and the advances after the last character's are not used.
    InOrder,
}

/// The character set of a font (`lfCharSet`), read once, which names the code page of its
/// 8-bit text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CharacterSet {
    /// `ANSI_CHARSET`, and also `DEFAULT_CHARSET`, `MAC_CHARSET` and a value that MS-WMF does
    /// not name: code page 1252.
    Ansi,
    /// `SYMBOL_CHARSET`: each byte names the character at U+F000 plus the byte, where a symbol
    /// font maps its glyphs.
    Symbol,
    /// `OEM_CHARSET`: code page 437.
    Oem,
    /// `SHIFTJIS_CHARSET`: code page 932, of one or two bytes for each character.
    ShiftJis,
    /// `HANGUL_CHARSET`: code page 949, of one or two bytes for each character.
    Hangul,
    /// `JOHAB_CHARSET`: code page 1361, of one or two bytes for each character.
    Johab,
    /// `GB2312_CHARSET`: code page 936, of one or two bytes for each character.
    Gb2312,
    /// `CHINESEBIG5_CHARSET`: code page 950, of one or two bytes for each character.
    ChineseBig5,
    /// `HEBREW_CHARSET`: code page 1255.
    Hebrew,
    /// `ARABIC_CHARSET`: code page 1256.
    Arabic,
    /// `GREEK_CHARSET`: code page 1253.
    Greek,
    /// `TURKISH_CHARSET`: code page 1254.
    Turkish,
    /// `BALTIC_CHARSET`: code page 1257.
    Baltic,
    /// `EASTEUROPE_CHARSET`: code page 1250.
    EastEurope,
    /// `RUSSIAN_CHARSET`: code page 1251.
    Russian,
    /// `THAI_CHARSET`: code page 874.
    Thai,
    /// `VIETNAMESE_CHARSET`: code page 1258.
    Vietnamese,
}

/// 8-bit text in the code page of its character set, with the number of bytes of each of its
/// characters and how the advances of its bytes give theirs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DecodedText {
    /// The text.
    pub(crate) text: String,
    /// The number of bytes of each character of the text, in order: 2 for a lead byte and its
    /// trail byte, else 1.
    lengths: Vec<usize>,
    /// How the advances of the bytes give the advance of each character.
    byte_advances: ByteAdvances,
}

impl DecodedText {
    /// The advance of each character from the advances of its bytes, 0 for a character whose
    /// bytes have none.
    pub(crate) fn advances(&self, of_bytes: &[f64]) -> Vec<f64> {
        match self.byte_advances {
            ByteAdvances::Summed => {
                let mut rest = of_bytes.iter();
                self.lengths
                    .iter()
                    .map(|length| rest.by_ref().take(*length).sum())
                    .collect()
            }
            ByteAdvances::InOrder => (0..self.lengths.len())
                .map(|at| of_bytes.get(at).copied().unwrap_or_default())
                .collect(),
        }
    }
}

impl CharacterSet {
    /// The character set of an `lfCharSet` value.
    pub(crate) const fn of(value: u8) -> Self {
        match value {
            codes::SYMBOL_CHARSET => Self::Symbol,
            codes::OEM_CHARSET => Self::Oem,
            codes::SHIFTJIS_CHARSET => Self::ShiftJis,
            codes::HANGUL_CHARSET => Self::Hangul,
            codes::JOHAB_CHARSET => Self::Johab,
            codes::GB2312_CHARSET => Self::Gb2312,
            codes::CHINESEBIG5_CHARSET => Self::ChineseBig5,
            codes::HEBREW_CHARSET => Self::Hebrew,
            codes::ARABIC_CHARSET => Self::Arabic,
            codes::GREEK_CHARSET => Self::Greek,
            codes::TURKISH_CHARSET => Self::Turkish,
            codes::BALTIC_CHARSET => Self::Baltic,
            codes::EASTEUROPE_CHARSET => Self::EastEurope,
            codes::RUSSIAN_CHARSET => Self::Russian,
            codes::THAI_CHARSET => Self::Thai,
            codes::VIETNAMESE_CHARSET => Self::Vietnamese,
            _ => Self::Ansi,
        }
    }

    /// Whether MS-WMF names the `lfCharSet` value: a value that it does not name reads as
    /// ANSI with a warning on its font.
    pub(crate) const fn names(value: u8) -> bool {
        matches!(
            value,
            codes::ANSI_CHARSET | codes::DEFAULT_CHARSET | codes::MAC_CHARSET
        ) || !matches!(Self::of(value), Self::Ansi)
    }

    /// The number of the code page that MS-WMF 2.3.3.5 gives the set.
    pub(crate) const fn code_page(self) -> u16 {
        match self {
            Self::Ansi => 1252,
            Self::Symbol => 42,
            Self::Oem => 437,
            Self::ShiftJis => 932,
            Self::Hangul => 949,
            Self::Johab => 1361,
            Self::Gb2312 => 936,
            Self::ChineseBig5 => 950,
            Self::Hebrew => 1255,
            Self::Arabic => 1256,
            Self::Greek => 1253,
            Self::Turkish => 1254,
            Self::Baltic => 1257,
            Self::EastEurope => 1250,
            Self::Russian => 1251,
            Self::Thai => 874,
            Self::Vietnamese => 1258,
        }
    }

    /// How the advances of the bytes of the set's text give the advances of its characters:
    /// Word for Windows gives the characters of Johab text the advances in order, one each,
    /// and those of every other set the sum of their bytes' advances.
    const fn byte_advances(self) -> ByteAdvances {
        match self {
            Self::Johab => ByteAdvances::InOrder,
            _ => ByteAdvances::Summed,
        }
    }

    /// The character set to use when decoding 8-bit text for a font's `lfFaceName`. On Word for
    /// Windows, `ANSI_CHARSET` and `DEFAULT_CHARSET` decode as `SYMBOL_CHARSET` (`U+F000 + byte`)
    /// when the font names a Windows symbol face (`Symbol`, `Wingdings`, `Wingdings 2`,
    /// `Wingdings 3`, `Webdings`, case-insensitively).
    pub(crate) fn for_face(self, charset_value: u8, face: &str) -> Self {
        if matches!(charset_value, codes::ANSI_CHARSET | codes::DEFAULT_CHARSET)
            && is_symbol_face(face)
        {
            Self::Symbol
        } else {
            self
        }
    }

    /// The text of 8-bit bytes in the set's code page, with the number of bytes of each
    /// character; a set whose page the tables do not hold, which none is, reads as Latin-1.
    pub(crate) fn decode(self, bytes: &[u8]) -> DecodedText {
        let byte_advances = self.byte_advances();
        let (text, lengths) = match (self, CodePage::numbered(self.code_page())) {
            (Self::Symbol, _) => (
                bytes.iter().map(|byte| symbol(*byte)).collect(),
                vec![1; bytes.len()],
            ),
            (_, Some(page)) => page.decode(bytes),
            (_, None) => (latin1(bytes), vec![1; bytes.len()]),
        };
        DecodedText {
            text,
            lengths,
            byte_advances,
        }
    }
}

/// Whether `face` names one of the Windows symbol fonts whose 8-bit bytes map to `U+F000 + byte`.
fn is_symbol_face(face: &str) -> bool {
    [
        "Symbol",
        "Wingdings",
        "Wingdings 2",
        "Wingdings 3",
        "Webdings",
    ]
    .iter()
    .any(|name| face.eq_ignore_ascii_case(name))
}

/// The character of a byte of a symbol font: U+F000 plus the byte.
fn symbol(byte: u8) -> char {
    char::from_u32(0xF000 + u32::from(byte)).unwrap_or(char::REPLACEMENT_CHARACTER)
}

/// A face name of 8-bit bytes, which MS-WMF 2.2.1.2 (Font Object) gives as Latin-1: each byte
/// is the character of the same number.
pub(crate) fn latin1(bytes: &[u8]) -> String {
    bytes.iter().copied().map(char::from).collect()
}

#[cfg(test)]
mod tests;
