//! Shares out the width of the downloads table among its columns.
//!
//! The size takes just what its longest value needs, and the time left and the
//! button to expand a row have a fixed width. The name and the status share the
//! rest. When there is little of it, the time left goes first and then the size, as
//! both are in the details too.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gtk4::prelude::*;

use super::row_progress::{GUTTER, SELECTING};
use gtk4::{glib, pango};

/// Horizontal padding of a cell (both sides) in the Adwaita style sheet.
const CELL_PADDING: i32 = 12;
/// Characters of padding before the longest size, and at both sides of the time
/// left.
const PADDING_CHARS: usize = 3;
/// Horizontal padding of the status' cells (see `row_progress.css`).
const STATUS_PADDING: i32 = 8;
/// Between the percentage and the text of the status. The size, in the previous
/// column, is at the same distance.
pub const STATUS_SPACING: i32 = 8;
/// Characters that every percentage's frame has room for: those in "100%", and
/// one more as they are bold and "%" is wider than the average.
pub const PERCENT_CHARS: i32 = 5;
/// Padding and border of the percentage's frame (see `row_progress.css`).
const PERCENT_FRAME: i32 = 14;
/// How many times as wide as the status the name is.
const NAME_TO_STATUS: f64 = 1.6;
/// The least that the name and the status share with the time left there, and with the
/// size.
const SHARED_WITH_ETA: i32 = 400;
const SHARED_WITH_SIZE: i32 = 250;

/// What the width of the size column depends on in a row.
pub struct RowSize {
    pub text: String,
    /// Whether it's changing right now.
    pub downloading: bool,
}

pub struct Columns {
    pub name: gtk4::ColumnViewColumn,
    pub size: gtk4::ColumnViewColumn,
    pub status: gtk4::ColumnViewColumn,
    /// Without it, its space is for the status.
    pub eta: Option<gtk4::ColumnViewColumn>,
    pub expander: gtk4::ColumnViewColumn,
}

/// Of a figure, whose digits are all as wide.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Style {
    Regular,
    Bold,
}

/// Measures figures in the font of a widget, remembering the results.
pub struct Measurer {
    widget: gtk4::Widget,
    font: Option<(Option<pango::FontDescription>, f64)>,
    widths: HashMap<(Style, String), i32>,
}

impl Measurer {
    fn new(widget: &impl IsA<gtk4::Widget>) -> Self {
        Self { widget: widget.clone().upcast(), font: None, widths: HashMap::new() }
    }

    /// Forgets the results if the font has changed or there are too many.
    fn refresh(&mut self) {
        let context = self.widget.pango_context();
        let resolution = gtk4::Settings::default().map_or(0, |s| s.gtk_xft_dpi());
        let font = Some((context.font_description(), f64::from(resolution)));
        if self.font != font || self.widths.len() > 10_000 {
            self.font = font;
            self.widths.clear();
        }
    }

    /// What a label with `width-chars` set to `chars` reserves.
    pub fn reserved_width(&self, weight: pango::Weight, chars: i32) -> i32 {
        let context = self.widget.pango_context();
        let mut font = context.font_description().unwrap_or_default();
        font.set_weight(weight);
        let metrics = context.metrics(Some(&font), None);
        let char_width = metrics.approximate_char_width().max(metrics.approximate_digit_width());
        // Rounded up.
        (char_width * chars + pango::SCALE - 1) / pango::SCALE
    }

    pub fn width(&mut self, style: Style, text: &str) -> i32 {
        // Most figures share a single entry.
        let text = text.replace(|c: char| c.is_ascii_digit(), "0");
        let widget = &self.widget;
        *self.widths.entry((style, text)).or_insert_with_key(|(style, text)| {
            let layout = widget.create_pango_layout(Some(text));
            let attributes = pango::AttrList::new();
            attributes.insert(pango::AttrFontFeatures::new("tnum=1"));
            if *style == Style::Bold {
                attributes.insert(pango::AttrInt::new_weight(pango::Weight::Bold));
            }
            layout.set_attributes(Some(&attributes));
            // Rounding up leaves labels room not to ellipsize.
            layout.pixel_size().0 + 1
        })
    }
}

/// The width of the status, out of what it shares with the name.
fn status_width(shared: i32) -> i32 {
    (f64::from(shared) / (NAME_TO_STATUS + 1.0)).round() as i32
}

/// `size` ("downloaded / total") with both decimals in the amount downloaded.
/// It gains and loses them all the time while downloading, and the columns
/// shouldn't move along.
fn steady_size(size: &str) -> String {
    let parts = size
        .split_once(" / ")
        .and_then(|(loaded, total)| Some((loaded.rsplit_once(' ')?, total)));
    match parts {
        Some(((amount, unit), total)) if unit != "B" => {
            let decimals = match amount.rsplit_once('.') {
                Some((_, decimals)) => &"00"[decimals.len().min(2)..],
                None => ".00",
            };
            format!("{amount}{decimals} {unit} / {total}")
        }
        _ => size.to_string(),
    }
}

/// Those of the parts of a row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Widths {
    /// Of the name, from the edge of the card.
    pub name: i32,
    /// Of the progress bar, from the size to the time left.
    pub bar: i32,
    /// Of what follows the progress bar.
    pub bar_end: i32,
    /// Of the status, with the space of the time left if there's no such column.
    pub status: i32,
}

/// Keeps the widths of `columns` fitted to `view` and its rows, and calls
/// `on_change` with those of the parts of a row. `scroll` is the widget `view` scrolls in, and
/// `row_size` reads a row.
///
/// Returns a function to call when a row changes without `view`'s model telling
/// about it.
pub fn fit_columns(
    view: &gtk4::ColumnView,
    scroll: &gtk4::ScrolledWindow,
    columns: Columns,
    row_size: impl Fn(&gtk4::TreeListRow) -> Option<RowSize> + 'static,
    on_change: impl Fn(Widths) + 'static,
) -> Rc<dyn Fn()> {
    // Gets whatever the others leave.
    columns.name.set_expand(true);

    let measurer = RefCell::new(Measurer::new(view));
    let last = Cell::new(Widths::default());
    let adjustment = scroll.hadjustment();
    let fit = {
        let (view, adjustment) = (view.clone(), adjustment.clone());
        move || {
            let available = adjustment.page_size() as i32;
            let Some(model) = view.model().filter(|_| available > 0) else {
                return;
            };
            let mut measurer = measurer.borrow_mut();
            measurer.refresh();

            let size = model
                .iter::<glib::Object>()
                .flatten()
                .filter_map(|item| row_size(item.downcast_ref()?))
                .map(|size| {
                    let text = if size.downloading { steady_size(&size.text) } else { size.text };
                    measurer.width(Style::Regular, &text)
                })
                .max()
                .unwrap_or(0);

            let padding = measurer.width(Style::Regular, &"0".repeat(PADDING_CHARS));
            // The padding includes that of the cell.
            let size = padding + size + CELL_PADDING / 2;
            let eta = padding + measurer.width(Style::Regular, "00:00:00") + padding;

            let percent = measurer
                .width(Style::Bold, "100%")
                .max(measurer.reserved_width(pango::Weight::Bold, PERCENT_CHARS));
            // The percentage always fits, even if the table has to scroll.
            let status_min = percent + PERCENT_FRAME + STATUS_PADDING;
            let expander = columns.expander.fixed_width();
            let gutter = if view.has_css_class(SELECTING) { GUTTER } else { 0 };
            let without = |used: i32| available - gutter - expander - used;
            let eta = if without(size + eta) >= SHARED_WITH_ETA { eta } else { 0 };
            let size = if without(size + eta) >= SHARED_WITH_SIZE { size } else { 0 };
            let shared = without(size + eta);
            let status = status_width(shared).max(status_min);
            // Without the gutter, which the rows add on their own as a margin.
            let name_min = (f64::from(status_min) * NAME_TO_STATUS).round() as i32;

            for (column, width) in [
                (&columns.name, name_min),
                (&columns.size, size),
                (&columns.status, if columns.eta.is_some() { status } else { status + eta }),
            ]
            .into_iter()
            .chain(columns.eta.as_ref().map(|column| (column, eta)))
            {
                if column.is_visible() != (width > 0) {
                    column.set_visible(width > 0);
                }
                if width > 0 && column.fixed_width() != width {
                    column.set_fixed_width(width);
                }
            }
            let bar = size + status + eta;
            let name = (available - gutter - bar - expander).max(name_min);
            let status = if columns.eta.is_some() { status } else { status + eta };
            let widths = Widths { name, bar, bar_end: expander, status };
            if last.replace(widths) != widths {
                on_change(widths);
            }
        }
    };

    // Once the list or the layout is done updating, and with a priority that
    // beats the next redraw.
    let fit = Rc::new(fit);
    let scheduled = Rc::new(Cell::new(false));
    let schedule: Rc<dyn Fn()> = Rc::new(move || {
        if scheduled.replace(true) {
            return;
        }
        let (fit, scheduled) = (fit.clone(), scheduled.clone());
        glib::idle_add_local_full(glib::Priority::HIGH, move || {
            scheduled.set(false);
            fit();
            glib::ControlFlow::Break
        });
    });
    adjustment.connect_page_size_notify({
        let schedule = schedule.clone();
        move |_| schedule()
    });
    if let Some(model) = view.model() {
        let schedule = schedule.clone();
        model.connect_items_changed(move |_, _, _, _| schedule());
    }
    schedule
}

#[cfg(test)]
mod tests {
    use super::{status_width, steady_size, NAME_TO_STATUS};

    #[test]
    fn name_and_status_keep_their_proportion() {
        for shared in [300, 561, 915, 2000] {
            let status = status_width(shared);
            let ratio = f64::from(shared - status) / f64::from(status);
            assert!((ratio - NAME_TO_STATUS).abs() < 0.02, "{shared}: {ratio}");
        }
    }

    #[test]
    fn steady_size_has_both_decimals() {
        for (size, steady) in [
            ("6 MiB / 57.2 MiB", "6.00 MiB / 57.2 MiB"),
            ("6.2 MiB / 1 GiB", "6.20 MiB / 1 GiB"),
            ("6.25 MiB / 1 GiB", "6.25 MiB / 1 GiB"),
            ("0 B / 1 GiB", "0 B / 1 GiB"),
        ] {
            assert_eq!(steady_size(size), steady);
        }
    }
}
