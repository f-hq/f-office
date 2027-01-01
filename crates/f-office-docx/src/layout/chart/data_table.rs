//! Chart data tables (`c:dTable`, ECMA-376 Part 1, 21.2.2.54) drawn directly beneath the plot
//! area of column, line, and combination charts on targets with `ChartPlotArea::FontLines`.
//!
//! A data table replaces the category axis labels with a header row (`LabelLines::band()` tall)
//! holding each category name centered in its band, with one more such row for each outer level of
//! the categories, followed by one row per series
//! (`lines.line + CHART_DATA_TABLE_ROW_PAD` tall) holding an optional legend key swatch, the
//! series name in the left stub, and each category's formatted value centered under its column.

use f_office_paint::{Item, Rgb};
use f_office_units::{Edges, Length};

use super::labels::written_plain_text;
use super::legend::{KeyFill, Keys};
use super::wrap::{WrapOutcome, WrapRules, wrap_text};
use super::{LabelLines, ValueAxis, ValueLabelSide, vertical_value_label_side};
use crate::chart::{
    BarStacking, ChartGroup, Columns, DataTable, LabelFormat, LegendPlace, PlotPlace, Series,
};
use crate::layout::Layout;
use crate::params::{
    CHART_DATA_TABLE_BOTTOM, CHART_DATA_TABLE_KEY_OFFSET, CHART_DATA_TABLE_LEFT,
    CHART_DATA_TABLE_MANUAL_LEFT, CHART_DATA_TABLE_MID_SHIFT, CHART_DATA_TABLE_NO_KEY_LEFT,
    CHART_DATA_TABLE_ROW_PAD, CHART_DATA_TABLE_STUB_RIGHT, CHART_LEGEND_KEY,
    CHART_LINES_LABEL_START, CHART_LINES_OUTER_GAP, CHART_PLOT_RIGHT, TEXT_BOX_INSETS,
};
use crate::props::RunProps;

/// Whether a data table's series-name stub is uncapped or capped by an `outer` manual plot box.
#[derive(Clone, Copy)]
enum StubCap {
    Uncapped,
    Capped(Length),
}

impl StubCap {
    fn as_option(self) -> Option<Length> {
        match self {
            Self::Uncapped => None,
            Self::Capped(cap) => Some(cap),
        }
    }
}

/// One name in the header of a data table.
struct HeaderCell {
    /// The categories over which the name stands, from the first to the one after the last.
    span: (usize, usize),
    /// The name's lines.
    lines: Vec<String>,
}

/// A name in a row of a data table's header with the categories over which it stands, from the first
/// to the one after the last.
type HeaderName = ((usize, usize), String);

/// One row in the header of a data table: the names of the categories, or of the groups of one
/// outer level ([`crate::chart::CategoryLevels`]).
pub(super) struct HeaderRow {
    /// The row's height: a band, and a line with its leading for each line beyond the first of its
    /// tallest name.
    height: Length,
    /// The row's names.
    cells: Vec<HeaderCell>,
}

impl HeaderRow {
    /// The lines of the row's tallest name, at least one.
    fn line_count(&self) -> usize {
        let tallest = self.cells.iter().map(|cell| cell.lines.len()).max();
        tallest.unwrap_or(1).max(1)
    }

    /// Puts the row's names in the order of `count` reversed categories, from the left.
    fn reverse(&mut self, count: usize) {
        self.cells.reverse();
        for HeaderCell { span, .. } in &mut self.cells {
            *span = (count.saturating_sub(span.1), count.saturating_sub(span.0));
        }
    }

    /// Whether an upright border stands in the row at the left edge of the category `edge`.
    fn parts_at(&self, edge: usize) -> bool {
        self.cells
            .iter()
            .any(|cell| cell.span.0 == edge || cell.span.1 == edge)
    }
}

/// Measured vertical and stub-width geometry of a chart's data table.
pub(super) struct DataTableMetrics {
    /// Metrics of the data table's font face.
    pub(super) lines: LabelLines,
    /// The rows of the header, the one of the categories first and the outermost level last.
    pub(super) header: Vec<HeaderRow>,
    /// Height of the header's rows together.
    pub(super) header_height: Length,
    /// Height of each series data row (`stub_lines * lines.line + CHART_DATA_TABLE_ROW_PAD`).
    pub(super) row_height: Length,
    /// Combined height of the header row and all series rows.
    pub(super) total_height: Length,
    /// Kind of legend key swatch (`Squares` or `Lines`).
    pub(super) key_kind: Keys,
    /// Square key side (`CHART_LEGEND_KEY` of the table's win line).
    pub(super) key_side: Length,
    /// Horizontal offset from the stub's left border to the start of each series name.
    pub(super) name_inset: Length,
    /// Width of the series-name stub from its left border to `plot.left`.
    pub(super) stub_width: Length,
    /// Wrap width for series names when `outer` manual plot layout caps the stub width.
    pub(super) stub_wrap_limit: Option<Length>,
}

impl DataTableMetrics {
    /// The height of the row of the categories when no name in it has more than `most` lines.
    fn categories_of_lines(&self, most: usize) -> Option<Length> {
        let lines = self.header.first().map_or(1, HeaderRow::line_count);
        header_row_height(self.lines, lines.min(most))
    }
}

/// The height of a row of the header whose tallest name has `count` lines of `lines`: a band, and
/// a line with its leading for each line beyond the first.
fn header_row_height(lines: LabelLines, count: usize) -> Option<Length> {
    let extra = i64::try_from(count.saturating_sub(1)).ok()?;
    Some(lines.band() + lines.single_line.checked_mul(extra)?)
}

/// Shared per-table paint settings passed to each series row painter.
struct RowPaintContext<'a> {
    props: RunProps,
    color: Rgb,
    down: Length,
    key_left: Length,
    name_x: Length,
    format: &'a LabelFormat,
    span: (Length, Length),
    categories: i64,
    /// Whether the last category stands at the left.
    reversed: bool,
}

impl Layout<'_> {
    /// Measures the row heights, key area, and series-name stub width of `table`.
    ///
    /// When `names_width` ([`Self::data_table_names_width`]) is given, the names of the header wrap
    /// to their categories' share of it, and a row grows by one line height for each wrapped line
    /// beyond the first.
    pub(super) fn data_table_metrics(
        &mut self,
        chart: &Columns,
        table: &DataTable,
        names_width: Option<Length>,
    ) -> Option<DataTableMetrics> {
        self.data_table_metrics_capped(chart, table, names_width, None)
    }

    /// Measures `table`, optionally capping its series-name stub width to `stub_cap` (used under
    /// manual `outer` plot layout, where Word caps the stub to `outer.left - frame.left` and wraps
    /// over-wide series names across lines).
    pub(super) fn data_table_metrics_capped(
        &mut self,
        chart: &Columns,
        table: &DataTable,
        names_width: Option<Length>,
        stub_cap: Option<Length>,
    ) -> Option<DataTableMetrics> {
        let props = data_table_props(table);
        let lines = self.lines_of(&props)?;
        let header = self.data_table_header(chart, (&props, lines), names_width)?;
        let header_height = header
            .iter()
            .fold(Length::ZERO, |height, row| height + row.height);
        let key_kind = Keys::of(chart);
        let key_side = lines.of_line(CHART_LEGEND_KEY)?;
        let name_inset = if table.keys {
            CHART_DATA_TABLE_KEY_OFFSET + key_side.div_toward_zero(2) + key_kind.lead(key_side)
        } else {
            CHART_DATA_TABLE_NO_KEY_LEFT
        };
        let (stub_width, stub_wrap_limit, stub_lines) =
            self.resolve_stub_width(chart, &props, name_inset, stub_cap)?;
        let row_height =
            lines.line.checked_mul(i64::try_from(stub_lines).ok()?)? + CHART_DATA_TABLE_ROW_PAD;
        let series_count = i64::try_from(chart.series.len()).ok()?;
        let total_height = header_height + row_height.checked_mul(series_count)?;
        Some(DataTableMetrics {
            lines,
            header,
            header_height,
            row_height,
            total_height,
            key_kind,
            key_side,
            name_inset,
            stub_width,
            stub_wrap_limit,
        })
    }

    /// Computes `(stub_width, stub_wrap_limit, max_stub_lines)` for a data table's series stub,
    /// capping and wrapping series names when `stub_cap` is narrower than the natural stub width.
    fn resolve_stub_width(
        &mut self,
        chart: &Columns,
        props: &RunProps,
        name_inset: Length,
        stub_cap: Option<Length>,
    ) -> Option<(Length, Option<Length>, usize)> {
        let widest = chart
            .series
            .iter()
            .map(|one| {
                one.name
                    .as_deref()
                    .map_or(Length::ZERO, |name| self.text_width(props, name))
            })
            .max()
            .unwrap_or(Length::ZERO);
        let raw_stub = name_inset + widest + CHART_DATA_TABLE_STUB_RIGHT;
        match stub_cap {
            Some(cap) if cap > Length::ZERO && raw_stub > cap => {
                let limit = (cap - name_inset - CHART_DATA_TABLE_KEY_OFFSET).max(Length::ZERO);
                let count = self.data_table_stub_lines(chart, props, limit)?;
                Some((cap, Some(limit), count))
            }
            _ => Some((raw_stub, None, 1)),
        }
    }

    /// Maximum wrapped line count across all series names inside a capped stub width `limit`.
    fn data_table_stub_lines(
        &mut self,
        chart: &Columns,
        props: &RunProps,
        limit: Length,
    ) -> Option<usize> {
        let mut most = 1usize;
        for one in &chart.series {
            let Some(name) = one.name.as_deref().filter(|s| !s.is_empty()) else {
                continue;
            };
            let wrapped = self.wrap_stub_name(props, limit, name)?;
            most = most.max(wrapped.len());
        }
        Some(most)
    }

    /// Wraps a series name inside a capped data-table stub width `limit`.
    fn wrap_stub_name(
        &mut self,
        props: &RunProps,
        limit: Length,
        name: &str,
    ) -> Option<Vec<String>> {
        if limit <= Length::ZERO {
            return Some(vec![name.to_owned()]);
        }
        let WrapOutcome::Lines(wrapped) =
            wrap_text(name, limit, WrapRules::DATA_TABLE_HEADER, |s| {
                self.chart_text(props, s).map(|shaped| shaped.width())
            })?
        else {
            return Some(vec![name.to_owned()]);
        };
        if wrapped.lines.is_empty() {
            Some(vec![name.to_owned()])
        } else {
            Some(wrapped.lines)
        }
    }

    /// Paints the chart's data table (grid borders, legend keys, category headers, series names,
    /// and formatted data values) directly beneath `plot` inside `frame`.
    pub(super) fn paint_data_table(
        &mut self,
        chart: &Columns,
        table: &DataTable,
        (axis, plot): (&ValueAxis, Edges<Length>),
        frame: Edges<Length>,
    ) -> Option<Vec<Item>> {
        let stub_cap = self.data_table_stub_cap(chart, frame)?;
        let labels = self.data_table_label_room(chart, axis)?;
        let names_width = self.data_table_names_width(chart, table, (plot, labels), frame)?;
        let metrics =
            self.data_table_metrics_capped(chart, table, Some(names_width), stub_cap.as_option())?;
        let is_3d = matches!(chart.group, ChartGroup::Columns3D { .. });
        let stub_left = self.data_table_stub_left(chart, is_3d, metrics.stub_width, plot, frame)?;
        let first_row_top = plot.bottom + metrics.header_height;
        let table_bottom = plot.bottom + metrics.total_height;
        let mut items = Vec::new();
        self.push_data_table_borders(
            chart,
            table,
            &metrics,
            (plot, stub_left, first_row_top, table_bottom),
            !is_3d,
            &mut items,
        )?;
        self.push_data_table_header(chart, table, &metrics, plot, &mut items)?;
        self.push_data_table_rows(
            chart,
            table,
            &metrics,
            (plot, stub_left, first_row_top),
            &mut items,
        )?;
        Some(items)
    }

    /// Optional stub-width cap for a data table (`outer.left - frame.left` under manual `outer`
    /// plot layout, else [`StubCap::Uncapped`]).
    fn data_table_stub_cap(&mut self, chart: &Columns, frame: Edges<Length>) -> Option<StubCap> {
        match chart.plot_place {
            PlotPlace::Manual(layout) if !layout.inner => {
                let outer = self.resolve_plot_box(chart, layout.edges, frame)?;
                Some(StubCap::Capped((outer.left - frame.left).max(Length::ZERO)))
            }
            _ => Some(StubCap::Uncapped),
        }
    }

    /// Left border x coordinate of a data table's series-name stub.
    fn data_table_stub_left(
        &mut self,
        chart: &Columns,
        is_3d: bool,
        stub_width: Length,
        plot: Edges<Length>,
        frame: Edges<Length>,
    ) -> Option<Length> {
        if is_3d || chart.plot_place != PlotPlace::Automatic {
            return Some(plot.left - stub_width);
        }
        let left_legend = if chart.legend_reserves_room() && chart.legend == Some(LegendPlace::Left)
        {
            let legend_lines = self.legend_lines(chart)?;
            self.side_legend(chart, legend_lines, frame)?
        } else {
            Length::ZERO
        };
        Some((frame.left + CHART_DATA_TABLE_LEFT + left_legend).min(plot.left))
    }

    /// Appends outline, interior horizontal, and interior vertical border segments of `table`.
    fn push_data_table_borders(
        &self,
        chart: &Columns,
        table: &DataTable,
        metrics: &DataTableMetrics,
        (plot, stub_left, first_row_top, table_bottom): (Edges<Length>, Length, Length, Length),
        draw_top: bool,
        items: &mut Vec<Item>,
    ) -> Option<()> {
        let border = &table.border;
        if table.borders.outline {
            self.push_data_table_outline(
                border,
                draw_top,
                (plot, stub_left, first_row_top, table_bottom),
                items,
            );
        }
        if table.borders.horz {
            for index in 1..chart.series.len() {
                let y =
                    first_row_top + metrics.row_height.checked_mul(i64::try_from(index).ok()?)?;
                items.extend(self.chart_rule(border, (stub_left, plot.right), y));
            }
        }
        if table.borders.vert {
            self.push_inner_uprights(chart, table, metrics, (plot, table_bottom), items)?;
        }
        Some(())
    }

    /// Appends the upright borders of `table` between its categories, from the plot area `plot` to
    /// the table's bottom `table_bottom`, without the parts inside a group of the header.
    fn push_inner_uprights(
        &self,
        chart: &Columns,
        table: &DataTable,
        metrics: &DataTableMetrics,
        (plot, table_bottom): (Edges<Length>, Length),
        items: &mut Vec<Item>,
    ) -> Option<()> {
        let count = i64::try_from(chart.categories).ok()?;
        let span = plot.right - plot.left;
        for edge in 1..chart.categories {
            let across = span.checked_mul(i64::try_from(edge).ok()?)?;
            let x = self.device.snap(plot.left + across.div_toward_zero(count));
            for run in upright_runs(metrics, edge, (plot.bottom, table_bottom)) {
                items.extend(self.chart_upright(&table.border, run, x));
            }
        }
        Some(())
    }

    /// Appends the outer boundary plus header/series and stub/data dividers of a data table.
    fn push_data_table_outline(
        &self,
        border: &f_office_drawingml::shape::ShapeLook,
        draw_top: bool,
        (plot, stub_left, first_row_top, table_bottom): (Edges<Length>, Length, Length, Length),
        items: &mut Vec<Item>,
    ) {
        if draw_top {
            items.extend(self.chart_rule(border, (plot.left, plot.right), plot.bottom));
        }
        items.extend(self.chart_rule(border, (stub_left, plot.right), first_row_top));
        items.extend(self.chart_rule(border, (stub_left, plot.right), table_bottom));
        items.extend(self.chart_upright(border, (first_row_top, table_bottom), stub_left));
        items.extend(self.chart_upright(border, (plot.bottom, table_bottom), plot.left));
        items.extend(self.chart_upright(border, (plot.bottom, table_bottom), plot.right));
    }

    /// The rows of the header of `chart`'s data table in the text `props` with the lines `lines`: the
    /// names of the categories, and under them the groups of each outer level, which
    /// `c:noMultiLvlLbl` does not flatten here. The names wrap in `names_width`
    /// ([`Self::data_table_row`]), or stay on one line without it.
    fn data_table_header(
        &mut self,
        chart: &Columns,
        (props, lines): (&RunProps, LabelLines),
        names_width: Option<Length>,
    ) -> Option<Vec<HeaderRow>> {
        let categories = (0..chart.categories)
            .map(|cat| ((cat, cat + 1), category_header_text(chart, cat)))
            .collect();
        let mut levels: Vec<Vec<HeaderName>> = vec![categories];
        if let Some(outer) = &chart.category_levels {
            levels.extend((1..outer.levels.len()).map(|level| {
                outer
                    .spans(level, chart.categories)
                    .into_iter()
                    .map(|(start, end, name)| {
                        let end = outer.outer_start(level, (start, end)).unwrap_or(end);
                        ((start, end), name.to_owned())
                    })
                    .collect()
            }));
        }
        let mut rows = Vec::with_capacity(levels.len());
        for names in levels {
            let cells = match names_width {
                Some(width) => self.data_table_row(chart, props, names, width)?,
                None => one_line_cells(names),
            };
            let mut row = HeaderRow {
                height: Length::ZERO,
                cells,
            };
            row.height = header_row_height(lines, row.line_count())?;
            if chart.axis_forms.is_reversed() {
                row.reverse(chart.categories);
            }
            rows.push(row);
        }
        Some(rows)
    }

    /// The names of one row in the header of `chart`'s data table, broken as Word breaks them in
    /// `names_width`. Each name has its categories' share of it. Where a word is wider than its
    /// share, each name of the row has the width divided by the number of names instead, times its
    /// categories. The names then stay on one line where no word is wider than this either, and
    /// else a word that is breaks between its letters. In a row in which each category has a name
    /// of its own, both shares are the same.
    fn data_table_row(
        &mut self,
        chart: &Columns,
        props: &RunProps,
        names: Vec<HeaderName>,
        names_width: Length,
    ) -> Option<Vec<HeaderCell>> {
        let mut shares = (names_width, i64::try_from(chart.categories.max(1)).ok()?);
        if self.has_wide_word(props, &names, shares)? {
            shares = (names_width, i64::try_from(names.len()).ok()?);
            if !self.has_wide_word(props, &names, shares)? {
                return Some(one_line_cells(names));
            }
        }
        let mut cells = Vec::with_capacity(names.len());
        for (span, name) in names {
            let limit = span_share(shares, span)?;
            let lines = self.wrap_data_table_name(props, limit, &name)?;
            cells.push(HeaderCell { span, lines });
        }
        Some(cells)
    }

    /// Whether a word of `names` is wider than its categories' share of the width and count
    /// `shares`.
    fn has_wide_word(
        &mut self,
        props: &RunProps,
        names: &[HeaderName],
        shares: (Length, i64),
    ) -> Option<bool> {
        for (span, name) in names {
            let limit = span_share(shares, *span)?;
            let wrapped = wrap_text(name, limit, WrapRules::DATA_TABLE_WORDS, |s| {
                self.chart_text(props, s).map(|shaped| shaped.width())
            })?;
            if wrapped == WrapOutcome::Wider {
                return Some(true);
            }
        }
        Some(false)
    }

    /// The lines of `name` in a data table's header, at most `limit` wide.
    fn wrap_data_table_name(
        &mut self,
        props: &RunProps,
        limit: Length,
        name: &str,
    ) -> Option<Vec<String>> {
        if name.is_empty() {
            return Some(Vec::new());
        }
        let WrapOutcome::Lines(wrapped) =
            wrap_text(name, limit, WrapRules::DATA_TABLE_HEADER, |s| {
                self.chart_text(props, s).map(|shaped| shaped.width())
            })?
        else {
            return None;
        };
        Some(wrapped.lines)
    }

    /// The width that the value labels of `axis` and their gap take at the left of the plot area
    /// of `chart`, none where the labels do not stand there.
    pub(super) fn data_table_label_room(
        &mut self,
        chart: &Columns,
        axis: &ValueAxis,
    ) -> Option<Length> {
        if vertical_value_label_side(chart) == ValueLabelSide::LeftEdge {
            self.left_labels_room(chart, axis)
        } else {
            Some(Length::ZERO)
        }
    }

    /// The width that the names in the header of `table` share between the categories over the plot
    /// area `plot`, whose value labels at the left take `labels`: the width of the plot area
    /// as it is without the table, less the table's stub and [`CHART_DATA_TABLE_MANUAL_LEFT`].
    ///
    /// An `inner` manual plot area is itself the area without the table, unless Word moves an edge
    /// for the table ([`Self::moves_for_data_table`]); then the names take the width that they
    /// have in an `outer` one. 3-D columns have a width of their own ([`names_width_3d`]).
    pub(super) fn data_table_names_width(
        &mut self,
        chart: &Columns,
        table: &DataTable,
        (plot, labels): (Edges<Length>, Length),
        frame: Edges<Length>,
    ) -> Option<Length> {
        if chart.group.is_3d() {
            return names_width_3d(chart, plot);
        }
        let cap = self.data_table_stub_cap(chart, frame)?.as_option();
        let stub = self
            .data_table_metrics_capped(chart, table, None, cap)?
            .stub_width;
        let without = match chart.plot_place {
            PlotPlace::Automatic => plot.right - self.data_table_free_left(chart, labels, frame)?,
            PlotPlace::Manual(layout) => {
                let written = self.resolve_plot_box(chart, layout.edges, frame)?;
                let width = written.right - written.left;
                if !layout.inner {
                    width - CHART_LINES_OUTER_GAP - labels
                } else if self.moves_for_data_table(chart, table, (written, plot, labels), frame)? {
                    width + stub + CHART_DATA_TABLE_MANUAL_LEFT - CHART_LINES_OUTER_GAP - labels
                } else {
                    width
                }
            }
            PlotPlace::Other => plot.right - plot.left,
        };
        Some((without - stub - CHART_DATA_TABLE_MANUAL_LEFT).max(Length::ZERO))
    }

    /// The left edge of the automatic plot area of `chart` as it is without its data table, whose
    /// value labels at the left take `labels`.
    fn data_table_free_left(
        &mut self,
        chart: &Columns,
        labels: Length,
        frame: Edges<Length>,
    ) -> Option<Length> {
        let start = if labels > Length::ZERO {
            CHART_LINES_LABEL_START + labels
        } else {
            CHART_PLOT_RIGHT
        };
        let (title, _) = self.axis_title_rooms(chart, frame)?;
        let legend = if chart.legend_reserves_room() && chart.legend == Some(LegendPlace::Left) {
            let lines = self.legend_lines(chart)?;
            self.side_legend(chart, lines, frame)?
        } else {
            Length::ZERO
        };
        Some(frame.left + start + title + legend)
    }

    /// Whether Word moves an edge of the `inner` manual plot area `written` of `chart` for its data
    /// table: `plot` already has another left or right edge, the table with the names in the
    /// written width ends below `frame`, or the longest word of the last name would reach past the
    /// frame's right edge ([`last_name_end`]). The value labels at the left take `labels`.
    fn moves_for_data_table(
        &mut self,
        chart: &Columns,
        table: &DataTable,
        (written, plot, labels): (Edges<Length>, Edges<Length>, Length),
        frame: Edges<Length>,
    ) -> Option<bool> {
        if (plot.left, plot.right) != (written.left, written.right) {
            return Some(true);
        }
        if self
            .data_table_lift(chart, table, written, frame)?
            .is_some()
        {
            return Some(true);
        }
        let Some(last) = chart.categories.checked_sub(1) else {
            return Some(false);
        };
        let props = data_table_props(table);
        let longest = category_header_text(chart, last)
            .split(' ')
            .map(|word| self.text_width(&props, word))
            .max()
            .unwrap_or(Length::ZERO);
        let stub = self.data_table_metrics(chart, table, None)?.stub_width;
        let free =
            written.left - stub - CHART_DATA_TABLE_MANUAL_LEFT + CHART_LINES_OUTER_GAP + labels;
        let end = last_name_end(chart, longest, (free, written.right))?;
        Some(end > frame.right)
    }

    /// How far Word lifts the `inner` manual plot area `plot` for its data table `table` when the
    /// table, with its names in the width of that area, ends below `frame`, or no lift for a table
    /// that ends inside it.
    ///
    /// Word first gives the names of the categories only as many lines as let their row end
    /// [`CHART_LINES_OUTER_GAP`] above the frame's bottom, but at least one, and lifts the area by
    /// what the table then has below the frame.
    #[expect(
        clippy::option_option,
        reason = "outside: not measured; inside: no lift"
    )]
    fn data_table_lift(
        &mut self,
        chart: &Columns,
        table: &DataTable,
        plot: Edges<Length>,
        frame: Edges<Length>,
    ) -> Option<Option<Length>> {
        let base = self.data_table_metrics(chart, table, None)?;
        let width = plot.right - plot.left - base.stub_width - CHART_DATA_TABLE_MANUAL_LEFT;
        let whole = self.data_table_metrics(chart, table, Some(width.max(Length::ZERO)))?;
        let below = frame.bottom - plot.bottom;
        if whole.total_height <= below {
            return Some(None);
        }
        let most = whole.header.first().map_or(1, HeaderRow::line_count);
        let mut categories = whole.categories_of_lines(1)?;
        for lines in 2..=most {
            let taller = whole.categories_of_lines(lines)?;
            if taller + CHART_LINES_OUTER_GAP > below {
                break;
            }
            categories = taller;
        }
        let rest = whole.total_height - whole.categories_of_lines(most)?;
        Some(Some((categories + rest - below).max(Length::ZERO)))
    }

    /// The `inner` manual plot area `plot` of the flat `chart`, whose value labels at the left take
    /// `labels` and which begins at `highest` at most, moved as Word moves it for its data table
    /// ([`Self::moves_for_data_table`]). It goes left until the last name fits into `frame`, but no
    /// further than the table's stub allows, and is narrower where that does not do. Over a table
    /// that would end below the frame it goes up ([`Self::data_table_lift`]), but not above
    /// `highest`, and it ends where the table reaches the frame's bottom.
    pub(super) fn plot_over_data_table(
        &mut self,
        chart: &Columns,
        (mut plot, labels, highest): (Edges<Length>, Length, Length),
        frame: Edges<Length>,
    ) -> Option<Edges<Length>> {
        let (Some(table), PlotPlace::Manual(layout), false) = (
            chart.data_table.as_deref(),
            chart.plot_place,
            chart.group.is_3d(),
        ) else {
            return Some(plot);
        };
        let written = self.resolve_plot_box(chart, layout.edges, frame)?;
        if !self.moves_for_data_table(chart, table, (written, plot, labels), frame)? {
            return Some(plot);
        }
        let raised = self.data_table_lift(chart, table, plot, frame)?;
        let names_width = self.data_table_names_width(chart, table, (plot, labels), frame)?;
        let metrics = self.data_table_metrics(chart, table, Some(names_width))?;
        let taken = metrics.stub_width + CHART_DATA_TABLE_MANUAL_LEFT;
        let beside = taken - CHART_LINES_OUTER_GAP - labels;
        let last = self.last_name_width(table, &metrics);
        let end = last_name_end(chart, last, (plot.left - beside, plot.right))?;
        let left = (plot.left - (end - frame.right).max(Length::ZERO))
            .max((frame.left + taken).min(plot.left));
        plot.right -= plot.left - left;
        plot.left = left;
        let across = (plot.left - beside, plot.right);
        plot.right = right_for_last_name(chart, last, (across, frame.right))?;
        if let Some(up) = raised {
            plot.top = (plot.top - up).max(highest.min(plot.top));
            plot.bottom = frame.bottom - metrics.total_height;
        }
        Some(plot)
    }

    /// The width of the widest line of the last name in the first row of the header `metrics` of
    /// `table`.
    pub(super) fn last_name_width(
        &mut self,
        table: &DataTable,
        metrics: &DataTableMetrics,
    ) -> Length {
        let props = data_table_props(table);
        let last = metrics.header.first().and_then(|row| row.cells.last());
        last.into_iter()
            .flat_map(|cell| &cell.lines)
            .map(|line| self.text_width(&props, line))
            .max()
            .unwrap_or(Length::ZERO)
    }

    /// Appends the names of the header of `table`, each centered over its categories.
    fn push_data_table_header(
        &mut self,
        chart: &Columns,
        table: &DataTable,
        metrics: &DataTableMetrics,
        plot: Edges<Length>,
        items: &mut Vec<Item>,
    ) -> Option<()> {
        let count = i64::try_from(chart.categories).ok()?;
        if count <= 0 {
            return Some(());
        }
        let props = data_table_props(table);
        let color = self.label_color(table.text_fill.as_ref());
        let is_3d = chart.group.is_3d();
        let value_baseline = metrics.lines.value_baseline()?;
        let mut top = plot.bottom;
        for row in &metrics.header {
            for HeaderCell { span, lines } in &row.cells {
                if lines.is_empty() {
                    continue;
                }
                let first_baseline = header_first_baseline(
                    is_3d,
                    (top, row.height),
                    metrics.lines,
                    value_baseline,
                    lines.len(),
                )?;
                let center = span_center((plot.left, plot.right), count, *span)?;
                self.push_header_lines(
                    &props,
                    color,
                    lines,
                    (center, first_baseline, metrics.lines.single_line),
                    items,
                )?;
            }
            top += row.height;
        }
        Some(())
    }

    /// Appends each non-empty wrapped line of one data-table category header centered on `center`.
    fn push_header_lines(
        &mut self,
        props: &RunProps,
        color: Rgb,
        lines: &[String],
        (center, first_baseline, line_step): (Length, Length, Length),
        items: &mut Vec<Item>,
    ) -> Option<()> {
        for (idx, line) in lines.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            let shaped = self.chart_text(props, line)?;
            let half_width = shaped.width().div_toward_zero(2);
            let step = line_step.checked_mul(i64::try_from(idx).ok()?)?;
            shaped.push_items(center - half_width, first_baseline + step, color, items)?;
        }
        Some(())
    }

    /// Appends each series row's optional legend key, series name, and formatted category values.
    fn push_data_table_rows(
        &mut self,
        chart: &Columns,
        table: &DataTable,
        metrics: &DataTableMetrics,
        (plot, stub_left, first_row_top): (Edges<Length>, Length, Length),
        items: &mut Vec<Item>,
    ) -> Option<()> {
        let fallback_format = LabelFormat::all_digits();
        let ctx = RowPaintContext {
            props: data_table_props(table),
            color: self.label_color(table.text_fill.as_ref()),
            down: metrics.lines.value_baseline()?,
            key_left: stub_left + CHART_DATA_TABLE_KEY_OFFSET + metrics.key_side.div_toward_zero(2),
            name_x: stub_left + metrics.name_inset,
            format: chart.value_format.as_ref().unwrap_or(&fallback_format),
            span: (plot.left, plot.right),
            categories: i64::try_from(chart.categories).ok()?,
            reversed: chart.axis_forms.is_reversed(),
        };
        let reverse = matches!(
            chart.group,
            ChartGroup::Columns3D {
                stacking: BarStacking::Stacked | BarStacking::PercentStacked,
                ..
            } | ChartGroup::Columns {
                stacking: BarStacking::Stacked | BarStacking::PercentStacked,
                ..
            }
        );
        let order: Vec<(usize, &Series)> = if reverse {
            chart.series.iter().enumerate().rev().collect()
        } else {
            chart.series.iter().enumerate().collect()
        };
        for (row, (index, one)) in order.into_iter().enumerate() {
            let top = first_row_top + metrics.row_height.checked_mul(i64::try_from(row).ok()?)?;
            self.push_data_table_row(chart, (table, metrics, &ctx), (index, one, top), items)?;
        }
        Some(())
    }

    /// Appends one series row (key swatch, series name, and centered category values).
    fn push_data_table_row(
        &mut self,
        chart: &Columns,
        (table, metrics, ctx): (&DataTable, &DataTableMetrics, &RowPaintContext<'_>),
        (index, one, top): (usize, &Series, Length),
        items: &mut Vec<Item>,
    ) -> Option<()> {
        let row_mid = top + metrics.row_height.div_toward_zero(2);
        let key_mid = row_mid - CHART_DATA_TABLE_MID_SHIFT;
        if table.keys {
            let fill = KeyFill::of(&one.fill)?;
            self.push_legend_key(
                chart,
                (index, fill),
                (ctx.key_left, key_mid),
                (metrics.key_kind, metrics.key_side, metrics.lines.size),
                items,
            )?;
        }
        if let Some(name) = one.name.as_deref()
            && !name.is_empty()
        {
            if let Some(limit) = metrics.stub_wrap_limit {
                let wrapped = self.wrap_stub_name(&ctx.props, limit, name)?;
                let widest = wrapped
                    .iter()
                    .map(|line| self.text_width(&ctx.props, line))
                    .max()
                    .unwrap_or(Length::ZERO);
                let extra = metrics
                    .lines
                    .line
                    .checked_mul(i64::try_from(wrapped.len().saturating_sub(1)).ok()?)?;
                let first_baseline = key_mid - extra.div_toward_zero(2) + ctx.down;
                let center = ctx.name_x + widest.div_toward_zero(2);
                self.push_header_lines(
                    &ctx.props,
                    ctx.color,
                    &wrapped,
                    (center, first_baseline, metrics.lines.line),
                    items,
                )?;
            } else {
                let shaped = self.chart_text(&ctx.props, name)?;
                shaped.push_items(ctx.name_x, key_mid + ctx.down, ctx.color, items)?;
            }
        }
        self.push_data_table_cells(one, ctx, row_mid + ctx.down, items)
    }

    /// Appends the centered formatted numeric cells of `one` along `baseline`.
    fn push_data_table_cells(
        &mut self,
        one: &Series,
        ctx: &RowPaintContext<'_>,
        baseline: Length,
        items: &mut Vec<Item>,
    ) -> Option<()> {
        if ctx.categories <= 0 {
            return Some(());
        }
        for (cat, value) in one.values.iter().enumerate() {
            let Some(value) = *value else {
                continue;
            };
            let (shaped, own) = self.written_text(&ctx.props, (ctx.format, value))?;
            let half_width = shaped.width().div_toward_zero(2);
            let band = if ctx.reversed {
                usize::try_from(ctx.categories).ok()?.checked_sub(cat + 1)?
            } else {
                cat
            };
            let center = band_center(ctx.span, ctx.categories, band)?;
            shaped.push_items(
                center - half_width,
                baseline,
                own.unwrap_or(ctx.color),
                items,
            )?;
        }
        Some(())
    }
}

/// Where a last name `width` wide ends, with [`CHART_DATA_TABLE_BOTTOM`] behind it, when it is
/// centered over the last category of the plot area as it is without the data table, from `left`
/// to `right`: Word places it so when it looks for the room at the right.
fn last_name_end(
    chart: &Columns,
    width: Length,
    (left, right): (Length, Length),
) -> Option<Length> {
    let twice = i64::try_from(chart.categories).ok()?.checked_mul(2)?;
    if twice == 0 {
        return Some(right);
    }
    let half_band = (right - left).div_toward_zero(twice);
    Some(right - half_band + width.div_toward_zero(2) + CHART_DATA_TABLE_BOTTOM)
}

/// The right edge of the plot area as it is without the data table, from `left` to `right`,
/// narrower where a last name `width` wide would otherwise end beyond `edge`
/// ([`last_name_end`]).
pub(super) fn right_for_last_name(
    chart: &Columns,
    width: Length,
    ((left, right), edge): ((Length, Length), Length),
) -> Option<Length> {
    if last_name_end(chart, width, (left, right))? <= edge {
        return Some(right);
    }
    let twice = i64::try_from(chart.categories).ok()?.checked_mul(2)?;
    let room = edge - left - width.div_toward_zero(2) - CHART_DATA_TABLE_BOTTOM;
    Some(left + room.checked_mul(twice)?.div_toward_zero(twice - 1))
}

/// The width that the names in the header of a data table under 3-D columns share between the
/// categories: the front `front` of the floor less [`TEXT_BOX_INSETS`] for each category.
pub(super) fn names_width_3d(chart: &Columns, front: Edges<Length>) -> Option<Length> {
    let count = i64::try_from(chart.categories).ok()?;
    let insets = TEXT_BOX_INSETS.0.checked_mul(count)?;
    Some((front.right - front.left - insets).max(Length::ZERO))
}

/// The cells of `names` with each name on one line.
fn one_line_cells(names: Vec<HeaderName>) -> Vec<HeaderCell> {
    let cell = |(span, name): HeaderName| HeaderCell {
        span,
        lines: if name.is_empty() {
            Vec::new()
        } else {
            vec![name]
        },
    };
    names.into_iter().map(cell).collect()
}

/// The share of the categories from `start` to before `end` in `width` divided into `parts`.
fn span_share((width, parts): (Length, i64), (start, end): (usize, usize)) -> Option<Length> {
    let span = i64::try_from(end.checked_sub(start)?).ok()?;
    Some(width.checked_mul(span)?.div_toward_zero(parts.max(1)))
}

/// The parts of the upright border at the left edge of the category `edge` between `top` and
/// `bottom` in a data table: it leaves out the rows of the header in which a group goes on there.
fn upright_runs(
    metrics: &DataTableMetrics,
    edge: usize,
    (top, bottom): (Length, Length),
) -> Vec<(Length, Length)> {
    let mut runs = Vec::new();
    let (mut start, mut at) = (top, top);
    for row in &metrics.header {
        let end = at + row.height;
        if !row.parts_at(edge) {
            if at > start {
                runs.push((start, at));
            }
            start = end;
        }
        at = end;
    }
    runs.push((start, bottom));
    runs
}

/// First-line baseline of a name of `line_count` lines in a row of the header with its top and its
/// height `(top, height)`: top-aligned on 3-D column charts and vertically centered within the
/// row on 2-D charts.
fn header_first_baseline(
    is_3d: bool,
    (top, height): (Length, Length),
    lines: LabelLines,
    value_baseline: Length,
    line_count: usize,
) -> Option<Length> {
    if is_3d {
        return Some(top + lines.top + lines.top_part());
    }
    let extra = lines
        .single_line
        .checked_mul(i64::try_from(line_count.saturating_sub(1)).ok()?)?;
    Some(top + (height - extra).div_toward_zero(2) + value_baseline)
}

/// Center x coordinate of category `cat` (`0..count`) across `(left, right)`.
fn band_center(across: (Length, Length), count: i64, cat: usize) -> Option<Length> {
    span_center(across, count, (cat, cat + 1))
}

/// Center x coordinate of the categories from `start` to before `end` of `count` across
/// `(left, right)`.
fn span_center(
    (left, right): (Length, Length),
    count: i64,
    (start, end): (usize, usize),
) -> Option<Length> {
    let edges = i64::try_from(start.checked_add(end)?).ok()?;
    let twice = count.checked_mul(2)?;
    Some(left + (right - left).checked_mul(edges)?.div_toward_zero(twice))
}

/// Header text for category `cat`: its cached name, or 1-based index when unnamed.
fn category_header_text(chart: &Columns, cat: usize) -> String {
    if let Some(name) = chart
        .category_names
        .as_ref()
        .and_then(|names| names.get(cat))
    {
        name.clone()
    } else {
        (cat + 1).to_string()
    }
}

/// The look of the text of the data table `table` of `chart` with the texts that the layout
/// measures in it, for [`super::chart_text_looks`]: its category headers, its series' names and
/// its values in the chart's number format.
pub(super) fn data_table_looks(
    chart: &Columns,
    table: &DataTable,
    visit: &mut dyn FnMut(&RunProps, Option<&str>),
) {
    let props = data_table_props(table);
    visit(&props, None);
    for cat in 0..chart.categories {
        visit(&props, Some(&category_header_text(chart, cat)));
    }
    let outer = chart.category_levels.iter().flat_map(|all| &all.levels);
    for name in outer.skip(1).flatten().flatten() {
        visit(&props, Some(name));
    }
    let digits = LabelFormat::all_digits();
    let format = chart.value_format.as_ref().unwrap_or(&digits);
    for series in &chart.series {
        if let Some(name) = &series.name {
            visit(&props, Some(name));
        }
        for &value in series.values.iter().flatten() {
            if let Some((text, _)) = written_plain_text(format, value) {
                visit(&props, Some(&text));
            }
        }
    }
}

/// Run properties of text inside `table`.
fn data_table_props(table: &DataTable) -> RunProps {
    let (caps, small_caps, small_caps_form) = table.caps.run_caps();
    RunProps {
        font_ascii: Some(table.text_font.clone()),
        font_hansi: Some(table.text_font.clone()),
        bold: table.bold.then_some(true),
        italic: table.italic.then_some(true),
        caps,
        small_caps,
        small_caps_form,
        ..RunProps::of_size(table.text_size)
    }
}
