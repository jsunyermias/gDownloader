//! The button to sort a list of packages.
//!
//! It only changes how they are shown. In JDownloader their order is the one they
//! are downloaded in, which is what shows unless something else is chosen.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;

use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;

use crate::gui::downloads_panel::{DownloadRow, ListKind, PackageRow, SelectedIds};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    /// The one of JDownloader.
    Download,
    Name,
    Size,
    Progress,
    Added,
}

impl By {
    const EVERY: [Self; 5] = [Self::Download, Self::Name, Self::Size, Self::Progress, Self::Added];

    /// Its value for the action.
    fn id(self) -> String {
        format!("{self:?}")
    }

    fn title(self) -> String {
        match self {
            Self::Download => tr!("Download Order"),
            Self::Name => tr!("Name"),
            Self::Size => tr!("Size"),
            Self::Progress => tr!("Progress"),
            Self::Added => tr!("Added"),
        }
        .to_string()
    }
}

/// How the list is sorted, to build it with. They leave it as it is until
/// something is chosen.
#[derive(Clone)]
pub struct Sorters {
    pub packages: gtk4::CustomSorter,
    pub links: gtk4::CustomSorter,
}

impl Default for Sorters {
    fn default() -> Self {
        let sorter = || {
            let sorter = gtk4::CustomSorter::new(|_, _| gtk4::Ordering::Equal);
            sorter.unset_sort_func();
            sorter
        };
        Self { packages: sorter(), links: sorter() }
    }
}

/// What rows are sorted by.
struct Values {
    name: glib::FilenameCollationKey,
    size: i64,
    progress: f64,
    added: i64,
}

impl Values {
    /// Of a package or a link.
    fn of(row: &glib::Object) -> Option<Self> {
        let row = row.downcast_ref::<glib::BoxedAnyObject>()?;
        if let Ok(package) = row.try_borrow::<PackageRow>() {
            return Some(Self::new(&package.name, package.bytes_total, package.progress, package.added));
        }
        let link = row.try_borrow::<DownloadRow>().ok()?;
        Some(Self::new(&link.name, link.bytes_total, link.progress, link.added))
    }

    fn new(name: &str, size: i64, progress: f64, added: i64) -> Self {
        // Like file managers: "part2" goes before "part10".
        Self { name: glib::FilenameCollationKey::from(name.to_lowercase()), size, progress, added }
    }

    fn compare(&self, other: &Self, by: By) -> Ordering {
        match by {
            By::Download => Ordering::Equal,
            By::Name => self.name.cmp(&other.name),
            By::Size => self.size.cmp(&other.size),
            By::Progress => self.progress.total_cmp(&other.progress),
            By::Added => self.added.cmp(&other.added),
        }
    }
}

fn compare(a: &glib::Object, b: &glib::Object, by: By, descending: bool) -> Ordering {
    let Some((a, b)) = Values::of(a).zip(Values::of(b)) else {
        return Ordering::Equal;
    };
    let order = a.compare(&b, by);
    if descending { order.reverse() } else { order }
}

pub struct ListSort {
    /// To be placed by the caller.
    pub button: gtk4::MenuButton,
    by: gio::SimpleAction,
    descending: gio::SimpleAction,
    selection: gtk4::MultiSelection,
    sorters: Sorters,
    on_changed: RefCell<Vec<Box<dyn Fn()>>>,
}

impl ListSort {
    /// `sorters` must be those `selection` was built with.
    pub fn build(list: ListKind, selection: &gtk4::MultiSelection, sorters: Sorters) -> Rc<Self> {
        let button = gtk4::MenuButton::new();
        button.set_icon_name("view-sort-descending-symbolic");
        button.set_tooltip_text(Some(tr!("Sort By").as_ref()));
        button.add_css_class("flat");
        button.set_valign(gtk4::Align::Center);
        let (criteria, directions) = (gio::Menu::new(), gio::Menu::new());
        // Nothing has been downloaded yet in the Link Collector.
        let shown = |by: &By| list == ListKind::Downloads || *by != By::Progress;
        for by in By::EVERY.into_iter().filter(shown) {
            criteria.append(Some(&by.title()), Some(&format!("sort.by::{}", by.id())));
        }
        for (title, value) in [(tr!("Ascending"), "false"), (tr!("Descending"), "true")] {
            directions.append(Some(title.as_ref()), Some(&format!("sort.descending({value})")));
        }
        let menu = gio::Menu::new();
        menu.append_section(None, &criteria);
        menu.append_section(None, &directions);
        button.set_menu_model(Some(&menu));
        if let Some(popover) = button.popover() {
            // Not to go past the edge of the window.
            popover.set_halign(gtk4::Align::End);
        }

        let by = gio::SimpleAction::new_stateful(
            "by",
            Some(glib::VariantTy::STRING),
            &By::Download.id().to_variant(),
        );
        let descending =
            gio::SimpleAction::new_stateful("descending", Some(glib::VariantTy::BOOLEAN), &false.to_variant());
        descending.set_enabled(false);
        let actions = gio::SimpleActionGroup::new();
        actions.add_action(&by);
        actions.add_action(&descending);
        button.insert_action_group("sort", Some(&actions));

        let sort = Rc::new(Self {
            button,
            by,
            descending,
            selection: selection.clone(),
            sorters,
            on_changed: RefCell::default(),
        });
        for action in [&sort.by, &sort.descending] {
            let sort = Rc::downgrade(&sort);
            action.connect_state_notify(move |_| {
                if let Some(sort) = sort.upgrade() {
                    sort.apply();
                }
            });
        }
        sort
    }

    fn criteria(&self) -> (By, bool) {
        let by = self.by.state().and_then(|by| by.get::<String>());
        let by = By::EVERY.into_iter().find(|other| Some(other.id()) == by);
        let descending = self.descending.state().and_then(|descending| descending.get::<bool>());
        (by.unwrap_or(By::Download), descending.unwrap_or(false))
    }

    fn apply(&self) {
        let (by, descending) = self.criteria();
        self.descending.set_enabled(by != By::Download);
        if by == By::Download {
            self.button.remove_css_class("accent");
        } else {
            self.button.add_css_class("accent");
        }
        let selected = SelectedIds::of(&self.selection);
        for sorter in [&self.sorters.links, &self.sorters.packages] {
            if by == By::Download {
                sorter.unset_sort_func();
            } else {
                sorter.set_sort_func(move |a, b| compare(a, b, by, descending).into());
            }
        }
        selected.restore(&self.selection);
        for changed in self.on_changed.borrow().iter() {
            changed();
        }
    }

    /// To call when the user sorts the list, once it is.
    pub fn connect_changed(&self, changed: impl Fn() + 'static) {
        self.on_changed.borrow_mut().push(Box::new(changed));
    }

    /// Whether the list isn't in the order of JDownloader.
    pub fn is_sorted(&self) -> bool {
        self.criteria().0 != By::Download
    }

    /// To call when the rows of the list have changed.
    pub fn rows_changed(&self) {
        if self.is_sorted() {
            for sorter in [&self.sorters.links, &self.sorters.packages] {
                sorter.changed(gtk4::SorterChange::Different);
            }
        }
    }

    /// Puts the links of a package in the order they are shown.
    pub fn sort(&self, links: &mut [glib::BoxedAnyObject]) {
        let (by, descending) = self.criteria();
        if by != By::Download {
            links.sort_by(|a, b| compare(a.upcast_ref(), b.upcast_ref(), by, descending));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_by_each_criterion() {
        let small = Values::new("Part2", 1, 1.0, 20);
        let big = Values::new("part10", 9, 0.5, 10);
        assert_eq!(small.compare(&big, By::Download), Ordering::Equal);
        assert_eq!(small.compare(&big, By::Name), Ordering::Less);
        assert_eq!(small.compare(&big, By::Size), Ordering::Less);
        assert_eq!(small.compare(&big, By::Progress), Ordering::Greater);
        assert_eq!(small.compare(&big, By::Added), Ordering::Greater);
    }
}
