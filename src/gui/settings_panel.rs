use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use adw::prelude::*;

use crate::gui::components::settings::{
    advanced_page, scope_banner, Scope, extension_page, link_filter_page, my_jdownloader_page, plugins_page, reconnection_page, AccountManagerPage, ExtensionManagerPage, GeneralSettingsPage, NotificationsPage,
    PackageManagerPage,
};
use crate::gui::download_limits::DownloadLimitsCache;
use crate::gui::jd_icon;
use crate::jd::{ExtensionStorable, JdProcess};

/// One of the settings: its row in the sidebar, and its page.
#[derive(Clone)]
struct Section {
    row: gtk4::ListBoxRow,
    page: adw::NavigationPage,
}

/// The sections of the extensions that have settings, only while they're enabled.
struct ExtensionSections {
    listbox: gtk4::ListBox,
    /// The folder of JDownloader.
    home: Option<PathBuf>,
    /// Where they begin in the sidebar.
    first: Cell<i32>,
    /// All that have been needed, by the id of their extension.
    known: RefCell<HashMap<String, Option<Section>>>,
    /// The ids of those in the sidebar.
    shown: RefCell<Vec<String>>,
}

impl ExtensionSections {
    /// In the order of `extensions`.
    fn show(&self, extensions: &[ExtensionStorable]) {
        let mut ids = Vec::new();
        for extension in extensions.iter().filter(|extension| extension.installed && extension.enabled) {
            let has_section = self
                .known
                .borrow_mut()
                .entry(extension.id.clone())
                .or_insert_with(|| self.build(extension))
                .is_some();
            if has_section {
                ids.push(extension.id.clone());
            }
        }
        if *self.shown.borrow() == ids {
            return;
        }
        let selected = self.listbox.selected_row();
        let known = self.known.borrow().clone();
        let row = |id: &String| known.get(id).cloned().flatten().map(|section| section.row);
        for row in self.shown.replace(ids.clone()).iter().filter_map(row) {
            self.listbox.remove(&row);
        }
        for row in ids.iter().filter_map(row) {
            self.listbox.append(&row);
        }
        // The one that was open may be no more: then, that of the extensions, which is the last fixed one.
        if self.listbox.selected_row().is_none() {
            let selected = selected.filter(|row| row.parent().is_some());
            self.listbox.select_row(selected.or_else(|| self.listbox.row_at_index(self.first.get() - 1)).as_ref());
        }
    }

    fn build(&self, extension: &ExtensionStorable) -> Option<Section> {
        let page = extension_page(&extension.id, self.home.as_deref())?;
        // As in the manager.
        let title = extension.name.as_deref().unwrap_or(&extension.id);
        let icon = extension.icon_key.as_deref().unwrap_or(crate::gui::icon_key::ICON_EXTENSION);
        Some(Section { row: SettingsPanel::sidebar_row(icon, title), page: SettingsPanel::section(&page, title) })
    }

    fn page_of(&self, row: &gtk4::ListBoxRow) -> Option<adw::NavigationPage> {
        self.known.borrow().values().flatten().find(|section| section.row == *row).map(|section| section.page.clone())
    }
}

/// The settings dialog: a sidebar of sections next to the current section's
/// page, collapsing to one pane at a time on narrow windows. Built once and
/// presented again each time it's opened, so its pages load only once.
pub struct SettingsPanel {
    dialog: adw::Dialog,
    /// Of the sidebar.
    accounts: gtk4::ListBoxRow,
}

impl SettingsPanel {
    pub fn build(
        process: Arc<Mutex<JdProcess>>,
        jar_path: Option<PathBuf>,
        download_limits: DownloadLimitsCache,
        jdownloader: &adw::PreferencesGroup,
        device: &adw::ComboRow,
    ) -> Self {
        let listbox = gtk4::ListBox::new();
        listbox.set_selection_mode(gtk4::SelectionMode::Single);
        listbox.add_css_class("navigation-sidebar");

        let home = jar_path.as_deref().and_then(Path::parent).map(Path::to_path_buf);
        let extensions = Rc::new(ExtensionSections {
            listbox: listbox.clone(),
            home,
            first: Cell::new(0),
            known: RefCell::default(),
            shown: RefCell::default(),
        });
        let manager = ExtensionManagerPage::build(process, jar_path, {
            let extensions = extensions.clone();
            move |list| {
                crate::gui::capabilities::extensions_changed(list);
                extensions.show(list);
            }
        });
        let with_banner = |scope, page: adw::NavigationPage| {
            if let Some(view) = page.child().and_downcast::<adw::ToolbarView>() {
                view.add_top_bar(&scope_banner(scope, &page));
            }
            page
        };
        let manager = with_banner(Scope::Extensions, Self::section(&manager, tr!("Extension Manager").as_ref()));
        let reconnection = with_banner(Scope::Reconnection, Self::section(&reconnection_page(), tr!("Reconnection").as_ref()));
        let accounts = with_banner(Scope::Accounts, Self::section(&AccountManagerPage::build(), tr!("Account Manager").as_ref()));
        let general = GeneralSettingsPage::build(download_limits, jdownloader).widget;
        use crate::gui::icon_key::*;
        let sections = [
            (ICON_SETTINGS, Self::section(&general, tr!("General").as_ref())),
            ("network-wired-symbolic", Self::section(&my_jdownloader_page(device), tr!("Operation Mode and MyJDownloader").as_ref())),
            (ICON_NOTIFICATIONS, Self::section(&NotificationsPage::build(), tr!("Notifications").as_ref())),
            (ICON_RECONNECT, reconnection),
            (ICON_LOGINS, accounts),
            (ICON_FILTER, Self::section(&link_filter_page(), tr!("Link filter").as_ref())),
            (ICON_PACKAGIZER, Self::section(&PackageManagerPage::build(), tr!("Package Manager").as_ref())),
            (ICON_PLUGIN, plugins_page()),
            (ICON_ADVANCEDCONFIG, advanced_page()),
            (ICON_EXTENSIONMANAGER, manager),
        ]
        .map(|(icon, page)| Section { row: Self::sidebar_row(icon, page.title().as_ref()), page });
        for section in &sections {
            listbox.append(&section.row);
        }
        listbox.select_row(Some(&sections[0].row));
        extensions.first.set(sections.len() as i32);
        // Those of the extensions are apart.
        listbox.set_header_func({
            let first = sections.len() as i32;
            move |row, _| {
                let separator = (row.index() == first).then(|| gtk4::Separator::new(gtk4::Orientation::Horizontal));
                row.set_header(separator.as_ref());
            }
        });
        let accounts = sections[4].row.clone();

        let sidebar_page = Self::section(&listbox, tr!("Settings").as_ref());

        let split = adw::NavigationSplitView::new();
        split.set_sidebar(Some(&sidebar_page));
        split.set_content(Some(&sections[0].page));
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
                let Some(row) = row else { return };
                let page = sections.iter().find(|section| section.row == *row).map(|section| section.page.clone());
                if let Some(page) = page.or_else(|| extensions.page_of(row)) {
                    split.set_content(Some(&page));
                }
            }
        });

        // What is seen is read again as if it was just opened.
        crate::gui::devices::on_change({
            let split = split.clone();
            move || if split.is_mapped() {
                split.set_visible(false);
                split.set_visible(true);
            }
        });

        let dialog = adw::Dialog::new();
        dialog.set_title(tr!("Settings").as_ref());
        dialog.set_size_request(360, 294);
        dialog.set_content_width(960);
        dialog.set_content_height(680);
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&split));
        dialog.set_child(Some(&toasts));

        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            700.0,
            adw::LengthUnit::Sp,
        ));
        narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
        dialog.add_breakpoint(narrow);

        Self { dialog, accounts }
    }

    /// Opens the dialog over `parent`.
    pub fn present(&self, parent: &adw::ApplicationWindow) {
        self.dialog.present(Some(parent));
    }

    pub fn present_accounts(&self, parent: &adw::ApplicationWindow) {
        if let Some(list) = self.accounts.parent().and_downcast::<gtk4::ListBox>() {
            list.select_row(Some(&self.accounts));
        }
        self.present(parent);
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
        // Some names are long.
        label.set_wrap(true);
        label.set_lines(2);
        label.set_margin_top(6);
        label.set_margin_bottom(6);
        label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        row_box.append(&label);

        let row = gtk4::ListBoxRow::new();
        row.set_child(Some(&row_box));
        row
    }
}
