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
use crate::gui::package_tree::longest_increasing;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum By {
    /// The one of JDownloader.
    Download,
    Name,
    Hoster,
    Size,
    Progress,
    Added,
}

impl By {
    const EVERY: [Self; 5] = [Self::Download, Self::Name, Self::Size, Self::Progress, Self::Added];

    /// What the links of a package can be put in order by, in JDownloader.
    pub(crate) fn for_links(list: ListKind) -> impl Iterator<Item = Self> {
        [Self::Name, Self::Hoster, Self::Size, Self::Progress, Self::Added]
            .into_iter()
            .filter(move |by| by.applies(list))
    }

    /// Nothing has been downloaded yet in the Link Collector.
    fn applies(self, list: ListKind) -> bool {
        list == ListKind::Downloads || self != Self::Progress
    }

    /// Its value for the action.
    pub(crate) fn id(self) -> String {
        format!("{self:?}")
    }

    pub(crate) fn title(self) -> String {
        match self {
            Self::Download => tr!("Download Order"),
            Self::Name => tr!("Name"),
            Self::Hoster => tr!("Hoster"),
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
    host: String,
    size: i64,
    progress: f64,
    added: i64,
}

impl Values {
    /// Of a package or a link.
    fn of(row: &glib::Object) -> Option<Self> {
        let row = row.downcast_ref::<glib::BoxedAnyObject>()?;
        if let Ok(package) = row.try_borrow::<PackageRow>() {
            let host = package.hosts.first().map_or("", |(host, _)| host);
            return Some(Self::new(&package.name, host, package.bytes_total, package.progress, package.added));
        }
        let link = row.try_borrow::<DownloadRow>().ok()?;
        Some(Self::new(&link.name, &link.host, link.bytes_total, link.progress, link.added))
    }

    fn new(name: &str, host: &str, size: i64, progress: f64, added: i64) -> Self {
        // Like file managers: "part2" goes before "part10".
        let name = glib::FilenameCollationKey::from(name.to_lowercase());
        Self { name, host: host.to_lowercase(), size, progress, added }
    }

    fn compare(&self, other: &Self, by: By) -> Ordering {
        match by {
            By::Download => Ordering::Equal,
            By::Name => self.name.cmp(&other.name),
            By::Hoster => self.host.cmp(&other.host),
            By::Size => self.size.cmp(&other.size),
            By::Progress => self.progress.total_cmp(&other.progress),
            By::Added => self.added.cmp(&other.added),
        }
    }

    /// Those with the same value go by hoster, and then by the others, always ascending.
    fn compare_link(&self, other: &Self, by: By, descending: bool) -> Ordering {
        let order = self.compare(other, by);
        let order = if descending { order.reverse() } else { order };
        [By::Hoster, By::Name, By::Size, By::Progress, By::Added]
            .into_iter()
            .fold(order, |order, next| order.then_with(|| self.compare(other, next)))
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
        for by in By::EVERY.into_iter().filter(|by| by.applies(list)) {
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

/// The links of a package to move for them to be in order, each with the one that it goes after,
/// 0 for the start. If they already are, the other way round.
///
/// One by one, as JDownloader leaves those that are moved together in the order they were.
pub(crate) fn moves_to_sort(links: &gio::ListStore, by: By) -> Vec<(i64, i64)> {
    let (ids, values): (Vec<i64>, Vec<Values>) = links
        .iter::<glib::Object>()
        .flatten()
        .filter_map(|link| {
            let id = link.downcast_ref::<glib::BoxedAnyObject>()?.try_borrow::<DownloadRow>().ok()?.uuid.parse::<i64>().ok()?;
            Some((id, Values::of(&link)?))
        })
        .unzip();
    let order = order_by(&values, |a, b, descending| a.compare_link(b, by, descending));
    moves(&order).into_iter().map(|(link, after)| (ids[link], after.map_or(0, |after| ids[after]))).collect()
}

/// The positions of `values` once they are in order or, if they already are, the other way round.
fn order_by<T>(values: &[T], compare: impl Fn(&T, &T, bool) -> Ordering) -> Vec<usize> {
    let descending = values.is_sorted_by(|a, b| compare(a, b, false).is_le());
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by(|a, b| compare(&values[*a], &values[*b], descending));
    order
}

/// What to move to have `order`, each after the one before, leaving in place as many as possible.
fn moves(order: &[usize]) -> Vec<(usize, Option<usize>)> {
    let in_place = longest_increasing(order);
    let after = std::iter::once(None).chain(order.iter().copied().map(Some));
    order.iter().copied().zip(after).filter(|(item, _)| in_place.binary_search(item).is_err()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_with_the_same_value_go_by_hoster_and_then_by_name() {
        let links = [("b", "z.com", 1), ("a", "z.com", 1), ("c", "a.com", 1), ("d", "z.com", 9)]
            .map(|(name, host, size)| Values::new(name, host, size, 0.0, 0));
        let order = |by| order_by(&links, |a, b, descending| a.compare_link(b, by, descending));
        assert_eq!(order(By::Size), [2, 1, 0, 3]);
        assert_eq!(order(By::Added), [2, 1, 0, 3]);
        assert_eq!(order(By::Name), [1, 0, 2, 3]);
        // The other way round, but not among those with the same value.
        let sorted = [("c", "a.com", 1), ("a", "z.com", 1), ("b", "z.com", 1), ("d", "z.com", 9)]
            .map(|(name, host, size)| Values::new(name, host, size, 0.0, 0));
        assert_eq!(order_by(&sorted, |a, b, descending| a.compare_link(b, By::Size, descending)), [3, 0, 1, 2]);
    }

    #[test]
    fn moves_only_what_is_needed_to_sort() {
        let by_number = |a: &i32, b: &i32, descending| if descending { b.cmp(a) } else { a.cmp(b) };
        for values in [vec![3, 1, 2, 5, 4], vec![5, 4, 3, 2, 1], vec![1, 2, 3], vec![2, 2, 1, 2], vec![7], vec![]] {
            let order = order_by(&values, by_number);
            let mut items: Vec<usize> = (0..values.len()).collect();
            for (item, after) in moves(&order) {
                items.retain(|other| *other != item);
                let place = after.map_or(0, |after| items.iter().position(|other| *other == after).unwrap() + 1);
                items.insert(place, item);
            }
            assert_eq!(items, order, "{values:?}");
        }
        assert_eq!(order_by(&[1, 2, 2], by_number), [1, 2, 0]);
        assert_eq!(moves(&order_by(&[3, 1, 2], by_number)), [(0, Some(2))]);
        assert!(moves(&order_by(&[1, 1], by_number)).is_empty());
    }

    #[test]
    fn compares_by_each_criterion() {
        let small = Values::new("Part2", "b.com", 1, 1.0, 20);
        let big = Values::new("part10", "a.com", 9, 0.5, 10);
        assert_eq!(small.compare(&big, By::Download), Ordering::Equal);
        assert_eq!(small.compare(&big, By::Name), Ordering::Less);
        assert_eq!(small.compare(&big, By::Hoster), Ordering::Greater);
        assert_eq!(small.compare(&big, By::Size), Ordering::Less);
        assert_eq!(small.compare(&big, By::Progress), Ordering::Greater);
        assert_eq!(small.compare(&big, By::Added), Ordering::Greater);
    }
}
