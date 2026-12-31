//! The interval of a date axis whose file gives none (`c:dateAx` without `c:majorUnit`): the
//! finest one at which the labels find room side by side, which places the labels, the tick marks
//! and the gridlines.

use std::borrow::Cow;

use f_office_units::{Edges, Length};

use super::categories::{CategoryForm, diagonal, turned_line};
use super::{BelowLines, CHART_AXIS_STEPS, PlotRule, ValueAxis};
use crate::chart::date_axis::{FreeDates, FreeSteps};
use crate::chart::{CategoryKind, CategoryRotation, ChartGroup, Columns, PlotPlace};
use crate::layout::Layout;

impl Layout<'_> {
    /// `chart` with the interval and the turn that the labels of its date axis take in `frame`, or
    /// as it is when it has no dates below an axis of values, when the plot area does not come from
    /// its labels, or when a step gives no place. The
    /// room for both is the width of the plot area before the labels move its edges.
    pub(super) fn with_date_step<'a>(
        &mut self,
        chart: &'a Columns,
        rule: PlotRule,
        frame: Edges<Length>,
    ) -> Cow<'a, Columns> {
        let flat = matches!(
            chart.group,
            ChartGroup::Columns { .. }
                | ChartGroup::Lines { .. }
                | ChartGroup::Areas { .. }
                | ChartGroup::Combo { .. }
        );
        let dates =
            chart.free_dates.is_some() || chart.axis_forms.category_kind != CategoryKind::Other;
        if !flat || !dates || rule != PlotRule::FontLines {
            return Cow::Borrowed(chart);
        }
        let Some(span) = self.span_before_labels(chart, frame) else {
            return Cow::Borrowed(chart);
        };
        let (mut chart, room) = match &chart.free_dates {
            Some(dates) => match self.date_marks(chart, dates, span) {
                Some(marks) => {
                    let room = marks.label_room(span, dates.names.len());
                    (stepped(chart, dates, marks), room)
                }
                None => return Cow::Borrowed(chart),
            },
            None => (chart.clone(), None),
        };
        if chart.axis_forms.category_rotation == CategoryRotation::Auto
            && let Some(turn) = self.date_turn(&chart, span, room)
        {
            chart.axis_forms.category_rotation = turn;
        }
        Cow::Owned(chart)
    }

    /// The width of the plot area of `chart` in `frame` before category labels move its edges. One
    /// that the file places keeps its edges whatever the labels are.
    fn span_before_labels(&mut self, chart: &Columns, frame: Edges<Length>) -> Option<Length> {
        let axis = ValueAxis::of(chart)?;
        let secondary = match chart.secondary_axis.as_deref() {
            Some(sec) => Some(ValueAxis::for_secondary(chart, sec, CHART_AXIS_STEPS)?),
            None => None,
        };
        let below = match chart.plot_place {
            PlotPlace::Automatic => BelowLines::Absent,
            PlotPlace::Manual(_) | PlotPlace::Other => BelowLines::Drawn,
        };
        let plot = self.font_line_plot_in(chart, (&axis, secondary.as_ref()), frame, below)?;
        Some(plot.right - plot.left)
    }

    /// The tick marks of `dates` along a plot area `span` wide: of any number of months or years,
    /// or of the finest calendar interval of an axis of days, at which the labels find room.
    fn date_marks(&mut self, chart: &Columns, dates: &FreeDates, span: Length) -> Option<Marks> {
        let count = dates.names.len();
        let most = self.most_dates(chart, dates, span)?;
        match &dates.steps {
            FreeSteps::Units => {
                let step = (count - dates.first).div_ceil(most).max(1);
                Some(Marks {
                    major: (dates.first..=count).step_by(step).collect(),
                    minor: Vec::new(),
                })
            }
            FreeSteps::Calendar(groups) => {
                let steps = || {
                    groups
                        .iter()
                        .flat_map(|group| group.iter().map(move |major| (major, group.first())))
                };
                let labels = |major: &[usize]| major.iter().filter(|at| **at < count).count();
                let (major, finest) = steps()
                    .find(|(major, _)| labels(major) <= most)
                    .or_else(|| steps().last())?;
                Some(Marks {
                    major: major.clone(),
                    minor: finest?.clone(),
                })
            }
        }
    }

    /// How many labels of `dates` find room side by side in `span`: labels that the file keeps
    /// level each take the widest word of all of them, and others the room of a turned line, or the
    /// room in which a shorter one stands level. Every date finds room on an axis without labels.
    fn most_dates(&mut self, chart: &Columns, dates: &FreeDates, span: Length) -> Option<usize> {
        if dates.names.iter().all(String::is_empty) {
            return Some(usize::MAX);
        }
        let turned = turned_line(chart, self.label_lines(chart)?.line)?;
        let room = match chart.axis_forms.category_rotation {
            CategoryRotation::Upright => self.widest_word(chart, &dates.names)?,
            CategoryRotation::Diagonal => diagonal(turned)? * 2,
            CategoryRotation::Vertical | CategoryRotation::Downward | CategoryRotation::Stacked => {
                turned
            }
            CategoryRotation::Auto => {
                let level = self.level_date_room(chart, &dates.names)?;
                level.map_or(turned, |level| level.min(turned))
            }
        };
        let most = usize::try_from(span.units() / room.units().max(1)).ok()?;
        Some(most.max(1))
    }

    /// The turn of the dates of `chart` above a plot area `span` wide when they do not stand
    /// level: where the marks give each label a `room` ([`Marks::label_room`]), by 45 degrees when
    /// that room holds a turned line.
    fn date_turn(
        &mut self,
        chart: &Columns,
        span: Length,
        room: Option<Length>,
    ) -> Option<CategoryRotation> {
        let form = self.unfitted_form(chart, span)?.0.form;
        if let Some(room) = room
            && !matches!(form, CategoryForm::Upright(_))
        {
            let turned = turned_line(chart, self.label_lines(chart)?.line)?;
            return Some(if diagonal(room)? < turned {
                CategoryRotation::Vertical
            } else {
                CategoryRotation::Diagonal
            });
        }
        match form {
            CategoryForm::Upright(_) => None,
            CategoryForm::Diagonal(_) => Some(CategoryRotation::Diagonal),
            CategoryForm::Vertical(_) | CategoryForm::VerticalWrapped(..) => {
                Some(CategoryRotation::Vertical)
            }
        }
    }
}

/// The slots at whose start the major and the minor tick marks of a date axis stand: minor ones at
/// each slot when none is named.
pub(super) struct Marks {
    pub(super) major: Vec<usize>,
    pub(super) minor: Vec<usize>,
}

impl Marks {
    /// The room of each label of an axis of `count` days along `span` when the marks count months
    /// or years, which are not equally long: the part of `span` of its months or years, as if all
    /// that the axis touches were equal. `None` for marks of any other axis.
    pub(super) fn label_room(&self, span: Length, count: usize) -> Option<Length> {
        let step = self.minor.binary_search(self.major.get(1)?).ok()?;
        let touched = self.minor.iter().filter(|at| **at < count).count();
        span.checked_mul(i64::try_from(step).ok()?)
            .map(|room| room.div_toward_zero(i64::try_from(touched).unwrap_or(i64::MAX)))
    }
}

/// `chart` with the tick marks `marks`, and only the labels of `dates` at the major ones.
fn stepped(chart: &Columns, dates: &FreeDates, marks: Marks) -> Columns {
    let mut chart = chart.clone();
    let every = (marks.major.windows(2)).all(|pair| matches!(pair, [a, b] if *b == a + 1));
    let mut names = dates.names.clone();
    if every {
        chart.axis_forms.category_label_skip = Some(1);
        chart.date_major_ticks = Vec::new();
    } else {
        for (slot, name) in names.iter_mut().enumerate() {
            if marks.major.binary_search(&slot).is_err() {
                name.clear();
            }
        }
        chart.axis_forms.category_label_skip = None;
        chart.date_major_ticks = marks.major;
    }
    chart.date_minor_ticks = Some(marks.minor);
    chart.category_names = Some(names);
    chart
}
