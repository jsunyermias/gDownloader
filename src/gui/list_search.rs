//! The bar to find packages and links in a list, and the button to filter them.
//!
//! Finding works like in web browsers: the names that match are highlighted, and
//! the arrows go from one to the next, without hiding the others. The filters are
//! what hides rows.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;
use gtk4::pango;

use crate::gui::cells::row_progress::{row_widget, RowState};
use crate::gui::downloads_panel::{ChildStores, DownloadRow, ListKind, PackageRow, SelectedIds};
use crate::gui::list_sort::ListSort;
use crate::gui::package_tree::{row_name, PackageTree};

/// What the links have to be to show, any of the values of each kind. Those
/// without values don't count.
#[derive(Clone, Debug, Default, PartialEq)]
struct Criteria {
    states: Vec<RowState>,
    online: Vec<Option<bool>>,
    hosts: BTreeSet<String>,
}

impl Criteria {
    fn is_empty(&self) -> bool {
        self.states.is_empty() && self.online.is_empty() && self.hosts.is_empty()
    }

    fn matches(&self, state: RowState, online: Option<bool>, host: &str) -> bool {
        (self.states.is_empty() || self.states.contains(&state))
            && (self.online.is_empty() || self.online.contains(&online))
            && (self.hosts.is_empty() || self.hosts.contains(host))
    }

    fn match_link(&self, link: &glib::Object) -> bool {
        link.downcast_ref::<glib::BoxedAnyObject>()
            .and_then(|link| link.try_borrow::<DownloadRow>().ok())
            .is_none_or(|link| self.matches(link.state, link.online, &link.host))
    }
}

/// The filters of the list, to build it with. They let everything through until
/// something is chosen.
#[derive(Clone)]
pub struct Filters {
    pub packages: gtk4::CustomFilter,
    pub links: gtk4::CustomFilter,
}

impl Default for Filters {
    fn default() -> Self {
        Self {
            packages: gtk4::CustomFilter::new(|_| true),
            links: gtk4::CustomFilter::new(|_| true),
        }
    }
}

/// How long a link that has been added stands out, with the half second that it takes to fade. The
/// style sheet has it too.
const ADDED_TIME: Duration = Duration::from_millis(5500);

/// The CSS class of the bar when it has a line for itself.
const OWN_LINE: &str = "own-line";

/// A row: its package and, if it's one, its link.
type Key = (i64, Option<String>);

fn key_of(item: &glib::BoxedAnyObject) -> Option<Key> {
    if let Ok(package) = item.try_borrow::<PackageRow>() {
        return Some((package.uuid, None));
    }
    let link = item.try_borrow::<DownloadRow>().ok()?;
    Some((link.package_uuid, Some(link.uuid.clone())))
}

pub struct ListSearch {
    list: ListKind,
    pub bar: gtk4::SearchBar,
    /// The heading of the list, which has the bar between its title and its buttons.
    heading: glib::WeakRef<gtk4::Box>,
    clamp: adw::Clamp,
    /// How wide it is in the heading.
    width: Cell<i32>,
    entry: gtk4::SearchEntry,
    count: gtk4::Label,
    arrows: [gtk4::Button; 2],
    /// To be placed by the caller, where it always shows.
    pub filter_button: gtk4::MenuButton,

    view: gtk4::ColumnView,
    selection: gtk4::MultiSelection,
    /// Those that pass the filter.
    packages: gio::ListModel,
    child_stores: ChildStores,
    expanded_state: Rc<RefCell<HashMap<i64, bool>>>,
    filters: Filters,
    sort: Rc<ListSort>,

    criteria: RefCell<Criteria>,
    /// What's looked for, as returned by [`fold`].
    query: RefCell<String>,
    /// The rows that match, in the order of the list.
    results: RefCell<Vec<Key>>,
    current: RefCell<Option<Key>>,
    /// The package that was expanded to show a result, to collapse it when going
    /// to another one.
    opened: Cell<Option<i64>>,
    /// The link that has just been added, if it's still to be told from the others, and whether
    /// it has been seen in the list.
    added: RefCell<Option<Key>>,
    added_shown: Cell<bool>,
    /// The names on screen.
    names: RefCell<HashMap<gtk4::ListItem, gtk4::Label>>,
}

impl ListSearch {
    /// `name_column` must be the one of `view`, built by
    /// `package_tree::build_name_column`, and `filters` those of `tree`.
    pub(crate) fn build(
        list: ListKind,
        view: &gtk4::ColumnView,
        name_column: &gtk4::ColumnViewColumn,
        tree: &PackageTree,
        filters: Filters,
        sort: &Rc<ListSort>,
    ) -> Rc<Self> {
        let entry = gtk4::SearchEntry::new();
        entry.set_placeholder_text(Some(tr!("Search").as_ref()));
        entry.set_hexpand(true);
        // As wide as `clamp` lets it, or less if it doesn't fit.
        entry.set_width_chars(1);
        entry.set_max_width_chars(1000);
        let count = gtk4::Label::new(None);
        count.add_css_class("dimmed");
        count.add_css_class("numeric");
        let arrow = |icon: &str, title: &str| {
            let button = gtk4::Button::from_icon_name(icon);
            button.set_tooltip_text(Some(title));
            button.set_focus_on_click(false);
            button.set_sensitive(false);
            button
        };
        let previous = arrow("go-up-symbolic", tr!("Previous Result").as_ref());
        let next = arrow("go-down-symbolic", tr!("Next Result").as_ref());
        let linked = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        linked.add_css_class("linked");
        linked.append(&previous);
        linked.append(&next);
        let filter_button = gtk4::MenuButton::new();
        let funnel = crate::gui::jd_icon::resolve(crate::gui::icon_key::ICON_FUNNEL);
        filter_button.set_child(Some(&gtk4::Image::from_gicon(&funnel)));
        filter_button.set_tooltip_text(Some(tr!("Filters").as_ref()));
        filter_button.add_css_class("flat");
        filter_button.set_valign(gtk4::Align::Center);
        let popover = gtk4::Popover::new();
        popover.add_css_class("filters");
        // Not to go past the edge of the window.
        popover.set_halign(gtk4::Align::End);
        filter_button.set_popover(Some(&popover));

        let content = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        content.append(&entry);
        content.append(&count);
        content.append(&linked);
        let clamp = adw::Clamp::new();
        clamp.set_child(Some(&content));
        let bar = gtk4::SearchBar::new();
        bar.add_css_class("list-search");
        bar.set_child(Some(&clamp));
        bar.set_hexpand(true);
        bar.set_halign(gtk4::Align::Center);
        bar.set_valign(gtk4::Align::Center);
        bar.connect_entry(&entry);
        if let Some(revealer) = bar.first_child().and_downcast::<gtk4::Revealer>() {
            revealer.set_transition_duration(200);
        }
        bar.connect_search_mode_enabled_notify(|bar| {
            if bar.is_search_mode() {
                bar.add_css_class("open");
            } else {
                bar.remove_css_class("open");
            }
        });

        let search = Rc::new(Self {
            list,
            bar,
            heading: glib::WeakRef::new(),
            clamp,
            width: Cell::new(600),
            entry,
            count,
            arrows: [previous, next],
            filter_button,
            view: view.clone(),
            selection: tree.selection.clone(),
            packages: tree.shown.clone(),
            child_stores: tree.child_stores.clone(),
            expanded_state: tree.expanded_state.clone(),
            filters,
            sort: sort.clone(),
            criteria: RefCell::default(),
            query: RefCell::default(),
            results: RefCell::default(),
            current: RefCell::default(),
            opened: Cell::default(),
            added: RefCell::default(),
            added_shown: Cell::default(),
            names: RefCell::default(),
        });
        search.connect(name_column, &popover);
        sort.connect_changed({
            let search = Rc::downgrade(&search);
            move || {
                if let Some(search) = search.upgrade() {
                    search.update();
                }
            }
        });
        search
    }

    /// Puts the bar in the heading of the list, after its title.
    pub fn place_in(&self, heading: &gtk4::Box) {
        self.heading.set(Some(heading));
        self.set_own_line(false);
    }

    /// Whether the bar has a line for itself, over the heading, which has no space for it in the
    /// narrowest windows.
    pub fn set_own_line(&self, is_own: bool) {
        let Some((heading, page)) = self.heading.upgrade().and_then(|heading| {
            let page = heading.parent().and_downcast::<gtk4::Box>()?;
            Some((heading, page))
        }) else {
            return;
        };
        // It's lost when the bar is moved.
        let has_focus = self.entry.focus_child().is_some();
        if let Some(parent) = self.bar.parent().and_downcast::<gtk4::Box>() {
            parent.remove(&self.bar);
        }
        let title = heading.last_child().and_then(|buttons| buttons.prev_sibling());
        if let Some(title) = &title {
            // For the buttons to stay at the end without the bar.
            title.set_hexpand(is_own);
        }
        let transition = if is_own {
            self.bar.add_css_class(OWN_LINE);
            self.bar.set_halign(gtk4::Align::Fill);
            page.insert_child_after(&self.bar, heading.prev_sibling().as_ref());
            gtk4::RevealerTransitionType::SlideDown
        } else {
            self.bar.remove_css_class(OWN_LINE);
            self.bar.set_halign(gtk4::Align::Center);
            heading.insert_child_after(&self.bar, title.as_ref());
            // It would come down from the middle of the heading, cut. The style sheet makes it grow.
            gtk4::RevealerTransitionType::Crossfade
        };
        if let Some(revealer) = self.bar.first_child().and_downcast::<gtk4::Revealer>() {
            revealer.set_transition_type(transition);
        }
        self.clamp_bar();
        if has_focus {
            let position = self.entry.position();
            self.entry.grab_focus();
            self.entry.set_position(position);
        }
    }

    fn connect(self: &Rc<Self>, name_column: &gtk4::ColumnViewColumn, popover: &gtk4::Popover) {
        self.entry.connect_search_changed({
            let search = Rc::downgrade(self);
            move |entry| {
                if let Some(search) = search.upgrade() {
                    search.query.replace(fold(&entry.text()).0);
                    search.update();
                    search.show_current();
                }
            }
        });
        for (button, forward) in self.arrows.iter().zip([false, true]) {
            let search = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(search) = search.upgrade() {
                    search.go(forward);
                }
            });
        }
        let on_entry = |forward: bool| {
            let search = Rc::downgrade(self);
            move |_: &gtk4::SearchEntry| {
                if let Some(search) = search.upgrade() {
                    search.go(forward);
                }
            }
        };
        self.entry.connect_activate(on_entry(true));
        // Ctrl+G and Ctrl+Shift+G.
        self.entry.connect_next_match(on_entry(true));
        self.entry.connect_previous_match(on_entry(false));
        let keys = gtk4::EventControllerKey::new();
        keys.connect_key_pressed({
            let search = Rc::downgrade(self);
            move |_, key, _, _| {
                use gtk4::gdk::Key;
                let forward = match key {
                    Key::Down | Key::KP_Down => true,
                    // Without Shift, it's `activate`.
                    Key::Up | Key::KP_Up | Key::Return | Key::KP_Enter => false,
                    _ => return glib::Propagation::Proceed,
                };
                if let Some(search) = search.upgrade() {
                    search.go(forward);
                }
                glib::Propagation::Stop
            }
        });
        self.entry.add_controller(keys);

        self.bar.connect_search_mode_enabled_notify({
            let search = Rc::downgrade(self);
            move |bar| {
                let Some(search) = search.upgrade().filter(|_| !bar.is_search_mode()) else {
                    return;
                };
                search.entry.set_text("");
                search.query.take();
                search.current.take();
                search.opened.take();
                search.update();
                crate::gui::downloads_panel::focus_list(&search.view);
            }
        });
        // Once the user does something in the list, what's expanded stays so.
        let focus = gtk4::EventControllerFocus::new();
        focus.connect_enter({
            let search = Rc::downgrade(self);
            move |_| {
                if let Some(search) = search.upgrade() {
                    search.opened.take();
                }
            }
        });
        self.view.add_controller(focus);

        self.filter_button.set_create_popup_func({
            let (search, popover) = (Rc::downgrade(self), popover.downgrade());
            move |_| {
                if let Some((search, popover)) = search.upgrade().zip(popover.upgrade()) {
                    popover.set_child(Some(&search.filter_options()));
                }
            }
        });

        let Some(factory) = name_column.factory().and_downcast::<gtk4::SignalListItemFactory>() else {
            return;
        };
        factory.connect_bind({
            let search = Rc::downgrade(self);
            move |_, list_item| {
                let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                if let Some((search, label)) = search.upgrade().zip(row_name(list_item)) {
                    search.highlight(list_item, &label);
                    search.names.borrow_mut().insert(list_item.clone(), label);
                    // A new row isn't in the view yet, so its border has to wait. But
                    // with a priority that beats its first draw.
                    if row_widget(list_item).is_none() {
                        let (search, list_item) = (Rc::downgrade(&search), list_item.clone());
                        glib::idle_add_local_full(glib::Priority::HIGH, move || {
                            if let Some(search) = search.upgrade() {
                                if let Some(label) = search.names.borrow().get(&list_item) {
                                    search.highlight(&list_item, label);
                                }
                            }
                            glib::ControlFlow::Break
                        });
                    }
                }
            }
        });
        factory.connect_unbind({
            let search = Rc::downgrade(self);
            move |_, list_item| {
                if let Some(search) = search.upgrade() {
                    search.names.borrow_mut().remove(list_item.downcast_ref::<gtk4::ListItem>().unwrap());
                }
            }
        });
    }

    /// Sets how wide the bar is, if there's space for it.
    pub fn set_width(&self, width: i32) {
        self.width.set(width);
        self.clamp_bar();
    }

    fn clamp_bar(&self) {
        // All of its own line.
        let width = if self.bar.has_css_class(OWN_LINE) { i32::from(i16::MAX) } else { self.width.get() };
        self.clamp.set_tightening_threshold(width);
        self.clamp.set_maximum_size(width);
    }

    /// Opens the bar, or goes back to it.
    pub fn open(&self) {
        self.bar.set_search_mode(true);
        self.entry.grab_focus();
    }

    /// To call when the rows of the list have changed.
    pub fn rows_changed(self: &Rc<Self>) {
        if !self.criteria.borrow().is_empty() {
            self.filters.links.changed(gtk4::FilterChange::Different);
            self.filters.packages.changed(gtk4::FilterChange::Different);
        }
        if !self.query.borrow().is_empty() {
            self.update();
        }
        self.show_added();
    }

    /// Makes a link that has been added stand out for a while, once it's in the list.
    pub fn mark_added(self: &Rc<Self>, package: i64, link: i64) {
        self.added.replace(Some((package, Some(link.to_string()))));
        self.added_shown.set(false);
        self.show_added();
    }

    fn show_added(self: &Rc<Self>) {
        let Some(added) = self.added.borrow().clone().filter(|_| !self.added_shown.get()) else {
            return;
        };
        self.set_expanded(added.0, true);
        let Some(row) = self.find_row(&added) else { return };
        self.added_shown.set(true);
        self.view.scroll_to(row.position(), None, gtk4::ListScrollFlags::NONE, None);
        self.highlight_all();
        let search = Rc::downgrade(self);
        glib::timeout_add_local_once(ADDED_TIME, move || {
            // There may be a newer one.
            if let Some(search) = search.upgrade().filter(|search| search.added.borrow().as_ref() == Some(&added)) {
                search.added.take();
                search.highlight_all();
            }
        });
    }

    pub fn clear_filters(&self) {
        self.set_criteria(Criteria::default());
    }

    /// Whether `link` passes the filter.
    pub fn is_shown(&self, link: &glib::BoxedAnyObject) -> bool {
        self.criteria.borrow().match_link(link.upcast_ref())
    }

    fn set_criteria(&self, criteria: Criteria) {
        if *self.criteria.borrow() == criteria {
            return;
        }
        self.criteria.replace(criteria.clone());
        if criteria.is_empty() {
            self.filter_button.remove_css_class("accent");
        } else {
            self.filter_button.add_css_class("accent");
        }
        let selected = SelectedIds::of(&self.selection);
        let links = criteria.clone();
        self.filters.links.set_filter_func(move |link| links.match_link(link));
        let child_stores = self.child_stores.clone();
        self.filters.packages.set_filter_func(move |package| {
            if criteria.is_empty() {
                return true;
            }
            let Some(package) = package.downcast_ref::<glib::BoxedAnyObject>() else {
                return true;
            };
            let Ok(package) = package.try_borrow::<PackageRow>() else {
                return true;
            };
            let links = child_stores.borrow().get(&package.uuid).cloned();
            links.is_some_and(|links| links.iter::<glib::Object>().flatten().any(|link| criteria.match_link(&link)))
        });
        selected.restore(&self.selection);
        self.update();
    }

    /// What's in the popover of the filters.
    fn filter_options(self: &Rc<Self>) -> gtk4::Widget {
        let options = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let clear = gtk4::Button::with_label(tr!("Clear Filters").as_ref());
        clear.set_sensitive(!self.criteria.borrow().is_empty());
        let checks: Rc<RefCell<Vec<gtk4::CheckButton>>> = Rc::default();
        let add_title = |title: &str| {
            let label = gtk4::Label::new(Some(title));
            label.add_css_class("heading");
            label.set_xalign(0.0);
            options.append(&label);
        };
        // How many hosters are chosen, as they are in another page.
        let hosts_chosen = gtk4::Label::builder().css_classes(["dimmed", "numeric"]).build();
        let show_hosts_chosen = {
            let label = hosts_chosen.clone();
            move |criteria: &Criteria| {
                let count = criteria.hosts.len();
                label.set_text(&if count > 0 { count.to_string() } else { String::new() });
            }
        };
        show_hosts_chosen(&self.criteria.borrow());
        let add = |list: &gtk4::Box, title: &str, active: bool, change: Box<dyn Fn(&mut Criteria, bool)>| {
            let check = gtk4::CheckButton::with_label(title);
            check.set_active(active);
            let (search, clear, show_hosts_chosen) = (Rc::downgrade(self), clear.clone(), show_hosts_chosen.clone());
            check.connect_toggled(move |check| {
                if let Some(search) = search.upgrade() {
                    let mut criteria = search.criteria.borrow().clone();
                    change(&mut criteria, check.is_active());
                    clear.set_sensitive(!criteria.is_empty());
                    show_hosts_chosen(&criteria);
                    search.set_criteria(criteria);
                }
            });
            list.append(&check);
            checks.borrow_mut().push(check);
        };
        let chosen = self.criteria.borrow().clone();

        add_title(tr!("Status").as_ref());
        let in_downloads = [
            (tr!("In Progress"), RowState::Active),
            (tr!("Slow Mode"), RowState::Paused),
            (tr!("Stopped"), RowState::Stopped),
            (tr!("Not Started"), RowState::Waiting),
            (tr!("Finished"), RowState::Finished),
            (tr!("With Errors"), RowState::Failed),
        ];
        let states = in_downloads.into_iter().filter(|_| self.list == ListKind::Downloads);
        for (title, state) in states.chain([(tr!("Inactive"), RowState::Disabled)]) {
            let change = move |criteria: &mut Criteria, on| {
                criteria.states.retain(|other| *other != state);
                if on {
                    criteria.states.push(state);
                }
            };
            add(&options, title.as_ref(), chosen.states.contains(&state), Box::new(change));
        }
        add_title(tr!("Availability").as_ref());
        for (title, online) in
            [(tr!("Online"), Some(true)), (tr!("Offline"), Some(false)), (tr!("Not checked"), None)]
        {
            let change = move |criteria: &mut Criteria, on| {
                criteria.online.retain(|other| *other != online);
                if on {
                    criteria.online.push(online);
                }
            };
            add(&options, title.as_ref(), chosen.online.contains(&online), Box::new(change));
        }
        // Those there are, and the chosen ones even if they no longer are.
        let mut hosts = chosen.hosts.clone();
        for links in self.child_stores.borrow().values() {
            for link in links.iter::<glib::BoxedAnyObject>().flatten() {
                hosts.insert(link.borrow::<DownloadRow>().host.clone());
            }
        }
        hosts.remove("");
        let has_hosts = !hosts.is_empty();
        let hosts_list = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        // For the bar to scroll.
        hosts_list.set_margin_end(12);
        for host in hosts {
            let active = chosen.hosts.contains(&host);
            let title = host.clone();
            let change = move |criteria: &mut Criteria, on| {
                if on {
                    criteria.hosts.insert(host.clone());
                } else {
                    criteria.hosts.remove(&host);
                }
            };
            add(&hosts_list, &title, active, Box::new(change));
        }

        clear.connect_clicked(move |_| {
            for check in checks.borrow().iter() {
                check.set_active(false);
            }
        });
        let scroll = gtk4::ScrolledWindow::builder()
            .child(&options)
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(480)
            .build();
        let pages = gtk4::Stack::builder()
            .transition_type(gtk4::StackTransitionType::SlideLeftRight)
            .vhomogeneous(false)
            .interpolate_size(true)
            .build();
        pages.add_child(&scroll);
        if has_hosts {
            options.append(&hosters_page(&pages, &scroll, &hosts_list, &hosts_chosen));
        }
        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        content.append(&pages);
        content.append(&clear);
        content.upcast()
    }

    /// Looks for the results again, and shows how many there are.
    fn update(&self) {
        let query = self.query.borrow().clone();
        let mut results = Vec::new();
        if !query.is_empty() {
            for package in self.packages.iter::<glib::Object>().flatten() {
                let Ok(package) = package.downcast::<glib::BoxedAnyObject>() else {
                    continue;
                };
                let package = package.borrow::<PackageRow>();
                if is_match(&package.name, &query) {
                    results.push((package.uuid, None));
                }
                let links = self.child_stores.borrow().get(&package.uuid).cloned();
                let links = links.iter().flat_map(|links| links.iter::<glib::BoxedAnyObject>().flatten());
                let mut links: Vec<_> = links.filter(|link| self.is_shown(link)).collect();
                self.sort.sort(&mut links);
                for link in links {
                    let link = link.borrow::<DownloadRow>();
                    if is_match(&link.name, &query) {
                        results.push((package.uuid, Some(link.uuid.clone())));
                    }
                }
            }
        }
        let is_result = self.current.borrow().as_ref().is_some_and(|current| results.contains(current));
        if !is_result {
            self.current.replace(results.first().cloned());
        }
        let position = self.current.borrow().as_ref().and_then(|current| results.iter().position(|key| key == current));
        self.count.set_text(&match position {
            Some(position) => format!("{}/{}", position + 1, results.len()),
            None if query.is_empty() => String::new(),
            None => tr!("No Results Found").to_string(),
        });
        if position.is_none() && !query.is_empty() {
            self.entry.add_css_class("error");
        } else {
            self.entry.remove_css_class("error");
        }
        for button in &self.arrows {
            button.set_sensitive(!results.is_empty());
        }
        self.results.replace(results);
        self.highlight_all();
    }

    /// Goes to the next result, or to the previous one, starting over at the end.
    fn go(&self, forward: bool) {
        let target = {
            let results = self.results.borrow();
            if results.is_empty() {
                return;
            }
            let current = self.current.borrow();
            let position = current.as_ref().and_then(|current| results.iter().position(|key| key == current));
            let count = results.len();
            let target = match position {
                Some(position) if forward => (position + 1) % count,
                Some(position) => (position + count - 1) % count,
                None => 0,
            };
            results[target].clone()
        };
        self.current.replace(Some(target));
        self.update();
        self.show_current();
    }

    /// Scrolls to the current result, expanding its package if it's a link.
    fn show_current(&self) {
        let Some((package, link)) = self.current.borrow().clone() else {
            return;
        };
        if let Some(opened) = self.opened.get().filter(|opened| *opened != package) {
            self.opened.take();
            self.set_expanded(opened, false);
        }
        if link.is_some() && self.set_expanded(package, true) {
            self.opened.set(Some(package));
        }
        if let Some(row) = self.find_row(&(package, link)) {
            self.view.scroll_to(row.position(), None, gtk4::ListScrollFlags::NONE, None);
        }
    }

    /// Returns whether it wasn't so already.
    fn set_expanded(&self, package: i64, expanded: bool) -> bool {
        let Some(row) = self.find_row(&(package, None)).filter(|row| row.is_expanded() != expanded) else {
            return false;
        };
        // Those that aren't on screen take it from here once they are.
        self.expanded_state.borrow_mut().insert(package, expanded);
        row.set_expanded(expanded);
        true
    }

    fn find_row(&self, key: &Key) -> Option<gtk4::TreeListRow> {
        (0..self.selection.n_items())
            .filter_map(|position| self.selection.item(position).and_downcast::<gtk4::TreeListRow>())
            .find(|row| {
                let item = row.item().and_downcast::<glib::BoxedAnyObject>();
                item.and_then(|item| key_of(&item)).as_ref() == Some(key)
            })
    }

    fn highlight_all(&self) {
        for (list_item, label) in self.names.borrow().iter() {
            self.highlight(list_item, label);
        }
    }

    fn highlight(&self, list_item: &gtk4::ListItem, label: &gtk4::Label) {
        let name = label.text();
        let item = list_item.item().and_downcast::<gtk4::TreeListRow>().and_then(|row| row.item());
        let key = item.and_downcast::<glib::BoxedAnyObject>().and_then(|item| key_of(&item));
        // The item at the end isn't a row (see `package_info`).
        let found = if key.is_some() { find(&name, &self.query.borrow()) } else { Vec::new() };
        let is_current = !found.is_empty() && key == *self.current.borrow();
        if let Some(row) = row_widget(list_item) {
            let is_added = key.is_some() && key == *self.added.borrow();
            for (class, on) in
                [("search-match", !found.is_empty()), ("current-match", is_current), ("just-added", is_added)]
            {
                if on {
                    row.add_css_class(class);
                } else {
                    row.remove_css_class(class);
                }
            }
        }
        // For the first one not to be in the part that is left out.
        let at_the_end = found.first().is_some_and(|range| range.start > name.len() / 2);
        label.set_ellipsize(if at_the_end { pango::EllipsizeMode::Start } else { pango::EllipsizeMode::End });
        if found.is_empty() {
            label.remove_css_class("search-result");
            label.set_attributes(None);
            return;
        }
        label.add_css_class("search-result");
        // The orange and yellow of GNOME's palette, as black is legible on both. The
        // style sheet has those of the border.
        let (red, green, blue) = if is_current { (0xff, 0x78, 0x00) } else { (0xf9, 0xf0, 0x6b) };
        let attributes = pango::AttrList::new();
        for range in found {
            for mut color in [
                pango::AttrColor::new_background(red * 0x101, green * 0x101, blue * 0x101),
                pango::AttrColor::new_foreground(0, 0, 0),
            ] {
                color.set_start_index(range.start as u32);
                color.set_end_index(range.end as u32);
                attributes.insert(color);
            }
        }
        label.set_attributes(Some(&attributes));
    }
}

/// `text` without the differences that don't matter when searching: case and
/// accents. Also tells which part of `text` each of its bytes comes from.
fn fold(text: &str) -> (String, Vec<Range<usize>>) {
    let mut folded = String::with_capacity(text.len());
    let mut origins: Vec<Range<usize>> = Vec::with_capacity(text.len());
    for (start, char) in text.char_indices() {
        let end = start + char.len_utf8();
        let before = folded.len();
        if char.is_ascii() {
            folded.push(char.to_ascii_lowercase());
        } else {
            let decomposed = decompose(char);
            let is_accent = |char: &char| ('\u{300}'..='\u{36f}').contains(char);
            folded.extend(decomposed.chars().filter(|char| !is_accent(char)).flat_map(char::to_lowercase));
        }
        if folded.len() == before {
            // An accent on its own goes with the letter before it.
            if let Some(end_of_last) = origins.last().map(|last| last.end) {
                for origin in origins.iter_mut().rev().take_while(|origin| origin.end == end_of_last) {
                    origin.end = end;
                }
            }
        }
        origins.resize(folded.len(), start..end);
    }
    (folded, origins)
}

/// The letters and accents that `char` is made of.
fn decompose(char: char) -> glib::GString {
    let mut buffer = [0; 4];
    let text = char.encode_utf8(&mut buffer);
    // SAFETY: `text` is valid UTF-8 of the given length, and what's returned, which
    // is only null for invalid text, is ours to free.
    unsafe {
        use glib::translate::from_glib_full;
        from_glib_full(glib::ffi::g_utf8_normalize(
            text.as_ptr().cast(),
            text.len() as isize,
            glib::ffi::G_NORMALIZE_ALL,
        ))
    }
}

fn is_match(text: &str, query: &str) -> bool {
    fold(text).0.contains(query)
}

/// Where `query`, as returned by [`fold`], is in `text`.
fn find(text: &str, query: &str) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    let (folded, origins) = fold(text);
    folded
        .match_indices(query)
        .map(|(start, found)| origins[start].start..origins[start + found.len() - 1].end)
        .collect()
}

/// Adds a page to `pages` with `hosters`, which scrolls to be no taller than `first`, the
/// page with the other filters. Returns the button that opens it, for that page, as a submenu
/// has. `chosen` tells how many are chosen.
fn hosters_page(
    pages: &gtk4::Stack,
    first: &gtk4::ScrolledWindow,
    hosters: &gtk4::Box,
    chosen: &gtk4::Label,
) -> gtk4::Button {
    let title = gtk4::Label::builder().label(tr!("Hosters")).xalign(0.0).hexpand(true).build();
    let content = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    content.append(&title);
    content.append(chosen);
    content.append(&gtk4::Image::from_icon_name("go-next-symbolic"));
    let open = gtk4::Button::builder().child(&content).css_classes(["flat", "submenu"]).build();

    let title = gtk4::Label::builder().label(tr!("Hosters")).css_classes(["heading"]).build();
    let header = gtk4::CenterBox::new();
    header.set_start_widget(Some(&gtk4::Image::from_icon_name("go-previous-symbolic")));
    header.set_center_widget(Some(&title));
    let back = gtk4::Button::builder().child(&header).css_classes(["flat", "submenu"]).build();
    let scroll = gtk4::ScrolledWindow::builder()
        .child(hosters)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .propagate_natural_height(true)
        .build();
    let page = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    page.append(&back);
    page.append(&scroll);
    pages.add_child(&page);

    open.connect_clicked({
        let (pages, first, page) = (pages.downgrade(), first.downgrade(), page.downgrade());
        let (back, scroll) = (back.downgrade(), scroll.downgrade());
        move |_| {
            let Some(((pages, first), page)) = pages.upgrade().zip(first.upgrade()).zip(page.upgrade()) else {
                return;
            };
            let Some((back, scroll)) = back.upgrade().zip(scroll.upgrade()) else {
                return;
            };
            let header = back.measure(gtk4::Orientation::Vertical, -1).1 + page.spacing();
            scroll.set_max_content_height((first.height() - header).max(1));
            pages.set_visible_child(&page);
            back.grab_focus();
        }
    });
    back.connect_clicked({
        let (pages, first, open) = (pages.downgrade(), first.downgrade(), open.downgrade());
        move |_| {
            if let Some(((pages, first), open)) = pages.upgrade().zip(first.upgrade()).zip(open.upgrade()) {
                pages.set_visible_child(&first);
                open.grab_focus();
            }
        }
    });
    open
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found<'a>(text: &'a str, query: &str) -> Vec<&'a str> {
        find(text, &fold(query).0).into_iter().map(|range| &text[range]).collect()
    }

    #[test]
    fn finds_regardless_of_case_and_accents() {
        assert_eq!(found("Debian 13 DVD", "dvd"), ["DVD"]);
        assert_eq!(found("Canción de Ángel", "CANCION"), ["Canción"]);
        assert_eq!(found("cancion", "canción"), ["cancion"]);
        assert_eq!(found("aXaxa", "xa"), ["Xa", "xa"]);
        // Accents apart from their letters.
        assert_eq!(found("cafe\u{301}s", "cafe"), ["cafe\u{301}"]);
        // A character that becomes several.
        assert_eq!(found("oﬃce", "f"), ["ﬃ", "ﬃ"]);
        assert_eq!(found("日本語", "本"), ["本"]);
        assert!(found("Debian", "x").is_empty());
        assert!(found("Debian", "").is_empty());
    }

    #[test]
    fn criteria_combine() {
        let mut criteria = Criteria::default();
        assert!(criteria.matches(RowState::Active, None, "a.com"));
        criteria.states = vec![RowState::Active, RowState::Failed];
        assert!(criteria.matches(RowState::Failed, None, "a.com"));
        assert!(!criteria.matches(RowState::Finished, None, "a.com"));
        criteria.hosts.insert("b.com".to_string());
        assert!(!criteria.matches(RowState::Failed, None, "a.com"));
        assert!(criteria.matches(RowState::Failed, None, "b.com"));
        criteria.online = vec![Some(true)];
        assert!(!criteria.matches(RowState::Failed, None, "b.com"));
        assert!(criteria.matches(RowState::Failed, Some(true), "b.com"));
    }
}
