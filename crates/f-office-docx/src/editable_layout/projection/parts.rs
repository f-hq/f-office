//! The parts beside the main part that a step of the source changed or added, such as a new
//! picture, a hyperlink's relationship, the styles or the numbering: the engine reads its
//! package again with them. A step that adds pictures, changes only the main part's
//! relationships or the content types, or only adds styles or lists keeps the store of the
//! pictures, so that the pictures that both versions show stay equal, and reads again only the
//! text that the step changed, and so does a step that changes the people part, which names the
//! document's authors in the order that their colors come from, and one that changes the settings
//! only by the separators of its first note; a step that changes a picture that the engine read, changes or
//! removes a style or a list, defines a style or a list that the text named before, or changes
//! another part, such as the theme or the settings, reads the whole document again
//! and lays it out again. A step that changes a header, a footer or a note reads those again
//! ([`super::stories`]).

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use f_office_fonts::FontDb;
use f_office_opc::{Package, relationships_part};

use super::{Windows, keep_identities};
use crate::authors::AuthorPalette;
use crate::editable_layout::{
    DocFeatureFlags, EditableLayoutEngine, IncrementalEditUpdate, compute_buffer_fills,
    read_rel_target_lens, same_paragraph_blocks,
};
use crate::image_loader::PackageImageLoader;
use crate::layout::ReflowReason;
use crate::numbering::Numbering;
use crate::styles::Settings;
use crate::{ArtPictures, Error, ParsedDocx, Styles};

/// The parts beside the main part of the current version of the source, after one of its
/// steps.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PartsChange<'a> {
    /// Each part that the current version changed or added against the package that the engine
    /// opened, by its name, with its bytes.
    pub(crate) parts: &'a [(&'a str, &'a [u8])],
    /// The names of the parts that the step changed or added.
    pub(crate) changed: &'a [&'a str],
}

/// What a change of the parts beside the main part asks the engine to read again.
pub(super) enum PartsRead {
    /// No part beside the main part changed.
    Same,
    /// Only parts that the text that shows them reads again changed: pictures, the main
    /// part's relationships, the content types, or styles and list definitions that only add
    /// styles and lists.
    Alone(Box<PartsAgain>),
    /// Another part changed: the whole document, read again.
    Whole(Box<Reparsed>),
}

/// The package of a version, with the loader of its pictures, the lengths of the targets of
/// the main part's relationships, and its styles and its list definitions when the version
/// changed them.
pub(super) struct PartsAgain {
    package: Package,
    loader: Arc<PackageImageLoader>,
    lens: HashMap<String, usize>,
    styles: Option<Styles>,
    numbering: Option<Rc<Numbering>>,
    /// The settings, when the version changed them ([`ParsedDocx::settings_again`]).
    settings: Option<Settings>,
    /// The colors of the authors, when the version changed the people part.
    authors: Option<AuthorPalette>,
}

/// The whole document of a version, read again from its package.
pub(super) struct Reparsed {
    package: Package,
    parsed: ParsedDocx,
    lens: HashMap<String, usize>,
    fills: Vec<usize>,
    windows: Option<Windows>,
}

impl EditableLayoutEngine {
    /// Reads the package of the current version again with the parts of `change`, and changes
    /// nothing.
    pub(super) fn read_parts(&self, change: &PartsChange<'_>) -> Result<PartsRead, Error> {
        if change.changed.is_empty() {
            return Ok(PartsRead::Same);
        }
        let package = self
            .opened
            .with_parts(change.parts.iter().copied())
            .map_err(Error::Package)?;
        let source = &self.projection.source;
        let (styles_part, numbering_part) = (source.styles_part(), source.numbering_part());
        let people_part = source.people_part();
        let settings_part = source.settings_part();
        let named = |part: &Option<String>, name: &str| {
            part.as_deref().is_some_and(|part| {
                part.trim_start_matches('/')
                    .eq_ignore_ascii_case(name.trim_start_matches('/'))
            })
        };
        let changed = |part: &Option<String>| change.changed.iter().any(|name| named(part, name));
        let settings = if changed(&settings_part) {
            self.parsed.settings_again(&package, source)?
        } else {
            None
        };
        let alone = change.changed.iter().all(|name| {
            self.reads_alone(&package, name)
                || source.holds_story(name)
                || (settings.is_some() && named(&settings_part, name))
                || named(&styles_part, name)
                || named(&numbering_part, name)
                || named(&people_part, name)
        });
        let loader = self.parsed.image_loader.with_package(&package);
        let styles = changed(&styles_part).then(|| self.added_styles());
        let numbering = match &numbering_part {
            Some(name) if changed(&numbering_part) => {
                Some(self.added_numbering((&package, &loader), name)?)
            }
            _ => None,
        };
        let refused = matches!(styles, Some(None)) || matches!(numbering, Some(None));
        if !alone || refused {
            return Ok(PartsRead::Whole(Box::new(self.reparse(&package)?)));
        }
        let lens = read_rel_target_lens(&package, &self.parsed.main)?;
        Ok(PartsRead::Alone(Box::new(PartsAgain {
            package,
            loader,
            lens,
            styles: styles.flatten(),
            numbering: numbering.flatten(),
            settings,
            authors: changed(&people_part)
                .then(|| source.people())
                .flatten()
                .map(|people| self.parsed.authors.with_people(people)),
        })))
    }

    /// The styles of the current version of the source, as its reader read them, when they only
    /// add styles to the engine's ([`Styles::only_add_to`]), with the lookups that did not find
    /// a style in the engine's.
    fn added_styles(&self) -> Option<Styles> {
        let styles = self.projection.source.styles()?;
        styles.only_add_to(&self.parsed.styles).then(|| {
            let styles = styles.clone();
            styles.take_missed(&self.parsed.styles);
            styles
        })
    }

    /// The list definitions of the current version of the source, as its reader read them from
    /// the numbering part `name` of `package` with the images of its picture bullets through
    /// `loader`, when they only add lists to the engine's ([`Numbering::only_add_to`]), with the
    /// lookups that the engine's did not answer from its part.
    fn added_numbering(
        &self,
        (package, loader): (&Package, &Arc<PackageImageLoader>),
        name: &str,
    ) -> Result<Option<Rc<Numbering>>, Error> {
        let Some(numbering) = self.projection.source.numbering() else {
            return Ok(None);
        };
        if !numbering.only_add_to(&self.parsed.numbering) {
            return Ok(None);
        }
        let mut numbering = numbering.clone();
        self.parsed
            .bullet_images_again((package, loader), name, &mut numbering)?;
        numbering.take_missed(&self.parsed.numbering);
        Ok(Some(Rc::new(numbering)))
    }

    /// Whether the part `name`, which a step changed, is read again with the blocks that show
    /// it: a picture of the main part in `package` or in the engine's package that the engine
    /// did not read, the main part's relationships, or the content types.
    fn reads_alone(&self, package: &Package, name: &str) -> bool {
        let name = name.trim_start_matches('/');
        if self.parsed.image_loader.holds(name) {
            return false;
        }
        let main = &self.parsed.main;
        let picture = |package: &Package| {
            package.relationships(main).is_ok_and(|read| {
                read.relationships.iter().any(|relationship| {
                    relationship.rel_type.ends_with("/image")
                        && relationship.target.eq_ignore_ascii_case(name)
                })
            })
        };
        name.eq_ignore_ascii_case(&relationships_part(main))
            || name.eq_ignore_ascii_case("[Content_Types].xml")
            || picture(package)
            || picture(&self.package)
    }

    /// The whole document of the current version, read again from `package` with the source's
    /// main part, with where its blocks come from in the source. The body is read from the
    /// source's own elements: the bytes written for `package` have other places than the bytes
    /// as opened, in which the source looks up an element that a reader found by its place.
    pub(super) fn reparse(&self, package: &Package) -> Result<Reparsed, Error> {
        let part = self.projection.source.main();
        let main = part.to_bytes();
        let package = package
            .with_parts([(self.parsed.main.as_str(), main.as_slice())])
            .map_err(Error::Package)?;
        let ids = self.parsed.paragraph_ids.after();
        let mut parsed = ParsedDocx::parse_with_ids(&package, &self.options, &self.profile, ids)?;
        let source = &self.projection.source;
        parsed.sections =
            parsed.sections_again(&package, &parsed.body.sections, source.story_trees())?;
        let (notes, endnotes) = parsed.notes_again(&package, source.story_trees())?;
        (parsed.notes, parsed.endnotes) = (Rc::new(notes), Rc::new(endnotes));
        let root = part.root_element().map_err(Error::Xml)?;
        let document = part.document_of(root).map_err(Error::Xml)?;
        parsed.body = parsed.read_body_again(&package, document)?.body;
        // A paragraph that both readings hold is the same paragraph for the pages that stay.
        keep_identities(part, &self.parsed.body.blocks, &mut parsed.body.blocks);
        self.projection
            .collapsed
            .hide(part, &mut parsed.body.blocks);
        let lens = read_rel_target_lens(&package, &parsed.main)?;
        let fills = compute_buffer_fills(&mut parsed.body.blocks, parsed.reader, &lens);
        let windows = self.projection.windows_of(&parsed);
        Ok(Reparsed {
            package,
            parsed,
            lens,
            fills,
            windows,
        })
    }

    /// Puts the parts `again` in place, and gives back those that they replaced.
    pub(super) fn swap_parts(&mut self, again: PartsAgain) -> PartsAgain {
        PartsAgain {
            package: std::mem::replace(&mut self.package, again.package),
            loader: std::mem::replace(&mut self.parsed.image_loader, again.loader),
            lens: std::mem::replace(&mut self.rel_target_lens, again.lens),
            styles: again
                .styles
                .map(|styles| std::mem::replace(&mut self.parsed.styles, styles)),
            numbering: again
                .numbering
                .map(|numbering| std::mem::replace(&mut self.parsed.numbering, numbering)),
            settings: again
                .settings
                .map(|settings| std::mem::replace(&mut self.parsed.settings, settings)),
            authors: again
                .authors
                .map(|authors| std::mem::replace(&mut self.parsed.authors, authors)),
        }
    }

    /// Puts the whole document read again, `whole`, in place, and lays it out again: with a
    /// viewport horizon, through the page after it. The paragraphs after that page wait for the
    /// tail reflow, whose steps lay out every one of them. While they wait, the cached pages
    /// after the pause stay; when the paragraphs from there on are other ones than before, as
    /// after a change of the markup mode that hides a deleted paragraph, a document that opens
    /// in steps lays out as when it opens, with no page after the pause.
    pub(super) fn put_reparsed(
        &mut self,
        whole: Reparsed,
        (fonts, art): (&FontDb, &ArtPictures),
    ) -> IncrementalEditUpdate {
        let (old, new) = (&self.parsed.body.blocks, &whole.parsed.body.blocks);
        let same = same_paragraph_blocks(old, new);
        let first_same = old.len() - same;
        let block_delta =
            isize::try_from(new.len()).unwrap_or(0) - isize::try_from(old.len()).unwrap_or(0);
        self.package = whole.package;
        self.doc_flags = DocFeatureFlags::of(&whole.parsed, &[&whole.parsed.body.blocks]);
        self.parsed = whole.parsed;
        self.rel_target_lens = whole.lens;
        self.buffer_fills = whole.fills;
        self.projection.windows = whole.windows;
        self.html_divs_cache = None;
        let Some(last_shown) = self.viewport_horizon else {
            return self.run_full_layout(ReflowReason::Document, (fonts, art));
        };
        if !self.starts_by_page_after(last_shown, first_same) && self.opens_in_steps() {
            self.forget_layout();
            return self.open_in_steps(last_shown, (fonts, art));
        }
        self.reflow_from_body_start((same, block_delta), (fonts, art))
    }

    /// Whether the body block `block` starts on a cached page through the page after
    /// `last_shown`, so that a reflow from the body's start can pause right after that page.
    fn starts_by_page_after(&self, last_shown: usize, block: usize) -> bool {
        let next = self.checkpoints.get(last_shown.saturating_add(2));
        next.is_none_or(|checkpoint| block <= checkpoint.place().block)
    }
}
