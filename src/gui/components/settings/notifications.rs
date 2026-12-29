use adw::prelude::*;
use gtk4::{gio, glib};
use tr::tr;

use crate::gui::components::rows;
use crate::gui::launcher;
use crate::gui::notifications::Kind;

const APP_ID: &str = "io.github.jsunyermias.gjdownloader";
const SYSTEM_SETTINGS: &str = "gnome-control-center";

/// Which notifications are wanted, and what the system needs to show them.
pub struct NotificationsPage;

impl NotificationsPage {
    pub fn build() -> adw::PreferencesPage {
        let kinds = |title: &str, description: &str, kinds: &[Kind]| {
            let rows: Vec<adw::SwitchRow> = kinds
                .iter()
                .map(|&kind| {
                    let row = rows::switch_row(&kind.title());
                    row.set_active(kind.is_enabled());
                    row.connect_active_notify(move |row| kind.set_enabled(row.is_active()));
                    row
                })
                .collect();
            rows::group(title, description, &rows.iter().map(|row| row.upcast_ref()).collect::<Vec<_>>())
        };
        let description = tr!("In the window while it's in use, and from the system otherwise.");
        let downloads = kinds(tr!("Download").as_ref(), description.as_ref(), Kind::DOWNLOADS);
        let extraction = kinds(tr!("Extraction").as_ref(), "", Kind::EXTRACTION);
        let links = kinds(tr!("Links").as_ref(), "", Kind::LINKS);
        let jdownloader = kinds("JDownloader", "", Kind::JDOWNLOADER);
        let program = kinds("gJDownloader", "", Kind::PROGRAM);

        let add = gtk4::Button::builder().label(tr!("Add").to_string()).valign(gtk4::Align::Center).build();
        let launcher_row = adw::ActionRow::builder()
            .title(tr!("Add to the applications menu").to_string())
            .subtitle(tr!("GNOME only shows the notifications of the programs that are in it").to_string())
            .use_markup(false)
            .activatable_widget(&add)
            .build();
        launcher_row.add_suffix(&add);
        let system_row = adw::ActionRow::builder()
            .title(tr!("System notification settings").to_string())
            .use_markup(false)
            .activatable(true)
            .build();
        system_row.add_suffix(&gtk4::Image::from_icon_name("adw-external-link-symbolic"));
        system_row.connect_activated(|_| {
            let arguments = [SYSTEM_SETTINGS, "notifications", APP_ID].map(std::ffi::OsStr::new);
            if let Err(e) = gio::Subprocess::newv(&arguments, gio::SubprocessFlags::NONE) {
                log::warn!("{SYSTEM_SETTINGS}: {e}");
            }
        });
        let system = rows::group("", "", &[launcher_row.upcast_ref(), system_row.upcast_ref()]);

        let show_system = {
            let (system, launcher_row, system_row) = (system.clone(), launcher_row.clone(), system_row.clone());
            move || {
                let is_installed = launcher::is_installed();
                launcher_row.set_visible(!is_installed);
                system_row.set_visible(is_installed && glib::find_program_in_path(SYSTEM_SETTINGS).is_some());
                system.set_visible(launcher_row.get_visible() || system_row.get_visible());
            }
        };
        show_system();
        add.connect_clicked({
            let show_system = show_system.clone();
            move |_| {
                if let Err(e) = launcher::install() {
                    log::warn!("the launcher couldn't be added: {e}");
                }
                show_system();
            }
        });

        let page = rows::page(&[&system, &downloads, &extraction, &links, &jdownloader, &program]);
        // It may have been installed since the last time.
        page.connect_map(move |_| show_system());
        page
    }
}
