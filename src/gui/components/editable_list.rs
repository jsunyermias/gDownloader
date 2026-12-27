use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk4::gio;

use super::rows;

/// How an [`EditableList`] shows and changes its items.
pub struct ListActions<T> {
    /// The title and the subtitle of an item.
    pub describe: fn(&T) -> (String, String),
    pub is_enabled: fn(&T) -> bool,
    pub set_enabled: fn(&mut T, bool),
    /// What the button at the end adds, once edited.
    pub create: fn() -> T,
    /// Lets the user edit an item, and calls the function if they save it.
    pub edit: fn(&gtk4::Widget, T, Rc<dyn Fn(T)>),
    /// Copies an item, if they can be duplicated. The order of those also matters.
    pub duplicate: Option<fn(&T) -> T>,
    pub save: Box<dyn Fn(&[T])>,
}

/// A boxed list of things that can be enabled, edited, added and removed.
/// Clicking one edits it, and the rest is in the menu at its end.
pub struct EditableList<T> {
    pub group: adw::PreferencesGroup,
    items: RefCell<Vec<T>>,
    rows: RefCell<Vec<adw::ActionRow>>,
    add_row: adw::ButtonRow,
    actions: ListActions<T>,
}

impl<T: Clone + 'static> EditableList<T> {
    pub fn new(title: &str, actions: ListActions<T>) -> Rc<Self> {
        let add_row = adw::ButtonRow::builder()
            .title(tr!("Add").to_string())
            .start_icon_name("list-add-symbolic")
            .build();
        let list = Rc::new(Self {
            group: rows::group(title, "", &[add_row.upcast_ref()]),
            items: RefCell::default(),
            rows: RefCell::default(),
            add_row,
            actions,
        });
        list.add_row.connect_activated({
            // Not weak: this is what keeps the list for as long as its widgets.
            let list = list.clone();
            move |row| {
                let list = list.clone();
                let item = (list.actions.create)();
                (list.actions.edit)(row.upcast_ref(), item, Rc::new(move |item| list.push(item)));
            }
        });
        list
    }

    /// Replaces the items with those that JDownloader has.
    pub fn load(self: &Rc<Self>, items: Vec<T>) {
        self.items.replace(items);
        self.show();
    }

    pub fn push(self: &Rc<Self>, item: T) {
        self.change(|items| items.push(item));
    }

    fn change(self: &Rc<Self>, change: impl FnOnce(&mut Vec<T>)) {
        change(&mut self.items.borrow_mut());
        (self.actions.save)(&self.items.borrow());
        self.show();
    }

    fn show(self: &Rc<Self>) {
        for row in self.rows.take() {
            self.group.remove(&row);
        }
        // After the rows.
        self.group.remove(&self.add_row);
        let count = self.items.borrow().len();
        let rows: Vec<_> = (0..count).map(|index| self.build_row(index, count)).collect();
        for row in &rows {
            self.group.add(row);
        }
        self.group.add(&self.add_row);
        self.rows.replace(rows);
    }

    fn build_row(self: &Rc<Self>, index: usize, count: usize) -> adw::ActionRow {
        let items = self.items.borrow();
        let item = &items[index];
        let (title, subtitle) = (self.actions.describe)(item);
        let row = adw::ActionRow::builder()
            .use_markup(false)
            .title(title)
            .subtitle(subtitle)
            .activatable(true)
            .build();

        let switch = gtk4::Switch::builder()
            .valign(gtk4::Align::Center)
            .active((self.actions.is_enabled)(item))
            .tooltip_text(tr!("Enabled").to_string())
            .build();
        switch.connect_active_notify({
            let list = Rc::downgrade(self);
            move |switch| {
                let Some(list) = list.upgrade() else { return };
                if let Some(item) = list.items.borrow_mut().get_mut(index) {
                    (list.actions.set_enabled)(item, switch.is_active());
                }
                (list.actions.save)(&list.items.borrow());
            }
        });
        row.add_suffix(&switch);
        row.add_suffix(&self.build_menu(&row, index, count));

        row.connect_activated({
            let list = Rc::downgrade(self);
            move |row| {
                let Some(list) = list.upgrade() else { return };
                let Some(item) = list.items.borrow().get(index).cloned() else { return };
                let edit = list.actions.edit;
                let on_save = move |saved| {
                    list.change(|items| {
                        if let Some(item) = items.get_mut(index) {
                            *item = saved;
                        }
                    });
                };
                edit(row.upcast_ref(), item, Rc::new(on_save));
            }
        });
        row
    }

    fn build_menu(self: &Rc<Self>, row: &adw::ActionRow, index: usize, count: usize) -> gtk4::MenuButton {
        let group = gio::SimpleActionGroup::new();
        let add = |name: &str, enabled: bool, run: Box<dyn Fn(&Rc<Self>)>| {
            let action = gio::SimpleAction::new(name, None);
            action.set_enabled(enabled);
            let list = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(list) = list.upgrade() {
                    run(&list);
                }
            });
            group.add_action(&action);
        };
        let menu = gio::Menu::new();
        if let Some(duplicate) = self.actions.duplicate {
            add("move-up", index > 0, Box::new(move |list| {
                list.change(|items| items.swap(index - 1, index));
            }));
            add("move-down", index + 1 < count, Box::new(move |list| {
                list.change(|items| items.swap(index, index + 1));
            }));
            add("duplicate", true, Box::new(move |list| {
                list.change(|items| items.insert(index + 1, duplicate(&items[index])));
            }));
            let order = gio::Menu::new();
            order.append(Some(tr!("Move up").as_ref()), Some("item.move-up"));
            order.append(Some(tr!("Move down").as_ref()), Some("item.move-down"));
            menu.append_section(None, &order);
        }
        add("remove", true, Box::new(move |list| {
            list.change(|items| {
                items.remove(index);
            });
        }));
        let other = gio::Menu::new();
        if self.actions.duplicate.is_some() {
            other.append(Some(tr!("Duplicate").as_ref()), Some("item.duplicate"));
        }
        other.append(Some(tr!("Remove").as_ref()), Some("item.remove"));
        menu.append_section(None, &other);

        row.insert_action_group("item", Some(&group));
        gtk4::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .tooltip_text(tr!("More").to_string())
            .valign(gtk4::Align::Center)
            .css_classes(["flat"])
            .menu_model(&menu)
            .build()
    }
}
