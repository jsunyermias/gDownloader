//! Rows for the settings that JDownloader has for something, which are read each time that they
//! are shown and saved as soon as the user changes them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use anyhow::Result;
use gtk4::glib;
use serde_json::{json, Value};

use crate::gui::components::rows;
use crate::gui::spawn::{api_read, api_save};
use crate::jd::api::direct::remote;
use crate::jd::JdApi;

/// Where JDownloader has some settings: their interface and their storage.
#[derive(Clone, Copy)]
pub struct Store(pub &'static str, pub &'static str);

/// Calls `show` with what `load` gives each time that `widget` appears. It's not sensitive until
/// then, and it's tried again while JDownloader doesn't have it, as when the extension that it's
/// about has just been enabled. Nor is it when there's another JDownloader, until it's read from that
/// one: what is saved then would be what the previous one had.
pub fn load_when_shown<T: Send + 'static>(
    widget: &impl IsA<gtk4::Widget>,
    load: impl Fn() -> Result<T> + Clone + Send + 'static,
    show: impl Fn(T) + 'static,
) {
    fn run<T: Send + 'static>(
        widget: gtk4::Widget,
        load: impl Fn() -> Result<T> + Clone + Send + 'static,
        show: Rc<dyn Fn(T)>,
        shown: Rc<Cell<Option<usize>>>,
    ) {
        let choice = remote::choice();
        if shown.get() != Some(choice) {
            widget.set_sensitive(false);
        }
        api_read(load.clone(), move |result| match result {
            Ok(value) => {
                show(value);
                shown.set(Some(choice));
                widget.set_sensitive(true);
            }
            Err(e) => {
                log::debug!("settings of an extension: {e:#}");
                glib::timeout_add_local_once(Duration::from_secs(2), move || {
                    if widget.is_mapped() && choice == remote::choice() {
                        run(widget, load, show, shown);
                    }
                });
            }
        });
    }
    widget.as_ref().set_sensitive(false);
    let show: Rc<dyn Fn(T)> = Rc::new(show);
    // The JDownloader that what is shown is from.
    let shown = Rc::default();
    widget.as_ref().connect_map(move |widget| run(widget.clone(), load.clone(), show.clone(), Rc::clone(&shown)));
}

type Show = Box<dyn Fn(&Value)>;

/// Makes the rows, and then [`Self::keep_updated`] fills them.
pub struct ConfigRows {
    api: Arc<JdApi>,
    /// What's in the rows isn't the user's doing while they are being filled.
    loading: Rc<Cell<bool>>,
    shown: RefCell<Vec<(Store, &'static str, Show)>>,
}

impl ConfigRows {
    pub fn new(api: &Arc<JdApi>) -> Self {
        Self { api: api.clone(), loading: Rc::default(), shown: RefCell::default() }
    }

    /// What saves a setting.
    fn saver(&self, store: Store, key: &'static str) -> impl Fn(Value) + Clone + 'static {
        let (api, loading) = (self.api.clone(), self.loading.clone());
        move |value| {
            if loading.get() {
                return;
            }
            let api = api.clone();
            api_save(key, move || api.set_config_with_storage(store.0, store.1, key, &value));
        }
    }

    /// Calls `show` with the value of a setting each time that it's read.
    pub fn show(&self, store: Store, key: &'static str, show: impl Fn(&Value) + 'static) {
        self.shown.borrow_mut().push((store, key, Box::new(show)));
    }

    pub fn switch(&self, title: &str, store: Store, key: &'static str) -> adw::SwitchRow {
        let row = rows::switch_row(title);
        let save = self.saver(store, key);
        row.connect_active_notify(move |row| save(json!(row.is_active())));
        let shown = row.clone();
        self.show(store, key, move |value| shown.set_active(value.as_bool().unwrap_or(false)));
        row
    }

    /// `children` only matter while it's on.
    pub fn optional(&self, title: &str, store: Store, key: &'static str, children: &[&gtk4::Widget]) -> adw::ExpanderRow {
        let row = rows::optional_row(title, children);
        let save = self.saver(store, key);
        row.connect_enable_expansion_notify(move |row| save(json!(row.enables_expansion())));
        let shown = row.clone();
        self.show(store, key, move |value| shown.set_enable_expansion(value.as_bool().unwrap_or(false)));
        row
    }

    /// `values` is what JDownloader calls each of the `options`.
    pub fn choice(
        &self,
        title: &str,
        store: Store,
        key: &'static str,
        values: &'static [&'static str],
        options: &[String],
    ) -> adw::ComboRow {
        let row = rows::combo_row(title, options);
        let save = self.saver(store, key);
        row.connect_selected_notify(move |row| {
            if let Some(value) = values.get(row.selected() as usize) {
                save(json!(value));
            }
        });
        let shown = row.clone();
        self.show(store, key, move |value| rows::select_value(&shown, values, value.as_str().unwrap_or_default()));
        row
    }

    /// A whole number, which is `scale` times what is shown.
    pub fn number(
        &self,
        title: &str,
        store: Store,
        key: &'static str,
        (min, max): (f64, f64),
        scale: i64,
    ) -> adw::SpinRow {
        let row = rows::spin_row(title, min, max, 1.0);
        let save = self.saver(store, key);
        row.connect_value_notify(move |row| save(json!(row.value() as i64 * scale)));
        let shown = row.clone();
        self.show(store, key, move |value| shown.set_value((value.as_i64().unwrap_or(0) / scale) as f64));
        row
    }

    pub fn text(&self, title: &str, store: Store, key: &'static str) -> adw::EntryRow {
        self.apply(rows::entry_row(title), store, key)
    }

    /// It isn't in any log.
    pub fn password(&self, title: &str, store: Store, key: &'static str) -> adw::PasswordEntryRow {
        let row = rows::password_row(title);
        row.set_show_apply_button(true);
        let (api, shown) = (self.api.clone(), row.clone());
        row.connect_apply(move |row| {
            let (api, value) = (api.clone(), json!(row.text().as_str()));
            api_save(key, move || api.set_secret_config(store.0, store.1, key, &value));
        });
        self.show(store, key, move |value| shown.set_text(value.as_str().unwrap_or_default()));
        row
    }

    pub fn folder(&self, title: &str, store: Store, key: &'static str) -> adw::EntryRow {
        let save = self.saver(store, key);
        self.apply(rows::folder_row(title, move |row| save(json!(row.text().as_str()))), store, key)
    }

    fn apply(&self, row: adw::EntryRow, store: Store, key: &'static str) -> adw::EntryRow {
        row.set_show_apply_button(true);
        let save = self.saver(store, key);
        row.connect_apply(move |row| save(json!(row.text().as_str())));
        let shown = row.clone();
        self.show(store, key, move |value| shown.set_text(value.as_str().unwrap_or_default()));
        row
    }

    /// Fills the rows, which are in `page`, each time that it's shown.
    pub fn keep_updated(self, page: &adw::PreferencesPage) {
        let Self { api, loading, shown } = self;
        let shown = shown.into_inner();
        let keys: Vec<_> = shown.iter().map(|(store, key, _)| (*store, *key)).collect();
        let load = move || {
            let read = |(store, key): &(Store, &str)| api.get_secret_config(store.0, store.1, key);
            let values = keys.iter().map(read).collect::<Result<Vec<Value>>>()?;
            // The empty ones may be so, but not all: it doesn't have them yet.
            let is_there = |store: Store| keys.iter().zip(&values).any(|(key, value)| key.0 .1 == store.1 && !value.is_null());
            anyhow::ensure!(keys.iter().all(|(store, _)| is_there(*store)), "JDownloader doesn't have them");
            Ok(values)
        };
        load_when_shown(page, load, move |values| {
            loading.set(true);
            for ((_, _, show), value) in shown.iter().zip(&values) {
                show(value);
            }
            loading.set(false);
        });
    }
}
