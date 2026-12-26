use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk4::glib;

use crate::gui::components::settings::{
    AccountManagerPage, ExtensionManagerPage, GeneralSettingsPage, PackageManagerPage,
    ScriptsPage,
};
use crate::gui::download_limits::DownloadLimitsCache;
use crate::gui::jd_icon;
use crate::jd::{ExtensionQuery, JdApi, JdExtensions, JdProcess, INTERNAL_JD_PORT};

/// JDownloader identifier for the EventScripter extension (`ScriptsPage`).
/// `extensions/list` reports an installed extension under its Java
/// classname; `extensions/setEnabled` takes that same classname.
const EVENTSCRIPTER_CLASSNAME: &str =
    "org.jdownloader.extensions.eventscripter.EventScripterExtension";

/// The settings dialog: a sidebar of sections next to the current section's
/// page, collapsing to one pane at a time on narrow windows. Built once and
/// presented again each time it's opened, so its pages load only once.
pub struct SettingsPanel {
    dialog: adw::Dialog,
}

impl SettingsPanel {
    pub fn build(
        process: Arc<Mutex<JdProcess>>,
        jar_path: Option<PathBuf>,
        download_limits: DownloadLimitsCache,
    ) -> Self {
        let listbox = gtk4::ListBox::new();
        listbox.set_selection_mode(gtk4::SelectionMode::Single);
        listbox.add_css_class("navigation-sidebar");

        let general_page = GeneralSettingsPage::build(download_limits);
        let pages: Vec<adw::NavigationPage> = vec![
            Self::section(&general_page.widget, tr!("General").as_ref()),
            Self::section(&AccountManagerPage::build(), tr!("Account Manager").as_ref()),
            Self::section(&PackageManagerPage::build(), tr!("Package Manager").as_ref()),
            Self::section(
                &ExtensionManagerPage::build(process, jar_path),
                tr!("Extension Manager").as_ref(),
            ),
            Self::section(&ScriptsPage::build(), tr!("Scripts").as_ref()),
        ];
        let pages = Rc::new(pages);

        // The Scripts section is backed by a JDownloader extension: a switch
        // in its row turns it on or off without opening the page, mirroring
        // JDownloader's own settings tree.
        let scripts_switch = gtk4::Switch::new();
        scripts_switch.set_valign(gtk4::Align::Center);
        scripts_switch.set_sensitive(false);
        let scripts_row =
            Self::sidebar_row(crate::gui::icon_key::ICON_EVENT, tr!("Scripts").as_ref());
        if let Some(row_box) = scripts_row.child().and_downcast::<gtk4::Box>() {
            row_box.append(&scripts_switch);
        }

        let rows = [
            Self::sidebar_row(crate::gui::icon_key::ICON_SETTINGS, tr!("General").as_ref()),
            Self::sidebar_row(
                crate::gui::icon_key::ICON_LOGINS,
                tr!("Account Manager").as_ref(),
            ),
            Self::sidebar_row(
                crate::gui::icon_key::ICON_PACKAGIZER,
                tr!("Package Manager").as_ref(),
            ),
            Self::sidebar_row(
                crate::gui::icon_key::ICON_EXTENSIONMANAGER,
                tr!("Extension Manager").as_ref(),
            ),
            scripts_row,
        ];
        for row in &rows {
            listbox.append(row);
        }
        if let Some(first) = rows.first() {
            listbox.select_row(Some(first));
        }

        // Wire the Scripts row's switch to the EventScripter extension's
        // enabled state, the same way JDownloader's own settings tree does:
        // off/locked and the page grayed out while not installed, and
        // toggling it live-enables/disables the extension (no restart
        // needed for enable/disable, unlike install/remove).
        {
            let scripts_page = pages[4].clone();
            let api = Arc::new(JdApi::new(format!("http://localhost:{}", INTERNAL_JD_PORT)));
            let extensions = JdExtensions::new(Arc::clone(&api));
            scripts_page.set_sensitive(false);

            let (tx, rx) = async_channel::bounded::<(bool, bool)>(1);
            let extensions_for_load = extensions.clone();
            thread::spawn(move || {
                let start = Instant::now();
                while start.elapsed() < Duration::from_secs(60) {
                    if api.is_ready() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(500));
                }
                // extensions/isInstalled + extensions/isEnabled race
                // ExtensionController's own async init: called too early they
                // silently report "not installed"/"disabled" (JDownloader's
                // ExtensionsAPIImpl treats "not yet loaded" and "genuinely
                // disabled" identically). extensions/list is backed by the
                // same controller state but empties out the same way while
                // it's still loading, so retrying until it's non-empty is a
                // reliable readiness signal, and reading installed/enabled
                // off that list result (rather than two separate calls)
                // shares that one settled read for both fields.
                let deadline = Instant::now() + Duration::from_secs(10);
                let mut installed = false;
                let mut enabled = false;
                loop {
                    match extensions_for_load.list(&ExtensionQuery::all()) {
                        Ok(list) if !list.is_empty() => {
                            if let Some(ext) =
                                list.iter().find(|e| e.id == EVENTSCRIPTER_CLASSNAME)
                            {
                                installed = ext.installed;
                                enabled = ext.enabled;
                            }
                            break;
                        }
                        Ok(_) => {}
                        Err(e) => log::warn!("extensions/list failed: {}", e),
                    }
                    if Instant::now() >= deadline {
                        break;
                    }
                    thread::sleep(Duration::from_millis(800));
                }
                let _ = tx.try_send((installed, enabled));
            });

            glib::MainContext::default().spawn_local(async move {
                let Ok((installed, enabled)) = rx.recv().await else {
                    return;
                };
                scripts_switch.set_sensitive(installed);
                scripts_switch.set_active(installed && enabled);
                scripts_page.set_sensitive(installed && enabled);

                scripts_switch.connect_active_notify(move |t| {
                    let active = t.is_active();
                    scripts_page.set_sensitive(active);
                    let e = extensions.clone();
                    crate::gui::spawn::api_fire(move || {
                        let _ = e.set_enabled(EVENTSCRIPTER_CLASSNAME, active);
                    });
                });
            });
        }

        let sidebar_page = Self::section(&listbox, tr!("Settings").as_ref());

        let split = adw::NavigationSplitView::new();
        split.set_sidebar(Some(&sidebar_page));
        split.set_content(Some(&pages[0]));
        split.set_min_sidebar_width(200.0);
        split.set_max_sidebar_width(260.0);

        // `row-activated` too: once collapsed, choosing the section that is
        // already selected must still open its page.
        listbox.connect_row_activated({
            let split = split.clone();
            move |_, _| split.set_show_content(true)
        });
        listbox.connect_row_selected({
            let split = split.clone();
            move |_, row| {
                if let Some(page) = row.and_then(|r| pages.get(r.index() as usize)) {
                    split.set_content(Some(page));
                }
            }
        });

        let dialog = adw::Dialog::new();
        dialog.set_title(tr!("Settings").as_ref());
        dialog.set_size_request(360, 294);
        dialog.set_content_width(960);
        dialog.set_content_height(680);
        dialog.set_child(Some(&split));

        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            700.0,
            adw::LengthUnit::Sp,
        ));
        narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
        dialog.add_breakpoint(narrow);

        Self { dialog }
    }

    /// Opens the dialog over `parent`.
    pub fn present(&self, parent: &adw::ApplicationWindow) {
        self.dialog.present(Some(parent));
    }

    /// A pane of the split view: `child` under its own header bar.
    fn section(child: &impl IsA<gtk4::Widget>, title: &str) -> adw::NavigationPage {
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        view.set_content(Some(child));
        adw::NavigationPage::new(&view, title)
    }

    fn sidebar_row(icon_name: &str, label: &str) -> gtk4::ListBoxRow {
        let row_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        row_box.append(&gtk4::Image::from_gicon(&jd_icon::resolve(icon_name)));
        let label = gtk4::Label::new(Some(label));
        label.set_xalign(0.0);
        label.set_hexpand(true);
        label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        row_box.append(&label);

        let row = gtk4::ListBoxRow::new();
        row.set_child(Some(&row_box));
        row
    }
}
