use std::sync::Arc;

use adw::prelude::*;

use super::config_rows::{ConfigRows, Store};
use super::general::{exists_options, EXISTS_VALUES};
use crate::gui::components::rows;
use crate::gui::dialogs::passwords_dialog;
use crate::gui::spawn::api_call;
use crate::jd::{ExtractionSettings, JdApi};

const STORE: Store = Store(
    "org.jdownloader.extensions.extraction.ExtractionConfig",
    "cfg/org.jdownloader.extensions.extraction.ExtractionExtension",
);
const LINKGRABBER: Store =
    Store("org.jdownloader.gui.views.linkgrabber.addlinksdialog.LinkgrabberSettings", "null");
const PRIORITIES: [&str; 3] = ["HIGH", "MIDDLE", "LOW"];
/// `NULL` deletes them for good.
const DELETE_VALUES: [&str; 3] = ["NO_DELETE", "RECYCLE", "NULL"];

/// How the archives are extracted.
pub fn extraction_page(api: &Arc<JdApi>) -> adw::PreferencesPage {
    let config = ConfigRows::new(api);
    let auto = config.switch(tr!("Auto Extract").as_ref(), LINKGRABBER, "AutoExtractionEnabled");
    let deep = config.switch(tr!("Extract the archives inside others").as_ref(), STORE, "DeepExtractionEnabled");
    let exists = config.choice(
        tr!("If the file already exists").as_ref(),
        STORE,
        "IfFileExistsAction",
        &EXISTS_VALUES,
        &exists_options(),
    );
    let date = config.switch(tr!("Keep the date of the files").as_ref(), STORE, "UseOriginalFileDate");
    let priority = config.choice(
        tr!("Processor priority").as_ref(),
        STORE,
        "CPUPriority",
        &PRIORITIES,
        &[tr!("High").to_string(), tr!("Medium").to_string(), tr!("Low").to_string()],
    );

    let folder = config.folder(tr!("Folder").as_ref(), STORE, "CustomExtractionPath");
    let elsewhere = config.optional(
        tr!("Extract to another folder").as_ref(),
        STORE,
        "CustomExtractionPathEnabled",
        &[folder.upcast_ref()],
    );
    let name = config.text(tr!("Name of the subfolder").as_ref(), STORE, "SubPath");
    let subfolder =
        config.optional(tr!("Create a subfolder").as_ref(), STORE, "SubpathEnabled", &[name.upcast_ref()]);

    let ask = config.switch(tr!("Ask for the passwords that aren't known").as_ref(), STORE, "AskForUnknownPasswordsEnabled");

    let delete = config.choice(
        tr!("Delete Archive Files").as_ref(),
        STORE,
        "DeleteArchiveFilesAfterExtractionAction",
        &DELETE_VALUES,
        &[
            tr!("Never").to_string(),
            tr!("Move to the trash").to_string(),
            tr!("Delete permanently").to_string(),
        ],
    );
    let links = config.switch(
        tr!("Remove Links from Downloadlist").as_ref(),
        STORE,
        "DeleteArchiveDownloadlinksAfterExtraction",
    );

    let page = rows::page(&[
        &rows::group(
            "",
            "",
            &[auto.upcast_ref(), deep.upcast_ref(), exists.upcast_ref(), date.upcast_ref(), priority.upcast_ref()],
        ),
        &rows::group(tr!("Destination").as_ref(), "", &[elsewhere.upcast_ref(), subfolder.upcast_ref()]),
        &rows::group(
            tr!("Passwords").as_ref(),
            "",
            &[passwords_row(ExtractionSettings::new(Arc::clone(api))).upcast_ref(), ask.upcast_ref()],
        ),
        &rows::group(tr!("Cleanup after Extraction").as_ref(), "", &[delete.upcast_ref(), links.upcast_ref()]),
    ]);
    config.keep_updated(&page);
    page
}

/// The passwords for the archives, with how many there are.
fn passwords_row(settings: ExtractionSettings) -> adw::ActionRow {
    let count = gtk4::Label::new(None);
    count.add_css_class("dim-label");
    count.add_css_class("numeric");
    let row = adw::ActionRow::builder().title(tr!("Known passwords").to_string()).activatable(true).sensitive(false).build();
    row.add_suffix(&count);
    row.add_suffix(&gtk4::Image::from_icon_name("go-next-symbolic"));

    let show_count = {
        let (row, count) = (row.downgrade(), count.downgrade());
        move |passwords: usize| {
            if let (Some(row), Some(count)) = (row.upgrade(), count.upgrade()) {
                count.set_text(&passwords.to_string());
                row.set_sensitive(true);
            }
        }
    };
    row.connect_map({
        let (settings, show_count) = (settings.clone(), show_count.clone());
        move |_| {
            let (settings, show_count) = (settings.clone(), show_count.clone());
            api_call(
                move || settings.passwords(),
                move |passwords| match passwords {
                    Ok(passwords) => show_count(passwords.len()),
                    // There's no such setting without the extension.
                    Err(e) => log::debug!("no extraction passwords: {e}"),
                },
            );
        }
    });
    row.connect_activated(move |row| {
        let (row, show_count) = (row.clone(), show_count.clone());
        let for_dialog = settings.clone();
        let settings = settings.clone();
        api_call(
            move || settings.passwords(),
            move |passwords| match passwords {
                Ok(passwords) => passwords_dialog(&row, &for_dialog, passwords, show_count),
                Err(e) => log::warn!("couldn't read the extraction passwords: {e}"),
            },
        );
    });
    row
}
