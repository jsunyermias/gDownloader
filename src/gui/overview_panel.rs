// gDownloader
// Copyright (c) 2026. Xavier Fuentes <xfuentes-dev@serviam.cc>
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk4::glib;

/// Static definition of one overview stat: the JDownloader
/// `GraphicalUserInterfaceSettings` flag backing its visibility, its label,
/// and whether it's shown by default. Mirrors a `DataEntry` from
/// JDownloader's `AbstractOverviewPanel`, minus its total/filtered/selected
/// modes (this panel only ever shows one value per stat).
pub struct OverviewFieldDef {
    pub key: &'static str,
    pub cfg_key: &'static str,
    pub label: String,
    pub default_visible: bool,
}

impl OverviewFieldDef {
    pub fn new(key: &'static str, cfg_key: &'static str, label: String, default_visible: bool) -> Self {
        Self { key, cfg_key, label, default_visible }
    }
}

/// Fires when the user toggles a field's visibility from the "visible fields" menu, so
/// the caller can persist it via JDownloader's own config — mirrors
/// `properties_panel::PropertiesActions::set_field_visible`.
pub struct OverviewActions {
    pub set_field_visible: Box<dyn Fn(&'static str, bool)>,
}

struct FieldRow {
    def: OverviewFieldDef,
    widget: gtk4::Box,
    value_widget: gtk4::Label,
}

/// A strip of figures about the current list (packages, links, sizes, speed,
/// ...), wrapping onto more lines as the window narrows. Which ones show is
/// chosen from the menu at its end. Same data as JDownloader's
/// `AbstractOverviewPanel`; shared by the downloads and link grabber panels,
/// each passing its own list of stats and default visibility.
pub struct OverviewPanel {
    pub widget: gtk4::Box,
    fields: Vec<Rc<FieldRow>>,
    field_checks: Vec<(Rc<FieldRow>, gtk4::CheckButton)>,
    visibility_loading: Rc<Cell<bool>>,
}

impl OverviewPanel {
    pub fn build(defs: Vec<OverviewFieldDef>, actions: OverviewActions) -> Self {
        let actions = Rc::new(actions);

        let fields_btn = gtk4::MenuButton::new();
        fields_btn.set_icon_name("view-more-symbolic");
        fields_btn.set_has_frame(false);
        fields_btn.set_valign(gtk4::Align::Center);
        fields_btn.set_tooltip_text(Some(tr!("Choose visible fields").as_ref()));

        let wrap = adw::WrapBox::new();
        wrap.set_child_spacing(24);
        wrap.set_line_spacing(6);
        wrap.set_hexpand(true);
        wrap.set_valign(gtk4::Align::Center);

        let mut fields: Vec<Rc<FieldRow>> = Vec::new();
        for def in defs {
            let label_widget = gtk4::Label::new(Some(&def.label));
            label_widget.set_xalign(0.0);
            label_widget.add_css_class("caption");
            label_widget.add_css_class("dim-label");
            let value_widget = gtk4::Label::new(Some("-"));
            value_widget.set_xalign(0.0);
            value_widget.add_css_class("numeric");
            let widget = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            widget.append(&label_widget);
            widget.append(&value_widget);
            widget.set_visible(def.default_visible);
            wrap.append(&widget);
            fields.push(Rc::new(FieldRow { def, widget, value_widget }));
        }

        // "Visible fields" popover, listing a checkbutton per field. Toggling
        // one shows/hides its figure and persists it via
        // `actions.set_field_visible`, unless the change is being applied
        // programmatically (see `set_field_visible` below).
        let visibility_loading = Rc::new(Cell::new(false));
        let fields_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        let mut field_checks: Vec<(Rc<FieldRow>, gtk4::CheckButton)> = Vec::new();
        for field in &fields {
            let check = gtk4::CheckButton::with_label(&field.def.label);
            check.set_active(field.def.default_visible);
            check.connect_toggled({
                let field = field.clone();
                let actions = actions.clone();
                let visibility_loading = visibility_loading.clone();
                move |c| {
                    field.widget.set_visible(c.is_active());
                    if !visibility_loading.get() {
                        (actions.set_field_visible)(field.def.key, c.is_active());
                    }
                }
            });
            fields_box.append(&check);
            field_checks.push((field.clone(), check));
        }
        let fields_popover = gtk4::Popover::new();
        fields_popover.set_child(Some(&fields_box));
        fields_btn.set_popover(Some(&fields_popover));

        let widget = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        widget.add_css_class("info-panel");
        widget.append(&wrap);
        widget.append(&fields_btn);

        Self { widget, fields, field_checks, visibility_loading }
    }

    /// Updates a stat's displayed value (its label stays fixed).
    pub fn set_value(&self, key: &str, text: &str) {
        if let Some(field) = self.fields.iter().find(|f| f.def.key == key) {
            field.value_widget.set_text(text);
        }
    }

    /// Applies a previously-persisted field visibility (fetched from
    /// JDownloader's config), without triggering `actions.set_field_visible`
    /// back.
    pub fn set_field_visible(&self, key: &str, visible: bool) {
        if let Some((field, check)) = self.field_checks.iter().find(|(f, _)| f.def.key == key) {
            self.visibility_loading.set(true);
            field.widget.set_visible(visible);
            check.set_active(visible);
            self.visibility_loading.set(false);
        }
    }
}

/// Waits (up to 30s) for `is_ready`, then applies the field-visibility
/// values returned by `fetch` to `overview`. `fetch` runs on a background
/// thread since it blocks on JDownloader's config API. Mirrors
/// `properties_panel::restore_field_visibility`.
pub fn restore_field_visibility(
    overview: Rc<OverviewPanel>,
    is_ready: impl Fn() -> bool + Send + 'static,
    fetch: impl FnOnce() -> Vec<(&'static str, bool)> + Send + 'static,
) {
    let (tx, rx) = async_channel::bounded::<Vec<(&'static str, bool)>>(1);
    std::thread::spawn(move || {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(30) {
            if is_ready() {
                let _ = tx.send_blocking(fetch());
                return;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
    glib::MainContext::default().spawn_local(async move {
        if let Ok(values) = rx.recv().await {
            for (key, visible) in values {
                overview.set_field_visible(key, visible);
            }
        }
    });
}
