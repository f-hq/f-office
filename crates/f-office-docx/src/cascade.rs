//! The cascade of the properties of a paragraph and of a run that needs no layout: the document
//! defaults, the table style of the cell, the paragraph style, the list level and the direct
//! properties, and the character style and direct properties of a run. The layout and the reader
//! of the formatting of the blocks share it, so that both give a paragraph the same properties.

use std::num::NonZeroU32;

use crate::body::{Paragraph, Run};
use crate::numbering::Numbering;
use crate::params;
use crate::props::{Alignment, MarkChange, ParaProps, RunProps};
use crate::quirks::Quirks;
use crate::styles::{Settings, Styles, TableStyle, TableStyleOverride};

/// A list and a level of it, from 0, in which a paragraph counts.
pub(crate) type Counted = Option<(NonZeroU32, usize)>;

/// A paragraph's properties after the cascade, with the run properties that its styles give its
/// text and the list and level that number it.
#[derive(Clone, Debug)]
pub(crate) struct Cascaded {
    /// The paragraph's properties.
    pub(crate) props: ParaProps,
    /// The run properties of its text before a run's own: the document defaults, the table
    /// style and the paragraph style.
    pub(crate) run: RunProps,
    /// The list and the level that number the paragraph, if any.
    pub(crate) list: Counted,
}

/// The properties of a paragraph whose own properties are `own`, in a cell whose table style
/// gives `cell`, after the cascade of `styles`, the levels of the lists of `numbering` and the
/// table rules of `settings`. A list level's paragraph properties come after the paragraph style
/// and before the direct properties.
pub(crate) fn paragraph(
    (styles, settings, numbering): (&Styles, &Settings, &Numbering),
    own: &ParaProps,
    cell: Option<&TableStyle>,
) -> Cascaded {
    let (style_props, mut run) = styles.paragraph(own.style.as_deref(), cell);
    let mut props = style_props.clone();
    props.apply(own);
    // The list and the level may come from different layers of the cascade. A paragraph whose
    // level reads as none shows no number and takes no property of its list's levels.
    // quirk: ListLevelReading::ByOctet (src/quirks.rs)
    let numbered = props.list_place();
    let level = numbered.and_then(|(num_id, ilvl)| numbering.level(num_id, ilvl).cloned());
    if let Some(level) = level {
        // A list that the paragraph names itself puts the level after its styles. A list
        // from its style puts the level right below the style that names it.
        if own.numbering.is_some() {
            props = style_props;
            props.apply(&level.para);
        } else {
            props = styles.paragraph_with_level(own.style.as_deref(), cell, &level.para);
        }
        props.apply(own);
    }
    // A conditional table style region (`w:tblStylePr`) overrides direct default alignment
    // (`left` / `start`) when the paragraph's own style chain sets no `w:jc`.
    if let Some(region_align) = cell.and_then(|cell| cell.region_alignment)
        && own.alignment == Some(Alignment::Start)
        && !styles.paragraph_style_sets_alignment(own.style.as_deref())
    {
        props.alignment = Some(region_align);
    }
    if let Some(cell_style) = cell {
        apply_table_compat_font_size(
            (styles, settings),
            own.style.as_deref(),
            cell_style,
            (&mut props, &mut run),
        );
    }
    Cascaded {
        props,
        run,
        list: numbered,
    }
}

/// Applies Word's pre-mode-15 (`TABLE_MARK_DEFAULT_SIZE_STOP_MODE`) table-cell font-size rules
/// when `overrideTableStyleFontSizeAndJustification` is off and no derived paragraph style sets
/// `w:sz`.
fn apply_table_compat_font_size(
    (styles, settings): (&Styles, &Settings),
    style: Option<&str>,
    cell_style: &TableStyle,
    (props, run): (&mut ParaProps, &mut RunProps),
) {
    if settings.table_style_override != TableStyleOverride::Off
        || !settings.mode_rules.drops_table_mark_default_size()
        || styles.paragraph_style_overrides_normal_size(style)
    {
        return;
    }
    let default_run = (!styles.template_run_defaults()).then(|| styles.default_run());
    override_normal_table_size(styles, default_run, cell_style, run);
    drop_table_mark_default_size(default_run, cell_style, props);
}

/// Overrides `Normal`'s direct 12 pt (`TEMPLATE_FONT_SIZE`) `w:sz`/`w:szCs` with the cell's
/// resolved table-style or `docDefaults` size when a non-default table style carries non-empty
/// `w:pPr`, `w:rPr`, or `w:tblStylePr` and that effective size is not 10 pt (`DEFAULT_FONT_SIZE`).
fn override_normal_table_size(
    styles: &Styles,
    default_run: Option<&RunProps>,
    cell_style: &TableStyle,
    run: &mut RunProps,
) {
    if !cell_style.overrides_normal_size
        || styles.normal_direct_size() != Some(params::TEMPLATE_FONT_SIZE)
    {
        return;
    }
    let Some(effective_size) = cell_style
        .run
        .size
        .or_else(|| default_run.and_then(|d| d.size))
        .filter(|&size| size != params::DEFAULT_FONT_SIZE)
    else {
        return;
    };
    run.size = Some(effective_size);
    if let Some(cs) = cell_style
        .run
        .size_cs
        .or_else(|| default_run.and_then(|d| d.size_cs))
    {
        run.size_cs = Some(cs);
    }
}

/// Drops a direct `w:pPr/w:rPr/w:sz` (and matching `w:szCs`) equal to `w:docDefaults` when the
/// cell's resolved table style sets no `w:sz`.
fn drop_table_mark_default_size(
    default_run: Option<&RunProps>,
    cell_style: &TableStyle,
    props: &mut ParaProps,
) {
    if cell_style.run.size.is_some() {
        return;
    }
    let Some(default_size) = default_run.and_then(|d| d.size) else {
        return;
    };
    if props.mark.size == Some(default_size) {
        props.mark.size = None;
        if props.mark.size_cs == Some(default_size) {
            props.mark.size_cs = None;
        }
    }
}

/// The properties of `run` over `base`, the run properties of its paragraph: its character
/// style, then its own properties, each of them as the target's quirks read a computed field's
/// value.
pub(crate) fn run(styles: &Styles, quirks: &Quirks, run: &Run, base: &RunProps) -> RunProps {
    let (style, direct) = crate::layout::run_format(quirks, run);
    character(styles, base, style, &direct)
}

/// The properties of text over `base`, the run properties that its paragraph gives it: the
/// character style `style`, then its own properties `own`. A run's text and a paragraph's mark
/// take their properties so.
pub(crate) fn character(
    styles: &Styles,
    base: &RunProps,
    style: Option<&str>,
    own: &RunProps,
) -> RunProps {
    let mut props = base.clone();
    if let Some(style) = style {
        styles.apply_character(&mut props, style);
    }
    props.apply(own);
    props
}

/// The lists in which `paragraph`, numbered by `list` in its new text, counts: in the new text
/// and in the original text. A paragraph whose mark is deleted is not in the new text, and one
/// whose mark is inserted is not in the original text. In the original text, the paragraph has
/// its properties from before a tracked change of them, in a cell whose table style gives
/// `cell`. The empty paragraph that ends a section counts in no list.
pub(crate) fn counted_lists(
    styles: &Styles,
    paragraph: &Paragraph,
    cell: Option<&TableStyle>,
    list: Counted,
) -> (Counted, Counted) {
    let flags = paragraph.props.flags();
    if flags.section_end || flags.continuous_end || paragraph.props.internal.kept_continuous_end() {
        return (None, None);
    }
    let change = paragraph.props.mark_change;
    let original_list = match &paragraph.props.original {
        Some(original) => styles
            .paragraph_properties_without_list_level(original, cell)
            .list_place(),
        None => list,
    };
    let new = list.filter(|_| change != Some(MarkChange::Deleted));
    let original = original_list.filter(|_| change != Some(MarkChange::Inserted));
    (new, original)
}
