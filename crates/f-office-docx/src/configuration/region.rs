//! The region of Word's machine (`region`).

use std::fmt;
use std::str::FromStr;

/// The region that Windows is set to on a machine, by its language tag. Word writes a date whose
/// format names no language with the region's month names and in the order of its short date.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Region {
    /// English (United States), `en-US`: `Sep` and `9/15/2024`.
    #[default]
    EnUs,
    /// English (Singapore), `en-SG`: `Sept` and `15/9/2024`.
    EnSg,
}

impl Region {
    /// Every region, in the order of the variants.
    const ALL: [Self; 2] = [Self::EnUs, Self::EnSg];

    /// The language tag, such as `en-US`.
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::EnUs => "en-US",
            Self::EnSg => "en-SG",
        }
    }
}

impl FromStr for Region {
    type Err = RegionError;

    /// The region of a language tag, such as `en-SG`, in capital or small letters.
    fn from_str(text: &str) -> Result<Self, RegionError> {
        Self::ALL
            .into_iter()
            .find(|region| region.tag().eq_ignore_ascii_case(text))
            .ok_or_else(|| RegionError(text.to_owned()))
    }
}

impl fmt::Display for Region {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.tag())
    }
}

/// A text that is no region that the layout knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegionError(pub String);

impl fmt::Display for RegionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} is no known region: write en-US or en-SG", self.0)
    }
}

impl std::error::Error for RegionError {}

impl serde::Serialize for Region {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.tag())
    }
}

impl<'de> serde::Deserialize<'de> for Region {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(feature = "development")]
impl schemars::JsonSchema for Region {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Region".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "The region that Windows is set to on Word's machine, by its language tag.",
            "type": "string",
            "enum": Self::ALL.map(Self::tag),
        })
    }
}
