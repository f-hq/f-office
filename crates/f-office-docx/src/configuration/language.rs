//! The preferred authoring language of Office on Word's machine (`language`).

use std::fmt;
use std::str::FromStr;

use crate::params::{
    LANGUAGE_SUBTAG_FEWEST_LETTERS, REGION_SUBTAG_LETTERS, SCRIPT_SUBTAG_LETTERS,
    SUBTAG_MOST_CHARACTERS,
};
use crate::props::EastAsianLanguage;

/// Maximum length in ASCII bytes of a machine authoring [`LanguageTag`] (four maximum-length
/// BCP-47 subtags, 32 bytes).
const MAX_LEN: usize = SCRIPT_SUBTAG_LETTERS * SUBTAG_MOST_CHARACTERS;

/// The preferred authoring language of Office on Word's machine (`PreferredEditingLanguage`),
/// given as a BCP-47 language tag such as `"en-SG"`, `"ja-JP"`, `"zh-CN"`, `"zh-TW"`, `"ko-KR"`,
/// or `"de-DE"`.
///
/// When a document omits `w:lang`, Word falls back to this machine language for East Asian
/// punctuation compression, kerning, hanging punctuation, and PDF `/Lang` tags. Windows's
/// regional format ([`super::Region`]) is separate and controls chart date formatting.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct LanguageTag {
    bytes: [u8; MAX_LEN],
    len: u8,
}

impl LanguageTag {
    /// Standard US English (`"en-US"`).
    const EN_US: Self = Self::from_lang_region(*b"en", *b"US");

    /// Singapore English (`"en-SG"`).
    const EN_SG: Self = Self::from_lang_region(*b"en", *b"SG");

    /// Constructs a fixed `ll-RR` ASCII language tag at compile time.
    const fn from_lang_region(
        [lang0, lang1]: [u8; LANGUAGE_SUBTAG_FEWEST_LETTERS],
        [reg0, reg1]: [u8; REGION_SUBTAG_LETTERS],
    ) -> Self {
        let bytes = [
            lang0, lang1, b'-', reg0, reg1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        Self {
            bytes,
            len: 2 + 1 + 2,
        }
    }

    /// Parses a BCP-47 language tag such as `"en-SG"` or `"ja-JP"`, storing its canonical RFC
    /// 5646 casing.
    ///
    /// # Errors
    ///
    /// Returns an error when `text` is not a well-formed BCP-47 language tag or exceeds 32 ASCII
    /// bytes.
    pub fn new(text: &str) -> Result<Self, LanguageTagError> {
        let Some(canon) = crate::document_language::canonical(text) else {
            return Err(LanguageTagError(text.to_owned()));
        };
        let raw = canon.as_bytes();
        if raw.len() > MAX_LEN {
            return Err(LanguageTagError(text.to_owned()));
        }
        let mut bytes = [0u8; MAX_LEN];
        for (slot, &byte) in bytes.iter_mut().zip(raw) {
            *slot = byte;
        }
        let len = u8::try_from(raw.len()).map_err(|_| LanguageTagError(text.to_owned()))?;
        Ok(Self { bytes, len })
    }

    /// The tag as a string slice in canonical BCP-47 casing.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.bytes
            .get(..usize::from(self.len))
            .and_then(|slice| std::str::from_utf8(slice).ok())
            .unwrap_or("")
    }

    /// The East Asian language classification of this machine language tag.
    #[must_use]
    pub(crate) fn east_asian_language(self) -> EastAsianLanguage {
        EastAsianLanguage::of(self.as_str())
    }

    /// The language tag of a Windows [`super::Region`], used when a configuration sets `region`
    /// without an explicit `language`.
    #[must_use]
    pub(crate) const fn of_region(region: super::Region) -> Self {
        match region {
            super::Region::EnUs => Self::EN_US,
            super::Region::EnSg => Self::EN_SG,
        }
    }
}

impl Default for LanguageTag {
    /// Standard US English (`"en-US"`), matching [`super::Region::default`].
    fn default() -> Self {
        Self::of_region(super::Region::default())
    }
}

impl fmt::Debug for LanguageTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl fmt::Display for LanguageTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for LanguageTag {
    type Err = LanguageTagError;

    fn from_str(text: &str) -> Result<Self, LanguageTagError> {
        Self::new(text)
    }
}

/// A text that is not a valid BCP-47 language tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageTagError(pub String);

impl fmt::Display for LanguageTagError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?} is not a valid BCP-47 language tag: write a tag such as en-SG, ja-JP, zh-CN, \
             zh-TW, ko-KR, or de-DE",
            self.0
        )
    }
}

impl std::error::Error for LanguageTagError {}

impl serde::Serialize for LanguageTag {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for LanguageTag {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::new(&text).map_err(serde::de::Error::custom)
    }
}

#[cfg(feature = "development")]
impl schemars::JsonSchema for LanguageTag {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "LanguageTag".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "A BCP-47 language tag for Office's preferred authoring language on Word's machine, such as \"en-SG\", \"ja-JP\", \"zh-CN\", \"zh-TW\", \"ko-KR\", or \"de-DE\".",
            "type": "string",
            "minLength": LANGUAGE_SUBTAG_FEWEST_LETTERS,
            "maxLength": MAX_LEN
        })
    }
}
