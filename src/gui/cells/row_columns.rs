//! Shares out the width of a list among its columns: the name and, at the end, what is
//! told about each row. In the Link Collector the size has a column between them, which
//! takes just what its longest value needs, and goes when there is little space.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gtk4::prelude::*;

use super::row_progress::{GUTTER, SELECTING};
use gtk4::{glib, pango};

/// Characters of padding before the longest size.
const PADDING_CHARS: usize = 3;
/// How much of what it shares with the name the status has.
const STATUS_SHARE: f64 = 0.44;
/// The same where it has the size too.
const FIGURES_SHARE: f64 = 0.5;
/// What all the figures of a download take, and how much space there has to be for them
/// all to show.
pub const ALL_FIGURES: i32 = 330;
const SHARED_WITH_ALL_FIGURES: i32 = 520;
/// Horizontal padding of a cell (both sides) in the Adwaita style sheet.
const CELL_PADDING: i32 = 12;
/// What the icon of a row takes, up to the text.
const ICON: i32 = 50;
/// The least width of the name.
const LEAST_NAME: i32 = 100;
/// The widest window whose rows have two lines. In it, the header bar is also the narrow one.
const TWO_LINES: i32 = 640;
/// The least that the name and the status share with the size there.
const SHARED_WITH_SIZE: i32 = 330;

pub struct Columns {
    pub name: gtk4::ColumnViewColumn,
    /// Without it, the status has the size too.
    pub size: Option<gtk4::ColumnViewColumn>,
    pub status: gtk4::ColumnViewColumn,
    pub expander: gtk4::ColumnViewColumn,
}

/// Measures figures in the font of a widget, remembering the results.
struct Measurer {
    widget: gtk4::Widget,
    font: Option<(Option<pango::FontDescription>, f64)>,
    widths: HashMap<String, i32>,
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

    fn width(&mut self, text: &str) -> i32 {
        // Most figures share a single entry.
        let text = text.replace(|c: char| c.is_ascii_digit(), "0");
        let widget = &self.widget;
        *self.widths.entry(text).or_insert_with_key(|text| {
            let layout = widget.create_pango_layout(Some(text));
            let attributes = pango::AttrList::new();
            attributes.insert(pango::AttrFontFeatures::new("tnum=1"));
            layout.set_attributes(Some(&attributes));
            // Rounding up leaves labels room not to ellipsize.
            layout.pixel_size().0 + 1
        })
    }
}

/// The width of the status, out of what it shares with the name.
fn status_width(shared: i32, has_size: bool) -> i32 {
    let share = if has_size { STATUS_SHARE } else { FIGURES_SHARE };
    let width = (f64::from(shared) * share).round() as i32;
    if !has_size && shared >= SHARED_WITH_ALL_FIGURES { width.max(ALL_FIGURES) } else { width }
}

/// Shows `column` if it has a `width`. `next` are those after it: GTK puts the cells of a
/// column that shows again after the others, and the style sheet goes by their order.
fn set_width(column: &gtk4::ColumnViewColumn, width: i32, next: &[&gtk4::ColumnViewColumn]) {
    if column.is_visible() != (width > 0) {
        column.set_visible(width > 0);
        for next in next.iter().filter(|next| width > 0 && next.is_visible()) {
            next.set_visible(false);
            next.set_visible(true);
        }
    }
    if width > 0 && column.fixed_width() != width {
        column.set_fixed_width(width);
    }
}

/// Those of the parts of a row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Widths {
    /// Of the name, from the edge of the card.
    pub name: i32,
    pub status: i32,
    /// Whether the name takes the whole row, and the rest goes below it. The columns of the
    /// rest are hidden then.
    pub two_lines: bool,
    /// Of the text of a row with two lines.
    pub text: i32,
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
    row_size: impl Fn(&gtk4::TreeListRow) -> Option<String> + 'static,
    on_change: impl Fn(Widths) + 'static,
) -> Rc<dyn Fn()> {
    // Gets whatever the others leave.
    columns.name.set_expand(true);
    // Otherwise, it would never be narrower than the longest name.
    columns.name.set_fixed_width(LEAST_NAME);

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

            // That of the window, as the rows would jump if they changed when the details open.
            let two_lines = view.root().is_some_and(|window| window.width() <= TWO_LINES);
            let gutter = if view.has_css_class(SELECTING) { GUTTER } else { 0 };
            let available = available - gutter - columns.expander.fixed_width();
            let mut size = 0;
            if let Some(column) = &columns.size {
                let longest = model
                    .iter::<glib::Object>()
                    .flatten()
                    .filter_map(|item| row_size(item.downcast_ref()?))
                    .map(|size| measurer.width(&size))
                    .max()
                    .unwrap_or(0);
                // The padding includes that of the cell.
                let width = measurer.width(&"0".repeat(PADDING_CHARS)) + longest + CELL_PADDING / 2;
                size = if available - width >= SHARED_WITH_SIZE { width } else { 0 };
                set_width(column, if two_lines { 0 } else { size }, &[&columns.status, &columns.expander]);
            }
            let shared = available - size;
            let status = status_width(shared, columns.size.is_some());
            set_width(&columns.status, if two_lines { 0 } else { status }, &[&columns.expander]);
            let widths = Widths { name: shared - status, status, two_lines, text: available - ICON };
            if last.replace(widths) != widths {
                if two_lines {
                    view.add_css_class("two-lines");
                } else {
                    view.remove_css_class("two-lines");
                }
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
    use super::{status_width, ALL_FIGURES};

    #[test]
    fn all_the_figures_fit_if_there_is_space() {
        assert_eq!(status_width(900, false), 450);
        assert_eq!(status_width(560, false), ALL_FIGURES);
        assert_eq!(status_width(368, false), 184);
        assert_eq!(status_width(500, true), 220);
    }
}
