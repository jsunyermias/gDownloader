use adw::prelude::*;
use gtk4::{gio, glib};
use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::gui::components::rows;
use crate::gui::dialogs::{form_dialog, WaitDialog};
use crate::gui::link_tags;
use crate::gui::priority::{priority_name, PRIORITIES};
use crate::gui::spawn;
use crate::jd::{AddLinksOptions, GeneralSettings, JdApi, LinkgrabberSettings};

/// Those that JDownloader opens by itself, given their address.
const CONTAINERS: [&str; 9] = ["dlc", "ccf", "rsdf", "metalink", "meta4", "nzb", "sfdl", "sft", "crawljob"];
/// More than enough for a text with links.
const MAX_TEXT_SIZE: i64 = 10 << 20;

/// Whether `name` is that of a container of links, rather than a text with them.
fn is_container(name: &str) -> bool {
    let extension = name.rsplit_once('.').map(|(_, extension)| extension.to_lowercase());
    extension.is_some_and(|extension| CONTAINERS.contains(&extension.as_str()))
}

/// Adds what's in `files` to the text with the links: the address of the containers, as
/// JDownloader itself does, and the text of the rest.
fn add_files(links: &gtk4::TextBuffer, files: impl Iterator<Item = gio::File>) {
    for file in files {
        let links = links.clone();
        glib::MainContext::default().spawn_local(async move {
            let text = if file.basename().is_some_and(|name| is_container(&name.to_string_lossy())) {
                Some(file.uri().to_string())
            } else {
                read_text(&file).await
            };
            let text = text.unwrap_or_else(|| file.uri().to_string());
            let mut end = links.end_iter();
            if links.char_count() > 0 && !end.starts_line() {
                links.insert(&mut end, "\n");
            }
            links.insert(&mut end, &format!("{}\n", text.trim_end()));
        });
    }
}

/// `None` if it isn't a text, or it can't be read.
async fn read_text(file: &gio::File) -> Option<String> {
    let flags = gio::FileQueryInfoFlags::NONE;
    let info = file.query_info_future("standard::size", flags, glib::Priority::DEFAULT).await.ok()?;
    if info.size() > MAX_TEXT_SIZE {
        return None;
    }
    let (contents, _) = file.load_contents_future().await.ok()?;
    String::from_utf8(contents.to_vec()).ok().filter(|text| !text.contains('\0'))
}

/// Gives `tags` to the links that JDownloader finds for `job`, as they show up, since they
/// may take a while.
fn tag_links(api: Arc<JdApi>, job: i64, tags: String) {
    const INTERVAL: Duration = Duration::from_millis(700);
    const TIMEOUT: Duration = Duration::from_secs(600);

    let (sender, receiver) = async_channel::unbounded::<Vec<String>>();
    std::thread::spawn(move || {
        let start = Instant::now();
        // It may not have started the first time, or be between two pages.
        let mut idle = 0;
        while idle < 3 && start.elapsed() < TIMEOUT {
            std::thread::sleep(INTERVAL);
            idle = if api.is_collecting().unwrap_or(false) { 0 } else { idle + 1 };
            let links = match api.query_linkcollector_links_for_job(job) {
                Ok(links) => links,
                Err(e) => {
                    log::warn!("links to tag: {}", e);
                    continue;
                }
            };
            let ids = links.iter().filter_map(|link| link.get("uuid")?.as_i64()).map(|id| id.to_string());
            if sender.try_send(ids.collect()).is_err() {
                return;
            }
        }
    });
    glib::MainContext::default().spawn_local(async move {
        // Once each, not to undo what the user changes meanwhile.
        let mut tagged = HashSet::new();
        while let Ok(mut links) = receiver.recv().await {
            links.retain(|link| tagged.insert(link.clone()));
            link_tags::set_all(links.into_iter().map(|link| (link, tags.clone())));
        }
    });
}

pub struct AddLinksDialog;

impl AddLinksDialog {
    /// With the links in `files` already in it.
    pub fn show(parent: &impl IsA<gtk4::Widget>, api: &Arc<JdApi>, files: &[gio::File]) {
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
        let file_row = adw::ActionRow::builder()
            .title(tr!("Add from File…").to_string())
            .subtitle(tr!("DLC, CCF, RSDF, Metalink or text with links").to_string())
            .activatable(true)
            .build();
        file_row.add_prefix(&gtk4::Image::from_icon_name("document-open-symbolic"));
        let file_group = rows::group("", "", &[file_row.upcast_ref()]);
        file_row.connect_activated({
            let links_buffer = links_buffer.clone();
            move |row| {
                let dialog = gtk4::FileDialog::new();
                dialog.set_title(tr!("Add from File…").as_ref());
                let window = row.root().and_downcast::<gtk4::Window>();
                let links_buffer = links_buffer.clone();
                glib::MainContext::default().spawn_local(async move {
                    match dialog.open_multiple_future(window.as_ref()).await {
                        Ok(files) => add_files(&links_buffer, files.iter::<gio::File>().flatten()),
                        // Also when the user cancels.
                        Err(e) => log::debug!("no file selected: {}", e),
                    }
                });
            }
        });
        add_files(&links_buffer, files.iter().cloned());
        // They can be dropped on the text too, which otherwise would take their paths.
        let drop = gtk4::DropTarget::new(gtk4::gdk::FileList::static_type(), gtk4::gdk::DragAction::COPY);
        drop.set_propagation_phase(gtk4::PropagationPhase::Capture);
        drop.connect_drop({
            let links_buffer = links_buffer.clone();
            move |_, value, _, _| {
                let Ok(files) = value.get::<gtk4::gdk::FileList>() else {
                    return false;
                };
                add_files(&links_buffer, files.files().into_iter());
                true
            }
        });
        links_scroll.add_controller(drop);

        let dest_entry = rows::folder_row(tr!("Save to").as_ref(), |_| {});
        // JDownloader makes up one if there's none.
        let package_entry = rows::entry_row(tr!("Package name").as_ref());
        package_entry.set_tooltip_text(Some(
            tr!("Choose a Package Name for the Downloads above. If empty, JDownloader will create Packages based on the filenames").as_ref(),
        ));
        let priority_labels: Vec<String> = PRIORITIES.iter().map(|key| priority_name(key)).collect();
        let priority_dropdown = rows::combo_row(tr!("Priority").as_ref(), &priority_labels);
        priority_dropdown.set_selected(3); // DEFAULT
        let package_group = rows::group(
            "",
            "",
            &[
                dest_entry.upcast_ref(),
                package_entry.upcast_ref(),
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
        let deep_check = rows::switch_row(tr!("Deep analysis").as_ref());
        deep_check.set_subtitle(tr!("Look for links inside the pages too").as_ref());
        let rules_group = rows::group("", "", &[deep_check.upcast_ref(), overwrite_check.upcast_ref()]);

        let (comment_row, comment) = rows::text_row(tr!("Comment").as_ref());
        let tags_entry = rows::entry_row(tr!("Tags").as_ref());
        let notes_group = rows::group("", "", &[comment_row.upcast_ref(), tags_entry.upcast_ref()]);

        // The form is editable while the settings are being fetched. Even clearing a
        // field or toggling a switch back to its initial value is a deliberate edit.
        let touched_folder = Rc::new(Cell::new(false));
        dest_entry.connect_changed({
            let touched = touched_folder.clone();
            move |_| touched.set(true)
        });
        let touched_extract = Rc::new(Cell::new(false));
        let touched_fields = Rc::new(Cell::new(false));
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
            let comment = comment.clone();
            let extract_password_entry = extract_password_entry.clone();
            let download_password_entry = download_password_entry.clone();
            let priority_dropdown = priority_dropdown.clone();
            let auto_extract_check = auto_extract_check.clone();
            let overwrite_check = overwrite_check.clone();
            let default_auto_extract = default_auto_extract.clone();
            let touched_fields = touched_fields.clone();
            let touched_overwrite = touched_overwrite.clone();
            let programmatic_overwrite = programmatic_overwrite.clone();
            Rc::new(move || {
                touched_fields.set(true);
                if touched_overwrite.get() {
                    return;
                }
                let differs = !package_entry.text().is_empty()
                    || comment.char_count() > 0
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
            extract_password_entry.upcast_ref(),
            download_password_entry.upcast_ref(),
        ] {
            entry.connect_changed({
                let recheck = recheck_overwrite.clone();
                move |_| recheck()
            });
        }
        comment.connect_changed({
            let recheck = recheck_overwrite.clone();
            move |_| recheck()
        });
        priority_dropdown.connect_selected_notify({
            let recheck = recheck_overwrite.clone();
            move |_| recheck()
        });
        auto_extract_check.connect_active_notify({
            let recheck = recheck_overwrite.clone();
            let touched = touched_extract.clone();
            move |_| {
                touched.set(true);
                recheck();
            }
        });

        let continue_btn = gtk4::Button::builder()
            .label(tr!("Continue").to_string())
            .sensitive(false)
            .build();
        let error = adw::Banner::new(tr!("JDownloader hasn't made the last change").as_ref());
        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        content.append(&error);
        let page = rows::page(&[&links_group, &file_group, &package_group, &archives_group, &rules_group, &notes_group]);
        page.set_vexpand(true);
        content.append(&page);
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
                    if !touched_folder.get() {
                        dest_entry.set_text(&folder);
                    }
                    // Setting Auto Extract can itself trigger the rules check.
                    let edited = touched_fields.get();
                    default_auto_extract.set(auto_extract);
                    if !touched_extract.get() {
                        auto_extract_check.set_active(auto_extract);
                    }
                    if edited {
                        recheck_overwrite();
                    } else if !touched_overwrite.get() {
                        programmatic_overwrite.set(true);
                        overwrite_check.set_active(overwrite_default);
                        programmatic_overwrite.set(false);
                    }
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
        continue_btn.connect_clicked({
            let dialog = dialog.downgrade();
            let api = Arc::clone(api);
            let links_buffer = links_buffer.clone();
            let dest_entry = dest_entry.clone();
            let package_entry = package_entry.clone();
            let extract_password_entry = extract_password_entry.clone();
            let download_password_entry = download_password_entry.clone();
            let auto_extract_check = auto_extract_check.clone();
            let overwrite_check = overwrite_check.clone();
            let priority_dropdown = priority_dropdown.clone();
            move |button| {
                let Some(dialog) = dialog.upgrade() else { return };
                let links_text = rows::text_of(&links_buffer);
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
                    comment: rows::text_of(&comment),
                    auto_extract: auto_extract_check.is_active(),
                    deep_decrypt: deep_check.is_active(),
                    overwrite_packagizer_rules: overwrite_check.is_active(),
                    priority,
                };

                error.set_revealed(false);
                button.set_sensitive(false);
                let (error, button) = (error.clone(), button.clone());
                let wait = WaitDialog::show(&dialog, tr!("Adding links...").as_ref());
                let api = Arc::clone(&api);
                let tags = link_tags::tidy(&tags_entry.text());
                let tagged_api = Arc::clone(&api);
                spawn::api_call(
                    move || api.add_links_with_options(&opts),
                    move |result| {
                        wait.close();
                        match result {
                            Ok(job) if job != 0 && !tags.is_empty() => tag_links(tagged_api, job, tags),
                            Ok(_) => {}
                            Err(e) => {
                                log::warn!("add_links_with_options failed: {}", e);
                                error.set_revealed(true);
                                button.set_label(tr!("Try Again").as_ref());
                                button.set_sensitive(true);
                                return;
                            }
                        }
                        dialog.close();
                    },
                );
            }
        });

        dialog.set_focus(Some(&links_view));
        dialog.present(Some(parent));
    }
}

#[cfg(test)]
mod tests {
    use super::is_container;

    #[test]
    fn tells_containers_from_texts() {
        assert!(is_container("enlaces.DLC"));
        assert!(is_container("a.b.metalink"));
        assert!(!is_container("enlaces.txt"));
        assert!(!is_container("dlc"));
    }
}
