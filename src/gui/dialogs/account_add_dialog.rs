use adw::prelude::*;
use gtk4::glib;
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use crate::gui::components::rows;
use crate::gui::dialogs::WaitDialog;
use crate::gui::jd_icon;
use crate::jd::plugins::hoster::builder_for;
use crate::jd::JdAccounts;

fn wait_ready(accounts: &JdAccounts) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        if accounts.is_ready() {
            return true;
        }
        thread::sleep(Duration::from_millis(500));
    }
    false
}

/// Adds a premium account: first the hoster is chosen, and then how to log in.
pub struct AccountAddDialog;

impl AccountAddDialog {
    pub fn show(parent: &impl IsA<gtk4::Widget>, accounts: &JdAccounts, on_added: Rc<dyn Fn()>) {
        let search = gtk4::SearchEntry::new();
        search.set_placeholder_text(Some(tr!("Search").as_ref()));
        search.set_hexpand(true);
        let search_clamp = adw::Clamp::builder().maximum_size(500).child(&search).build();
        search_clamp.set_margin_start(12);
        search_clamp.set_margin_end(12);
        search_clamp.set_margin_bottom(6);

        let list = gtk4::ListBox::new();
        list.set_selection_mode(gtk4::SelectionMode::None);
        list.add_css_class("boxed-list");
        list.set_valign(gtk4::Align::Start);
        let list_clamp = adw::Clamp::builder().maximum_size(500).child(&list).build();
        list_clamp.set_margin_start(12);
        list_clamp.set_margin_end(12);
        list_clamp.set_margin_top(12);
        list_clamp.set_margin_bottom(24);
        let scroll = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .vexpand(true)
            .child(&list_clamp)
            .build();
        let spinner = adw::Spinner::new();
        let stack = gtk4::Stack::new();
        stack.add_named(&spinner, Some("loading"));
        stack.add_named(&scroll, Some("list"));

        let choose = adw::ToolbarView::new();
        choose.add_top_bar(&adw::HeaderBar::new());
        choose.add_top_bar(&search_clamp);
        choose.set_content(Some(&stack));
        let navigation = adw::NavigationView::new();
        navigation.add(&adw::NavigationPage::new(&choose, tr!("Choose a Hoster").as_ref()));

        let dialog = adw::Dialog::builder()
            .title(tr!("Add new Account").to_string())
            .content_width(500)
            .content_height(600)
            .child(&navigation)
            .build();
        search.set_key_capture_widget(Some(&dialog));
        dialog.set_focus(Some(&search));

        list.set_filter_func({
            let search = search.clone();
            move |row| {
                let query = search.text().trim().to_lowercase();
                row.downcast_ref::<adw::ActionRow>()
                    .is_some_and(|row| row.title().to_lowercase().contains(&query))
            }
        });
        let no_results = adw::StatusPage::builder()
            .icon_name("system-search-symbolic")
            .title(tr!("No Results Found").to_string())
            .build();
        stack.add_named(&no_results, Some("empty"));
        search.connect_search_changed({
            let (list, stack) = (list.clone(), stack.clone());
            move |_| {
                list.invalidate_filter();
                if stack.visible_child_name().as_deref() != Some("loading") {
                    let mut rows =
                        std::iter::successors(list.first_child(), |row| row.next_sibling());
                    let found = rows.any(|row| row.is_child_visible());
                    stack.set_visible_child_name(if found { "list" } else { "empty" });
                }
            }
        });
        search.connect_stop_search({
            let dialog = dialog.downgrade();
            move |_| {
                if let Some(dialog) = dialog.upgrade() {
                    dialog.close();
                }
            }
        });
        // The first one that's found.
        search.connect_activate({
            let list = list.clone();
            move |_| {
                let rows = std::iter::successors(list.first_child(), |row| row.next_sibling());
                if let Some(row) = rows.into_iter().find(|row| row.is_child_visible()) {
                    row.activate();
                }
            }
        });
        list.connect_row_activated({
            let (navigation, accounts, dialog) = (navigation.downgrade(), accounts.clone(), dialog.downgrade());
            move |_, row| {
                let hoster = row.downcast_ref::<adw::ActionRow>().map(|row| row.title().to_string());
                if let (Some(hoster), Some(navigation), Some(dialog)) =
                    (hoster, navigation.upgrade(), dialog.upgrade())
                {
                    navigation.push(&login_page(&dialog, &hoster, &accounts, on_added.clone()));
                }
            }
        });

        let (tx, rx) = async_channel::bounded::<Vec<String>>(1);
        let accounts = accounts.clone();
        thread::spawn(move || {
            if wait_ready(&accounts) {
                if let Ok(hosters) = accounts.list_premium_hoster() {
                    let _ = tx.try_send(hosters);
                }
            }
        });
        glib::MainContext::default().spawn_local(async move {
            let Ok(hosters) = rx.recv().await else { return };
            for hoster in hosters {
                let row = adw::ActionRow::builder()
                    .use_markup(false)
                    .title(&hoster)
                    .activatable(true)
                    .build();
                row.add_prefix(&gtk4::Image::from_gicon(&jd_icon::resolve_or(&hoster, "browse")));
                row.add_suffix(&gtk4::Image::from_icon_name("go-next-symbolic"));
                list.append(&row);
            }
            stack.set_visible_child_name("list");
        });

        dialog.present(Some(parent));
    }
}

fn login_page(
    dialog: &adw::Dialog,
    hoster: &str,
    accounts: &JdAccounts,
    on_added: Rc<dyn Fn()>,
) -> adw::NavigationPage {
    let builder = builder_for(hoster);
    let save = gtk4::Button::with_label(tr!("Add").as_ref());
    save.add_css_class("suggested-action");
    let header = adw::HeaderBar::new();
    header.set_show_end_title_buttons(false);
    header.pack_end(&save);
    let error = adw::Banner::new(tr!("The account could not be added").as_ref());

    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.add_top_bar(&error);
    view.set_content(Some(&rows::page(&[&builder.group()])));
    dialog.set_default_widget(Some(&save));

    save.connect_clicked({
        let (dialog, accounts, hoster) = (dialog.downgrade(), accounts.clone(), hoster.to_string());
        move |button| {
            error.set_revealed(false);
            let (username, password) = builder.credentials();
            let wait = WaitDialog::show(button, tr!("Adding account...").as_ref());
            let (accounts, hoster) = (accounts.clone(), hoster.clone());
            let (dialog, error, on_added) = (dialog.clone(), error.clone(), on_added.clone());
            crate::gui::spawn::api_call(
                move || accounts.add_account(&hoster, &username, &password).unwrap_or(false),
                move |added| {
                    wait.close();
                    if !added {
                        error.set_revealed(true);
                        return;
                    }
                    if let Some(dialog) = dialog.upgrade() {
                        dialog.close();
                    }
                    on_added();
                },
            );
        }
    });
    adw::NavigationPage::new(&view, hoster)
}
