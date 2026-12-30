//! The people part of a redline, which names the authors of its changes and comments so that
//! Word gives them their colors in one order: first the original's authors, each with the number
//! that it has there, then the author of the redline's changes, and then the authors of the
//! comments that came from the revised document. An entry that this pass writes holds the name
//! alone. The revised document's own people part is not copied, because it may name the accounts
//! and the email addresses of its people.

use f_office_opc::{Package, write_package};

use super::{RedlineFault, package_error};
use crate::authors::AuthorOrder;
use crate::parts::PartTrees;
use crate::patch::{EditLimits, name_people, stage_of};
use crate::transaction::staged::part_changes;

/// The redline `docx` of the original `original_docx` with its authors named in its people
/// part, `track` being the author of its changes when it holds some; none when the part names
/// them already, or when the redline gives nobody a change or a comment that the original does
/// not.
///
/// # Errors
///
/// Returns [`RedlineFault`] when a package does not read, or when the redline cannot be written
/// with the part.
pub fn with_people(
    docx: &[u8],
    original_docx: &[u8],
    track: Option<&str>,
    limits: &EditLimits,
) -> Result<Option<Vec<u8>>, RedlineFault> {
    let package = Package::open(docx, &limits.package).map_err(package_error)?;
    let main = package.main_document().map_err(package_error)?;
    let original = Package::open(original_docx, &limits.package).map_err(package_error)?;
    let original_main = original.main_document().map_err(package_error)?;
    let before = authors(&original, &original_main)?;
    let after = authors(&package, &main)?;
    let mut new: Vec<&str> = track.into_iter().collect();
    for author in after.names() {
        if !before.names().contains(author) && !new.contains(&author.as_str()) {
            new.push(author);
        }
    }
    let mut stage = stage_of(&package, &limits.package.xml);
    name_people(&mut stage, (&package, &main), || before, &mut new).map_err(RedlineFault::Patch)?;
    let changes = stage.changes();
    if changes.is_empty() {
        return Ok(None);
    }
    write_package(docx, &part_changes(&changes), &limits.package)
        .map(Some)
        .map_err(RedlineFault::Write)
}

/// The authors of `package`, whose main document part is `main`, in the order of their colors.
fn authors(package: &Package, main: &str) -> Result<AuthorOrder, RedlineFault> {
    let held = package.relationships(main).map_err(package_error)?;
    let trees = &mut PartTrees::default();
    Ok(AuthorOrder::read(package, trees, main, &held.relationships))
}
