use adw::prelude::*;
use gtk4::gio;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use crate::gui::components::rows;
use crate::gui::dialogs::{form_dialog, WaitDialog};
use crate::gui::priority::{priority_name, PRIORITIES};
use crate::gui::spawn;
use crate::jd::{AddLinksOptions, GeneralSettings, JdApi, LinkgrabberSettings};

pub struct AddLinksDialog;

impl AddLinksDialog {
    pub fn show(parent: &impl IsA<gtk4::Widget>, api: &Arc<JdApi>) {
        // Links text area, with a JD-style placeholder hint.
        let links_view = gtk4::TextView::new();
        links_view.set_wrap_mode(gtk4::WrapMode::WordChar);
        links_view.set_top_margin(12);
        links_view.set_bottom_margin(12);
        links_view.set_left_margin(12);
        links_view.set_right_margin(12);
        let links_buffer = links_view.buffer();

        let links_scroll = gtk4::ScrolledWindow::builder()
            .child(&links_view)
            .hexpand(true)
            .height_request(140)
            .css_classes(["card"])
            .overflow(gtk4::Overflow::Hidden)
            .build();

        let links_placeholder = gtk4::Label::new(Some(
            tr!("Enter Links, URLs, Websites, or any other text here...").as_ref(),
        ));
        links_placeholder.set_halign(gtk4::Align::Start);
        links_placeholder.set_valign(gtk4::Align::Start);
        links_placeholder.set_margin_start(12);
        links_placeholder.set_margin_top(12);
        links_placeholder.add_css_class("dimmed");
        links_placeholder.set_can_target(false);

        let links_overlay = gtk4::Overlay::new();
        links_overlay.set_child(Some(&links_scroll));
        links_overlay.add_overlay(&links_placeholder);
        let links_group = rows::group("", "", &[links_overlay.upcast_ref()]);

        let dest_entry = rows::folder_row(tr!("Save to").as_ref(), |_| {});
        // JDownloader makes up one if there's none.
        let package_entry = rows::entry_row(tr!("Package name").as_ref());
        package_entry.set_tooltip_text(Some(
            tr!("Choose a Package Name for the Downloads above. If empty, JDownloader will create Packages based on the filenames").as_ref(),
        ));
        let comment_entry = rows::entry_row(tr!("Comment").as_ref());
        let priority_labels: Vec<String> = PRIORITIES.iter().map(|key| priority_name(key)).collect();
        let priority_dropdown = rows::combo_row(tr!("Priority").as_ref(), &priority_labels);
        priority_dropdown.set_selected(3); // DEFAULT
        let package_group = rows::group(
            "",
            "",
            &[
                dest_entry.upcast_ref(),
                package_entry.upcast_ref(),
                comment_entry.upcast_ref(),
                priority_dropdown.upcast_ref(),
            ],
        );

        let download_password_entry =
            rows::password_row(tr!("Enter a Password for protected Links").as_ref());
        let extract_password_entry =
            rows::password_row(tr!("Enter the archive's extraction password").as_ref());
        let auto_extract_check = rows::switch_row(tr!("Auto Extract").as_ref());
        auto_extract_check
            .set_subtitle(tr!("Enable this option to extract all found archives after download").as_ref());
        let archives_group = rows::group(
            "",
            "",
            &[
                download_password_entry.upcast_ref(),
                extract_password_entry.upcast_ref(),
                auto_extract_check.upcast_ref(),
            ],
        );

        // Turned on as soon as a custom field diverges from its loaded
        // default, unless the user already flipped it by hand.
        let overwrite_check = rows::switch_row(tr!("Information overwrites packagizer rules").as_ref());
        let rules_group = rows::group("", "", &[overwrite_check.upcast_ref()]);

        let touched_overwrite = Rc::new(Cell::new(false));
        let programmatic_overwrite = Rc::new(Cell::new(false));
        let default_auto_extract = Rc::new(Cell::new(true));

        overwrite_check.connect_active_notify({
            let touched = touched_overwrite.clone();
            let programmatic = programmatic_overwrite.clone();
            move |_| {
                if !programmatic.get() {
                    touched.set(true);
                }
            }
        });

        let recheck_overwrite: Rc<dyn Fn()> = {
            let package_entry = package_entry.clone();
            let comment_entry = comment_entry.clone();
            let extract_password_entry = extract_password_entry.clone();
            let download_password_entry = download_password_entry.clone();
            let priority_dropdown = priority_dropdown.clone();
            let auto_extract_check = auto_extract_check.clone();
            let overwrite_check = overwrite_check.clone();
            let default_auto_extract = default_auto_extract.clone();
            let touched_overwrite = touched_overwrite.clone();
            let programmatic_overwrite = programmatic_overwrite.clone();
            Rc::new(move || {
                if touched_overwrite.get() {
                    return;
                }
                let differs = !package_entry.text().is_empty()
                    || !comment_entry.text().is_empty()
                    || !extract_password_entry.text().is_empty()
                    || !download_password_entry.text().is_empty()
                    || priority_dropdown.selected() != 3
                    || auto_extract_check.is_active() != default_auto_extract.get();
                if differs != overwrite_check.is_active() {
                    programmatic_overwrite.set(true);
                    overwrite_check.set_active(differs);
                    programmatic_overwrite.set(false);
                }
            })
        };
        for entry in [
            package_entry.upcast_ref::<gtk4::Editable>(),
            comment_entry.upcast_ref(),
            extract_password_entry.upcast_ref(),
            download_password_entry.upcast_ref(),
        ] {
            entry.connect_changed({
                let recheck = recheck_overwrite.clone();
                move |_| recheck()
            });
        }
        priority_dropdown.connect_selected_notify({
            let recheck = recheck_overwrite.clone();
            move |_| recheck()
        });
        auto_extract_check.connect_active_notify({
            let recheck = recheck_overwrite.clone();
            move |_| recheck()
        });

        let menu = gio::Menu::new();
        menu.append(Some(tr!("Start Normal Link Analyse").as_ref()), Some("links.add"));
        menu.append(Some(tr!("Start Deep Link Analyse").as_ref()), Some("links.add-deep"));
        let continue_btn = adw::SplitButton::builder()
            .label(tr!("Continue").to_string())
            .menu_model(&menu)
            .sensitive(false)
            .build();
        let content =
            rows::page(&[&links_group, &package_group, &archives_group, &rules_group]);
        let dialog = form_dialog(
            tr!("Analyse and Add Links").as_ref(),
            &continue_btn,
            &content,
            (600, 720),
        );

        links_buffer.connect_changed({
            let placeholder = links_placeholder.clone();
            let continue_btn = continue_btn.clone();
            move |buf| {
                let empty = buf.char_count() == 0;
                placeholder.set_visible(empty);
                continue_btn.set_sensitive(!empty);
            }
        });

        // Pre-fill destination/checkboxes from JDownloader's LinkgrabberSettings,
        // and the links text area from the clipboard, mirroring JD's own dialog.
        spawn::api_call(
            {
                let api = Arc::clone(api);
                move || {
                    let settings = LinkgrabberSettings::new(api.clone());
                    let general = GeneralSettings::new(api.clone());
                    // Always the configured default download folder — unlike
                    // JD's own dialog, this doesn't fall back to the last
                    // folder used, which could otherwise surprise the user
                    // with a folder they don't recognize as "the default".
                    let folder = general.get_default_download_folder().unwrap_or_default();
                    let auto_extract = settings.get_auto_extraction_enabled().unwrap_or(true);
                    let overwrite_default = settings
                        .get_add_links_dialog_overwrites_packagizer_rules_enabled()
                        .unwrap_or(true);
                    let auto_fill_clipboard = settings
                        .get_auto_fill_add_links_dialog_with_clipboard_content_enabled()
                        .unwrap_or(true);
                    (folder, auto_extract, overwrite_default, auto_fill_clipboard)
                }
            },
            {
                let dest_entry = dest_entry.clone();
                let auto_extract_check = auto_extract_check.clone();
                let overwrite_check = overwrite_check.clone();
                let default_auto_extract = default_auto_extract.clone();
                let programmatic_overwrite = programmatic_overwrite.clone();
                let links_buffer = links_buffer.clone();
                move |(folder, auto_extract, overwrite_default, auto_fill_clipboard)| {
                    dest_entry.set_text(&folder);
                    default_auto_extract.set(auto_extract);
                    auto_extract_check.set_active(auto_extract);
                    programmatic_overwrite.set(true);
                    overwrite_check.set_active(overwrite_default);
                    programmatic_overwrite.set(false);
                    if auto_fill_clipboard {
                        if let Some(display) = gtk4::gdk::Display::default() {
                            let links_buffer = links_buffer.clone();
                            display.clipboard().read_text_async(gtk4::gio::Cancellable::NONE, move |res| {
                                if let Ok(Some(text)) = res {
                                    if links_buffer.char_count() == 0 && !text.trim().is_empty() {
                                        links_buffer.set_text(&text);
                                    }
                                }
                            });
                        }
                    }
                }
            },
        );

        // Submit: builds `AddLinksOptions` from the current field values and
        // hands them to `linkgrabberv2/addLinks`.
        let submit: Rc<dyn Fn(bool)> = {
            let dialog = dialog.clone();
            let api = Arc::clone(api);
            let links_buffer = links_buffer.clone();
            let dest_entry = dest_entry.clone();
            let package_entry = package_entry.clone();
            let comment_entry = comment_entry.clone();
            let extract_password_entry = extract_password_entry.clone();
            let download_password_entry = download_password_entry.clone();
            let auto_extract_check = auto_extract_check.clone();
            let overwrite_check = overwrite_check.clone();
            let priority_dropdown = priority_dropdown.clone();
            Rc::new(move |deep_decrypt: bool| {
                let start = links_buffer.start_iter();
                let end = links_buffer.end_iter();
                let links_text = links_buffer.text(&start, &end, true).to_string();
                if links_text.trim().is_empty() {
                    return;
                }
                let priority = PRIORITIES[priority_dropdown.selected() as usize].to_string();
                let opts = AddLinksOptions {
                    links: links_text,
                    autostart: false,
                    package_name: package_entry.text().to_string(),
                    extract_password: extract_password_entry.text().to_string(),
                    download_password: download_password_entry.text().to_string(),
                    destination_folder: dest_entry.text().to_string(),
                    comment: comment_entry.text().to_string(),
                    auto_extract: auto_extract_check.is_active(),
                    deep_decrypt,
                    overwrite_packagizer_rules: overwrite_check.is_active(),
                    priority,
                };

                let wait = WaitDialog::show(&dialog, tr!("Adding links...").as_ref());
                let dialog = dialog.clone();
                let api = Arc::clone(&api);
                spawn::api_call(
                    move || api.add_links_with_options(&opts),
                    move |result| {
                        wait.close();
                        if let Err(e) = result {
                            log::warn!("add_links_with_options failed: {}", e);
                        }
                        dialog.close();
                    },
                );
            })
        };

        continue_btn.connect_clicked({
            let submit = submit.clone();
            move |_| submit(false)
        });
        let actions = gio::SimpleActionGroup::new();
        for (name, deep) in [("add", false), ("add-deep", true)] {
            let action = gio::SimpleAction::new(name, None);
            action.connect_activate({
                let submit = submit.clone();
                move |_, _| submit(deep)
            });
            actions.add_action(&action);
        }
        dialog.insert_action_group("links", Some(&actions));

        dialog.set_focus(Some(&links_view));
        dialog.present(Some(parent));
    }
}
