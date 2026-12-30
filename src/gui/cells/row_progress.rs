//! Gives the rows of a `GtkColumnView` a progress bar for a background,
//! underneath all columns.
//!
//! GTK has no API to draw on a row, and style sheets can't take a value from
//! code, so the progress is one CSS class per step.

use std::cell::RefCell;

use gtk4::glib;
use gtk4::prelude::*;

/// Steps of progress that can be told apart: 0.1%.
const STEPS: u32 = 1000;
const CLASS_PREFIX: &str = "progress-";
const VIEW_CSS_CLASS: &str = "progress-rows";

/// Marks a view while its rows have the circles to select them.
pub const SELECTING: &str = "selecting";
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
    css.push_str(&format!(".progress-rows.{SELECTING} {{ --gutter: {GUTTER}px; }}\n"));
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

/// Gives `view`'s rows a progress bar, to be filled by [`set_row_progress`], and hides
/// the column titles.
pub fn setup_view(view: &gtk4::ColumnView) {
    view.add_css_class(VIEW_CSS_CLASS);
    // `GtkColumnView` has no property for this.
    if let Some(header) = view.first_child() {
        header.set_visible(false);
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

/// Fills the bar of the row `list_item` is in up to `fraction` (0.0-1.0), or with `parts` unless it's empty, in
/// the color of `state`, and marks the row if its details are shown. The bar gets there little by little if
/// `is_live`: it's the same thing as before, and not another one in the same row.
pub fn set_row_progress(
    list_item: &gtk4::ListItem,
    fraction: f64,
    parts: &str,
    state: RowState,
    is_shown: bool,
    is_live: bool,
) {
    let Some(row) = row_widget(list_item) else {
        // Still being inserted: wait, but with a priority that beats the
        // row's first draw.
        let item = list_item.item();
        let (list_item, parts) = (list_item.clone(), parts.to_string());
        glib::idle_add_local_full(glib::Priority::HIGH, move || {
            if row_widget(&list_item).is_some() && list_item.item() == item {
                set_row_progress(&list_item, fraction, &parts, state, is_shown, is_live);
            }
            glib::ControlFlow::Break
        });
        return;
    };
    let step = (fraction.clamp(0.0, 1.0) * f64::from(STEPS)).round() as u32;
    let mut wanted = vec![step_class(step), state.css_class().to_string()];
    if !parts.is_empty() {
        set_parts(&row, parts);
        wanted.push(format!("{CLASS_PREFIX}parts"));
    }
    if is_shown {
        wanted.push(format!("{CLASS_PREFIX}shown"));
    }
    if is_live {
        wanted.push(format!("{CLASS_PREFIX}live"));
    }
    for class in row.css_classes() {
        if class.starts_with(CLASS_PREFIX) && !wanted.iter().any(|w| w == class.as_str()) {
            row.remove_css_class(&class);
        }
    }
    for class in &wanted {
        row.add_css_class(class);
    }
}

/// The style of a widget that has had parts, with what it has now.
struct PartsStyle {
    widget: glib::WeakRef<gtk4::Widget>,
    provider: gtk4::CssProvider,
    parts: String,
}

thread_local! {
    static PARTS: RefCell<Vec<PartsStyle>> = RefCell::default();
}

/// Gives `widget` the image of the parts of its bar, as `--parts`.
// Each one has its own, and changing a style of the whole window that often would be slow.
#[allow(deprecated)]
pub fn set_parts(widget: &gtk4::Widget, parts: &str) {
    PARTS.with_borrow_mut(|styles| {
        styles.retain(|style| style.widget.upgrade().is_some());
        let position = styles.iter().position(|style| style.widget.upgrade().as_ref() == Some(widget));
        let position = position.unwrap_or_else(|| {
            let provider = gtk4::CssProvider::new();
            widget.style_context().add_provider(&provider, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION);
            styles.push(PartsStyle { widget: widget.downgrade(), provider, parts: String::new() });
            styles.len() - 1
        });
        let style = &mut styles[position];
        if style.parts != parts {
            style.provider.load_from_string(&format!("* {{ --parts: {parts}; }}"));
            style.parts = parts.to_string();
        }
    });
}
