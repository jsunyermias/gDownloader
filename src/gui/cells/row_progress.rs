//! Gives the rows of a `GtkColumnView` a progress bar for a background,
//! underneath all columns but the first (the name) and the last (the button to
//! expand it).
//!
//! GTK has no API to draw on a row, and style sheets can't take a value from
//! code, so the progress is one CSS class per step.

use std::sync::atomic::{AtomicUsize, Ordering};

use gtk4::glib;
use gtk4::prelude::*;

/// Steps of progress that can be told apart: 0.1%.
const STEPS: u32 = 1000;
const CLASS_PREFIX: &str = "progress-";
const VIEW_CSS_CLASS: &str = "progress-rows";

/// The space for the circle that selects a row, before its card.
pub const GUTTER: i32 = 34;

/// What a row is doing, which decides its color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    /// Downloading, connecting, extracting...
    Active,
    /// It would be active, but all downloads are paused.
    Paused,
    /// Started and not finished, but not running.
    Stopped,
    /// Yet to be started.
    Waiting,
    Finished,
    Failed,
    /// Won't be downloaded, whatever happened to it before.
    Disabled,
}

impl RowState {
    fn css_class(self) -> &'static str {
        match self {
            Self::Active => "progress-active",
            Self::Paused => "progress-paused",
            Self::Stopped => "progress-stopped",
            Self::Waiting => "progress-waiting",
            Self::Finished => "progress-finished",
            Self::Failed => "progress-failed",
            Self::Disabled => "progress-disabled",
        }
    }
}

pub fn install_css() {
    let mut css = String::from(include_str!("../../../data/resources/css/row_progress.css"));
    css.push_str(&format!(".progress-rows {{ --gutter: {GUTTER}px; }}\n"));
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

/// Gives `view`'s rows a progress bar, to be filled by [`set_row_progress`],
/// and hides the column titles.
///
/// Returns a function to place the bar, given its width and its distance to
/// the end of the row.
pub fn setup_view(view: &gtk4::ColumnView) -> impl Fn(i32, i32) + 'static {
    static VIEWS: AtomicUsize = AtomicUsize::new(0);

    view.add_css_class(VIEW_CSS_CLASS);
    // The style sheets are for the whole application, and each view has its own widths.
    let own_class = format!("{VIEW_CSS_CLASS}-{}", VIEWS.fetch_add(1, Ordering::Relaxed));
    view.add_css_class(&own_class);
    // `GtkColumnView` has no property for this.
    if let Some(header) = view.first_child() {
        header.set_visible(false);
    }

    let provider = gtk4::CssProvider::new();
    add_provider(&provider);
    let view = view.downgrade();
    move |width, end| {
        let Some(view) = view.upgrade() else {
            return;
        };
        provider.load_from_string(&format!(
            ".{own_class} {{ --bar-width: {width}px; --bar-end: {end}px; }}"
        ));
        // The cells of the row at the end are hidden (see `package_info`), and
        // so it doesn't notice that its columns changed. If they got narrower,
        // it would keep the whole list as wide as they were.
        let list = view.first_child().and_then(|header| header.next_sibling());
        let rows = std::iter::successors(list.and_then(|list| list.first_child()), |row| {
            row.next_sibling()
        });
        for row in rows.filter(|row| row.has_css_class("tail")) {
            row.queue_resize();
        }
    }
}

fn step_class(step: u32) -> String {
    format!("{CLASS_PREFIX}step-{step}")
}

/// The row `list_item` is in, or `None` while it isn't in the view.
///
/// GTK binds a new row before inserting it. Until then nobody owns the row,
/// and merely looking it up through the bindings would take its floating
/// reference and destroy it.
pub fn row_widget(list_item: &gtk4::ListItem) -> Option<gtk4::Widget> {
    let child = list_item.child()?;
    child.root()?;
    // The list item's child sits in a cell widget, and that one in the row.
    child.parent()?.parent()
}

/// Fills the bar of the row `list_item` is in up to `fraction` (0.0-1.0), in the color
/// of `state`.
pub fn set_row_progress(list_item: &gtk4::ListItem, fraction: f64, state: RowState) {
    let Some(row) = row_widget(list_item) else {
        // Still being inserted: wait, but with a priority that beats the
        // row's first draw.
        let item = list_item.item();
        let list_item = list_item.clone();
        glib::idle_add_local_full(glib::Priority::HIGH, move || {
            if row_widget(&list_item).is_some() && list_item.item() == item {
                set_row_progress(&list_item, fraction, state);
            }
            glib::ControlFlow::Break
        });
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
