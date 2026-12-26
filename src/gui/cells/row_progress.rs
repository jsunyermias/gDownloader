//! Gives the rows of a `GtkColumnView` a progress bar for a background,
//! underneath all columns but the first (the name) and the last (the button to
//! expand it).
//!
//! GTK has no API to draw on a row, and style sheets can't take a value from
//! code, so the progress is one CSS class per step.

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
        css.push_str(&format!(
            ".progress-rows > listview > row.{} {{ --progress: {:.3}; }}\n",
            step_class(step),
            f64::from(step) / f64::from(STEPS)
        ));
    }
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(&css);
    add_provider(&provider);
}

fn add_provider(provider: &gtk4::CssProvider) {
    gtk4::style_context_add_provider_for_display(
        &gtk4::gdk::Display::default().expect("Could not connect to a display."),
        provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

/// Gives `view`'s rows a progress bar, to be filled by [`set_row_progress`].
/// To be called once `view` has all its columns, of which only the first may
/// expand: the bar's width is the sum of the others' fixed widths.
pub fn setup_view(view: &gtk4::ColumnView) {
    view.add_css_class("progress-rows");
    // The bar needs the first and last columns to stay where they are.
    view.set_reorderable(false);
    // Clips the rows to the round corners of the list.
    if let Some(list) = view.last_child() {
        list.set_overflow(gtk4::Overflow::Hidden);
    }

    let provider = gtk4::CssProvider::new();
    add_provider(&provider);
    let columns: Vec<gtk4::ColumnViewColumn> =
        view.columns().iter::<gtk4::ColumnViewColumn>().flatten().collect();
    let [_, bar @ .., end] = columns.as_slice() else {
        return;
    };
    let fit = {
        let (bar, end) = (bar.to_vec(), end.fixed_width());
        move || {
            let width: i32 = bar.iter().filter(|c| c.is_visible()).map(|c| c.fixed_width()).sum();
            provider.load_from_string(&format!(
                ".progress-rows {{ --bar-width: {width}px; --bar-end: {end}px; }}"
            ));
        }
    };
    fit();
    for column in bar {
        let fit = fit.clone();
        column.connect_visible_notify(move |_| fit());
    }
}

fn step_class(step: u32) -> String {
    format!("{CLASS_PREFIX}step-{step}")
}

/// Fills the bar of the row `list_item` is in up to `fraction` (0.0-1.0), in the color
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
