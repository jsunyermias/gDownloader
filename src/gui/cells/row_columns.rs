//! Shares out the width of the downloads table among its columns.
//!
//! The size takes just what its longest value needs, and the time left and the
//! button to expand a row have a fixed width. The rest goes to the name and
//! the status, in this order: the status only gives up space while the longest
//! name doesn't fit, and otherwise the name gets whatever is left over.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{glib, pango};

/// Horizontal padding of a cell (both sides) in the Adwaita style sheet.
const CELL_PADDING: i32 = 12;
/// Characters of padding before the longest size, and at both sides of the time
/// left.
const PADDING_CHARS: usize = 3;
/// Sets the status apart from the size, which ends right before it.
pub const STATUS_START: i32 = 18;
/// Between the percentage and the text of the status.
pub const STATUS_SPACING: i32 = 8;
/// Characters in "100.0%", which every percentage's frame has room for.
pub const PERCENT_CHARS: i32 = 6;
/// Padding and border of the percentage's frame (see `row_progress.css`).
const PERCENT_FRAME: i32 = 14;
/// What a package's name column holds besides its text (icon and margins), and
/// how much further to the right its links start.
const NAME_START: i32 = 54;
const LINK_INDENT: i32 = 20;

/// The name column never gets narrower than this.
const NAME_MIN: i32 = 160;
/// The status column is this wide, or more if a text needs it, as long as all
/// names fit.
const STATUS_WIDTH: i32 = 300;

/// The texts of a row that its columns have to make room for.
pub struct RowTexts {
    pub name: String,
    pub size: String,
    pub status: String,
    /// Whether the figures are changing right now.
    pub downloading: bool,
}

pub struct Columns {
    pub name: gtk4::ColumnViewColumn,
    pub size: gtk4::ColumnViewColumn,
    pub status: gtk4::ColumnViewColumn,
    pub eta: gtk4::ColumnViewColumn,
    pub expander: gtk4::ColumnViewColumn,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Style {
    Text,
    /// Digits of equal width.
    Numeric,
    BoldNumeric,
}

/// Measures texts in the font of a widget, remembering the results.
struct Measurer {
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
    fn reserved_width(&self, weight: pango::Weight, chars: i32) -> i32 {
        let context = self.widget.pango_context();
        let mut font = context.font_description().unwrap_or_default();
        font.set_weight(weight);
        let metrics = context.metrics(Some(&font), None);
        let char_width = metrics.approximate_char_width().max(metrics.approximate_digit_width());
        // Rounded up.
        (char_width * chars + pango::SCALE - 1) / pango::SCALE
    }

    fn width(&mut self, style: Style, text: &str) -> i32 {
        // All digits are as wide, so most figures share a single entry.
        let text = match style {
            Style::Text => text.to_string(),
            _ => text.replace(|c: char| c.is_ascii_digit(), "0"),
        };
        let widget = &self.widget;
        *self.widths.entry((style, text)).or_insert_with_key(|(style, text)| {
            let layout = widget.create_pango_layout(Some(text));
            let attributes = pango::AttrList::new();
            if *style != Style::Text {
                attributes.insert(pango::AttrFontFeatures::new("tnum=1"));
            }
            if *style == Style::BoldNumeric {
                attributes.insert(pango::AttrInt::new_weight(pango::Weight::Bold));
            }
            layout.set_attributes(Some(&attributes));
            // Rounding up leaves labels room not to ellipsize.
            layout.pixel_size().0 + 1
        })
    }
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

/// Keeps the widths of `columns` fitted to `view` and its rows, and calls
/// `on_change` with the width of the progress bar (from the size to the time
/// left) and of what follows it. `scroll` is the widget `view` scrolls in, and
/// `texts` reads a row.
///
/// Returns a function to call when a row changes without `view`'s model telling
/// about it.
pub fn fit_columns(
    view: &gtk4::ColumnView,
    scroll: &gtk4::ScrolledWindow,
    columns: Columns,
    texts: impl Fn(&gtk4::TreeListRow) -> Option<RowTexts> + 'static,
    on_change: impl Fn(i32, i32) + 'static,
) -> Rc<dyn Fn()> {
    columns.name.set_fixed_width(NAME_MIN);
    columns.name.set_expand(true);

    let measurer = RefCell::new(Measurer::new(view));
    let last = Cell::new((0, 0));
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

            let (mut name, mut size, mut status) = (NAME_MIN, 0, 0);
            for row in model.iter::<glib::Object>().flatten().filter_map(|o| o.downcast::<gtk4::TreeListRow>().ok()) {
                let Some(texts) = texts(&row) else {
                    continue;
                };
                let start = NAME_START + LINK_INDENT * row.depth() as i32;
                name = name.max(start + measurer.width(Style::Text, &texts.name));
                let size_text = if texts.downloading { steady_size(&texts.size) } else { texts.size };
                size = size.max(measurer.width(Style::Numeric, &size_text));
                let status_style = if texts.downloading { Style::Numeric } else { Style::Text };
                status = status.max(measurer.width(status_style, &texts.status));
            }

            let padding = measurer.width(Style::Numeric, &"0".repeat(PADDING_CHARS));
            // The padding includes that of the cell.
            let size = padding + size + CELL_PADDING / 2;
            let eta = padding + measurer.width(Style::Numeric, "00:00:00") + padding;

            let percent = measurer
                .width(Style::BoldNumeric, "100.0%")
                .max(measurer.reserved_width(pango::Weight::Bold, PERCENT_CHARS));
            let status_start = STATUS_START
                + percent
                + PERCENT_FRAME
                + STATUS_SPACING
                + CELL_PADDING;
            let status_min = status_start + measurer.width(Style::Numeric, "1000.00 KiB/s");
            let status_max = STATUS_WIDTH.max(status_start + status);
            let expander = columns.expander.fixed_width();
            let status = (available - size - eta - expander - name).clamp(status_min, status_max);

            for (column, width) in [(&columns.size, size), (&columns.status, status), (&columns.eta, eta)] {
                if column.fixed_width() != width {
                    column.set_fixed_width(width);
                }
            }
            let bar = (size + status + eta, expander);
            if last.replace(bar) != bar {
                on_change(bar.0, bar.1);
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
    use super::steady_size;

    #[test]
    fn steady_size_has_both_decimals() {
        for (size, steady) in [
            ("6 MiB / 57.2 MiB", "6.00 MiB / 57.2 MiB"),
            ("[2] 6.2 MiB / 1 GiB", "[2] 6.20 MiB / 1 GiB"),
            ("6.25 MiB / 1 GiB", "6.25 MiB / 1 GiB"),
            ("0 B / 1 GiB", "0 B / 1 GiB"),
        ] {
            assert_eq!(steady_size(size), steady);
        }
    }
}
