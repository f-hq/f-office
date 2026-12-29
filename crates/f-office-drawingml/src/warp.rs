//! The preset text warps (`a:prstTxWarp`, ECMA-376 Part 1, 20.1.9.19), the shapes into which a
//! shape's text is drawn, from their definitions in the standard's
//! `presetTextWarpDefinitions.xml`. Each definition is stored in the table of the module
//! `definitions` in the form that the module `preset` describes, and reads as a preset shape's
//! geometry does: its adjust values, its guides and its paths, which are the rails of the text.
//! A warp of two paths draws the text between them, the first along its top and the second
//! along its bottom.

use f_office_paint::PathCommand;
use f_office_units::{Edges, Length};
use f_office_warnings::Warnings;
use f_office_xml::{Document, NodeId};

use crate::Warning;
use crate::custom::{Place, outline};
use crate::preset::{definition_in, read};
use crate::shape::adjust_values;

mod definitions;

/// The text warp of a shape's text (`a:prstTxWarp`): the name of its preset and its own adjust
/// values.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TextWarp {
    preset: String,
    adjust: Vec<(String, String)>,
}

impl TextWarp {
    /// The warp of the element `warp`, an `a:prstTxWarp`, with the adjust values of its
    /// `a:avLst`, or `None` when it names no preset.
    #[must_use]
    pub fn read(doc: &Document, warp: NodeId) -> Option<Self> {
        let preset = doc.attribute(warp, None, "prst")?.to_owned();
        let adjust = adjust_values(doc, warp)
            .into_iter()
            .map(|(name, formula)| (name.to_owned(), formula.to_owned()))
            .collect();
        Some(Self { preset, adjust })
    }

    /// The name of the warp's preset (`prst`), such as `textPlain`.
    #[must_use]
    pub fn preset(&self) -> &str {
        &self.preset
    }

    /// The rails of the warp in the box `frame`, as the module's function `rails` gives them for
    /// its preset and its own adjust values.
    #[must_use]
    pub fn rails(
        &self,
        frame: Edges<Length>,
        warnings: &mut Warnings<Warning>,
    ) -> Option<Vec<Vec<PathCommand>>> {
        let adjust: Vec<(&str, &str)> = (self.adjust.iter())
            .map(|(name, formula)| (name.as_str(), formula.as_str()))
            .collect();
        rails(&self.preset, &adjust, frame, warnings)
    }
}

/// The rails of the text warp `name` in the box `frame`, each path of its definition as the
/// commands of its outline on the page, with the warp's own adjust values `adjust` (each a name
/// and a formula, from the `a:avLst` of its `a:prstTxWarp`) in place of those of the same name:
/// one whose formula does not read keeps the definition's, with a warning. `None` when the
/// standard has no definition of `name`, such as `textNoShape`, which warps nothing, or when a
/// point of a rail lies beyond the range of a length.
fn rails(
    name: &str,
    adjust: &[(&str, &str)],
    frame: Edges<Length>,
    warnings: &mut Warnings<Warning>,
) -> Option<Vec<Vec<PathCommand>>> {
    let geometry = read(
        definition_in(&definitions::DEFINITIONS, name)?,
        adjust,
        warnings,
    )?;
    let place = Place {
        frame,
        flip: [false; 2],
        quarters: 0,
    };
    let paths = geometry.paths(frame, |_| true).ok()?;
    paths
        .iter()
        .map(|path| outline(path, &place).ok())
        .collect()
}

#[cfg(test)]
mod tests;
