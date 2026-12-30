//! The scripts of East Asian text that OpenType features shape, by which the PDF writer starts
//! text objects ([`super::TextObjects`]).

/// The script of a glyph of text that an OpenType feature of its run shapes, as the PDF writer
/// counts it for its text objects: the writer draws each stretch of one East Asian script on its
/// own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShapedScript {
    /// A glyph of other text, or a letter of a script outside East Asia: it starts nothing, and no
    /// script goes on across it.
    #[default]
    Open,
    /// A mark, a digit or a sign that several scripts share, such as an ideographic comma, a
    /// middle dot or the prolonged sound mark: it belongs to the script before it.
    Shared,
    /// An ideograph.
    Han,
    /// A hiragana letter.
    Hiragana,
    /// A katakana letter.
    Katakana,
    /// A letter or a syllable of Hangul.
    Hangul,
    /// A Bopomofo letter.
    Bopomofo,
}

impl ShapedScript {
    /// The script of a glyph of `ch` that the PDF writer counts for its text objects, where `shaped`
    /// says that an OpenType feature of its run shapes the glyph: [`Self::Open`], which starts
    /// nothing, in other text.
    #[must_use]
    pub fn of(ch: char, shaped: bool) -> Self {
        // quirk: ShapedScriptObjects::ByScript (src/quirks.rs)
        if !shaped {
            return Self::Open;
        }
        match ch {
            '\u{2E80}'..='\u{2FD5}'
            | '\u{3005}'
            | '\u{3007}'
            | '\u{3021}'..='\u{3029}'
            | '\u{3038}'..='\u{303B}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{20000}'..='\u{3FFFF}' => Self::Han,
            '\u{3041}'..='\u{3096}' | '\u{309D}'..='\u{309F}' => Self::Hiragana,
            '\u{30A1}'..='\u{30FA}'
            | '\u{30FD}'..='\u{30FF}'
            | '\u{31F0}'..='\u{31FF}'
            | '\u{FF66}'..='\u{FF6F}'
            | '\u{FF71}'..='\u{FF9D}' => Self::Katakana,
            '\u{1100}'..='\u{11FF}' | '\u{3131}'..='\u{318E}' | '\u{AC00}'..='\u{D7A3}' => {
                Self::Hangul
            }
            '\u{3105}'..='\u{312F}' | '\u{31A0}'..='\u{31BF}' => Self::Bopomofo,
            // The prolonged sound marks are letters of no script of their own.
            '\u{30FC}' | '\u{FF70}' | '\u{FF9E}' | '\u{FF9F}' => Self::Shared,
            _ if ch.is_alphabetic() => Self::Open,
            _ => Self::Shared,
        }
    }

    /// The script that goes on after a glyph of this script behind the script `before`: a shared mark
    /// keeps the script before it.
    pub(super) fn after(self, before: Self) -> Self {
        if self == Self::Shared { before } else { self }
    }
}
