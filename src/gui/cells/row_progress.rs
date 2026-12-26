//! Turns the rows of a `GtkColumnView` into progress bars: the row's own
//! background fills up from the left.
//!
//! GTK has no API to draw on a row, and style sheets can't take a value from
//! code, so the fill is one CSS class per step of progress.

use gtk4::glib;
use gtk4::prelude::*;

/// Steps of progress that can be told apart: 0.1%.
const STEPS: u32 = 1000;
const CLASS_PREFIX: &str = "progress-";

/// What a row is doing, which decides its color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    /// Downloading, connecting, extracting...
    Active,
    /// Paused, or not running (yet).
    Paused,
    Finished,
    Failed,
}

impl RowState {
    fn css_class(self) -> &'static str {
        match self {
            Self::Active => "progress-active",
            Self::Paused => "progress-paused",
            Self::Finished => "progress-finished",
            Self::Failed => "progress-failed",
        }
    }
}

pub fn install_css() {
    let mut css = String::from(include_str!("../../../data/resources/css/row_progress.css"));
    for step in 1..=STEPS {
        let percent = f64::from(step) * 100.0 / f64::from(STEPS);
        css.push_str(&format!(
            ".progress-rows > listview > row.{} {{ background-size: {percent:.1}% 100%; }}\n",
            step_class(step)
        ));
    }
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(&css);
    gtk4::style_context_add_provider_for_display(
        &gtk4::gdk::Display::default().expect("Could not connect to a display."),
        &provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

/// Makes `view`'s rows progress bars, to be filled by [`set_row_progress`].
pub fn setup_view(view: &gtk4::ColumnView) {
    view.add_css_class("progress-rows");
    // Clips the rows to the round corners of the list.
    if let Some(list) = view.last_child() {
        list.set_overflow(gtk4::Overflow::Hidden);
    }
}

fn step_class(step: u32) -> String {
    format!("{CLASS_PREFIX}step-{step}")
}

/// Fills the row `list_item` is in up to `fraction` (0.0-1.0), in the color
/// of `state`.
pub fn set_row_progress(list_item: &gtk4::ListItem, fraction: f64, state: RowState) {
    let Some(child) = list_item.child() else {
        return;
    };
    // GTK binds a new row before inserting it in the view. Until then nobody
    // owns the row, and merely looking it up through the bindings would take
    // its floating reference and destroy it, so wait. The priority makes it
    // run before the row is first drawn.
    if child.root().is_none() {
        let item = list_item.item();
        let list_item = list_item.clone();
        glib::idle_add_local_full(glib::Priority::HIGH, move || {
            let still_there = list_item.child().is_some_and(|child| child.root().is_some());
            if still_there && list_item.item() == item {
                set_row_progress(&list_item, fraction, state);
            }
            glib::ControlFlow::Break
        });
        return;
    }
    // The list item's child sits in a cell widget, and that one in the row.
    let Some(row) = child.parent().and_then(|cell| cell.parent()) else {
        return;
    };
    let step = (fraction.clamp(0.0, 1.0) * f64::from(STEPS)).round() as u32;
    let wanted = [step_class(step), state.css_class().to_string()];
    for class in row.css_classes() {
        if class.starts_with(CLASS_PREFIX) && !wanted.iter().any(|w| w == class.as_str()) {
            row.remove_css_class(&class);
        }
    }
    for class in &wanted {
        row.add_css_class(class);
    }
}
