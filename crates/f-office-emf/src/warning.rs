//! What the players leave out of a metafile, or draw in another way than it asks.

use std::fmt;

/// The type of a record in the numbering of its format: the record types of EMF (MS-EMF 2.1.1)
/// and the function numbers of WMF (MS-WMF 2.1.1.1) overlap, so a type keeps its format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RecordType {
    /// The type of an EMF record, such as 1 for `EMR_HEADER`.
    Emf(u32),
    /// The function number of a WMF record, such as 0x0201 for `META_SETBKCOLOR`.
    Wmf(u16),
}

impl fmt::Display for RecordType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Emf(kind) => write!(f, "EMF record {kind:#06x}"),
            Self::Wmf(function) => write!(f, "WMF record {function:#06x}"),
        }
    }
}

/// What a player left out of a metafile, or drew in another way than the file asks, while it
/// went on with the rest. A record is named by its format and type ([`RecordType`]), never by
/// content of the file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Warning {
    /// A record that draws, cuts the drawing or builds a path, of a type that the player does
    /// not play, or a record that the player plays and that does not read or asks for what it
    /// does not draw, such as a bitmap with another raster operation than a copy.
    RecordSkipped {
        /// The record's type.
        record: RecordType,
    },
    /// A record that sets a mode or a value of the device context that the player does not
    /// keep, to another value than the one that it draws with, such as an opaque background
    /// mode or another mix mode than a copy of the pen.
    StateNotHonoured {
        /// The record's type.
        record: RecordType,
    },
    /// A record that the player plays, with an option that it does not draw, such as the clip
    /// of a WMF line of text to its rectangle.
    OptionNotHonoured {
        /// The record's type.
        record: RecordType,
        /// The option's flag.
        option: u32,
    },
    /// A record that the player plays in another way than it asks, such as a rounded
    /// rectangle drawn with square corners, a bitmap or a line of text that a turned, slanted
    /// or mirrored transform would turn, drawn upright, or a save of the device context past
    /// the most saved states, which keeps no state.
    RecordNotHonoured {
        /// The record's type.
        record: RecordType,
    },
    /// The records stop before the end record: a record's size does not read, or the file
    /// ends, and the records after it are left out.
    RecordsCut,
}

impl Warning {
    /// The warning's kind, a short name that stays the same across versions, for a caller
    /// that counts warnings.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::RecordSkipped { .. } => "metafile-record-skipped",
            Self::StateNotHonoured { .. } => "metafile-state-not-honoured",
            Self::OptionNotHonoured { .. } => "metafile-option-not-honoured",
            Self::RecordNotHonoured { .. } => "metafile-record-not-honoured",
            Self::RecordsCut => "metafile-records-cut",
        }
    }
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RecordSkipped { record } => {
                write!(f, "{record} is left out")
            }
            Self::StateNotHonoured { record } => {
                write!(f, "{record} sets a value that the drawing does not keep")
            }
            Self::OptionNotHonoured { record, option } => write!(
                f,
                "{record} asks for option {option:#06x}, which is not drawn"
            ),
            Self::RecordNotHonoured { record } => {
                write!(f, "{record} is drawn in another way than it asks")
            }
            Self::RecordsCut => {
                f.write_str("the records after a broken or missing one are left out")
            }
        }
    }
}

/// The warnings of a played metafile.
pub type Warnings = f_office_warnings::Warnings<Warning>;

/// What a metafile draws, with its warnings.
pub type Warned<T> = f_office_warnings::Warned<T, Warning>;

#[cfg(test)]
mod tests;
