use adw::prelude::*;

/// Injects the CSS backing this cell's `.download-progress-*` classes.
/// Call once during app startup (from `window::setup_css`).
pub fn install_css() {
    let css = gtk4::CssProvider::new();
    css.load_from_string(include_str!(
        "../../../data/resources/css/progress_cell.css"
    ));
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &css,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

/// Space between the bar's edges and the size tags on it.
const TAG_MARGIN: i32 = 3;

/// Space between the bar's edges and the text in those tags: the margin plus
/// the tag's own border and padding (see `progress_cell.css`).
pub const TEXT_PADDING: i32 = TAG_MARGIN + 8;

/// What a progress cell shows.
pub struct Progress {
    /// 0.0-1.0.
    pub fraction: f64,
    /// Size left to download, empty when there's nothing to show.
    pub remaining: String,
    /// Total size.
    pub size: String,
    /// Number of links, for packages.
    pub links: Option<i64>,
}

/// The widgets of one progress cell: a bar filling the cell with the
/// percentage, the size left and the total size written on it.
#[derive(Clone)]
pub struct ProgressCell {
    root: gtk4::Overlay,
    bar: gtk4::ProgressBar,
    percent: gtk4::Label,
    left: gtk4::Label,
    size: gtk4::Label,
}

impl ProgressCell {
    fn new() -> Self {
        let bar = gtk4::ProgressBar::new();
        bar.add_css_class("download-progress-bar");
        bar.set_valign(gtk4::Align::Fill);
        // Keeps a short fill inside the trough's round end.
        if let Some(trough) = bar.first_child() {
            trough.set_overflow(gtk4::Overflow::Hidden);
        }

        let percent = gtk4::Label::new(None);
        percent.add_css_class("download-progress-percent");
        let left = gtk4::Label::new(None);
        left.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        let size = gtk4::Label::new(None);
        for tag in [&left, &size] {
            tag.add_css_class("download-progress-tag");
            tag.set_valign(gtk4::Align::Center);
        }
        let line = gtk4::CenterBox::new();
        line.add_css_class("download-progress-label");
        line.set_margin_start(TAG_MARGIN);
        line.set_margin_end(TAG_MARGIN);
        line.set_start_widget(Some(&size));
        line.set_center_widget(Some(&percent));
        line.set_end_widget(Some(&left));

        let root = gtk4::Overlay::new();
        root.set_child(Some(&bar));
        root.add_overlay(&line);
        root.set_measure_overlay(&line, true);
        Self { root, bar, percent, left, size }
    }

    /// Finds the widgets again from a list item's child.
    fn from_root(root: gtk4::Overlay) -> Option<Self> {
        let bar = root.child().and_downcast::<gtk4::ProgressBar>()?;
        let line = bar.next_sibling().and_downcast::<gtk4::CenterBox>()?;
        let size = line.start_widget().and_downcast::<gtk4::Label>()?;
        let percent = line.center_widget().and_downcast::<gtk4::Label>()?;
        let left = line.end_widget().and_downcast::<gtk4::Label>()?;
        Some(Self { root, bar, percent, left, size })
    }

    pub fn update(&self, progress: &Progress) {
        let percent = format!("{:.1}%", progress.fraction * 100.0);
        self.bar.set_fraction(progress.fraction);
        self.percent.set_text(&percent);

        self.left.set_text(&progress.remaining);
        self.left.set_visible(!progress.remaining.is_empty());
        self.size.set_text(&match progress.links {
            Some(links) if links > 1 => format!("[{links}] {}", progress.size),
            _ => progress.size.clone(),
        });

        let mut tooltip = String::new();
        let mut add = |label: &str, value: &str| {
            if !value.is_empty() {
                if !tooltip.is_empty() {
                    tooltip.push('\n');
                }
                tooltip.push_str(&format!("{label}: {value}"));
            }
        };
        add(tr!("Size").as_ref(), &progress.size);
        add(tr!("Progress").as_ref(), &percent);
        add(tr!("Remaining").as_ref(), &progress.remaining);
        if let Some(links) = progress.links {
            add(tr!("Links").as_ref(), &links.to_string());
        }
        self.root.set_tooltip_text(Some(&tooltip));
    }
}

/// Builds the column showing a [`ProgressCell`] per row.
///
/// `progress_of` computes what a bound list item shows, returning `None` to
/// leave a row unbound (e.g. a row kind the column doesn't apply to).
///
/// `on_bind`/`on_unbind` are extra hooks run at the end of each bind/unbind,
/// handed the cell directly: callers use them to register (and deregister)
/// their own way of repainting this row later on, outside of a real GTK
/// rebind (see `downloads_panel::PackageLiveRefresh`).
pub fn build_column(
    title: &str,
    width: i32,
    progress_of: impl Fn(&gtk4::ListItem) -> Option<Progress> + 'static,
    on_bind: impl Fn(&gtk4::ListItem, &ProgressCell) + 'static,
    on_unbind: impl Fn(&gtk4::ListItem) + 'static,
) -> gtk4::ColumnViewColumn {
    let factory = gtk4::SignalListItemFactory::new();
    factory.connect_setup(move |_, list_item| {
        let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
        let root = ProgressCell::new().root;
        list_item.set_child(Some(&root));
        // GtkColumnView's internal per-cell widget pads its content by
        // default, which would make the bar thinner. It isn't exposed by the
        // public API, so reach for it via the child's parent.
        if let Some(cell) = root.parent() {
            cell.add_css_class("download-progress-cell");
        }
    });
    factory.connect_bind(move |_, list_item| {
        let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
        let Some(progress) = progress_of(list_item) else {
            return;
        };
        let cell = list_item.child().and_downcast::<gtk4::Overlay>().and_then(ProgressCell::from_root);
        let Some(cell) = cell else {
            return;
        };
        cell.update(&progress);
        on_bind(list_item, &cell);
    });
    factory.connect_unbind(move |_, list_item| {
        let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
        on_unbind(list_item);
    });
    let col = gtk4::ColumnViewColumn::new(Some(title), Some(factory));
    col.set_fixed_width(width);
    col
}
