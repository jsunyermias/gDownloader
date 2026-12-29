use adw::prelude::*;
use gtk4::glib;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crate::gui::spawn::{api_call, api_fire};

use crate::gui::components::rows;
use crate::gui::components::speed_row::SpeedRow;
use crate::gui::dialogs::passwords_dialog;
use crate::gui::{autostart, keep_awake};
use crate::gui::download_limits::{DownloadLimits, DownloadLimitsCache};
use crate::jd::{ExtractionSettings, GeneralSettings, JdApi, LinkgrabberSettings, SilentModeSettings, INTERNAL_JD_PORT};

/// Every General setting *except* chunks/parallel downloads/parallel per
/// host, which live in the shared [`DownloadLimitsCache`] instead (also
/// shown in the Downloads list's own Quick Settings menu).
#[derive(Clone, Debug)]
struct GeneralSettingsData {
    download_folder: String,
    cleanup_after_download: String,
    if_file_exists: String,
    auto_start: String,
    countdown: i32,
    countdown_enabled: bool,
    various_package: bool,
    hash_check: bool,
    hash_retry: bool,
    open_container: bool,
    silent_mode: bool,
}

impl Default for GeneralSettingsData {
    fn default() -> Self {
        Self {
            download_folder: String::from("~/Downloads"),
            cleanup_after_download: String::from("NEVER"),
            if_file_exists: String::from("ASK_FOR_EACH_FILE"),
            auto_start: String::from("ONLY_IF_EXIT_WITH_RUNNING_DOWNLOADS"),
            countdown: 10,
            countdown_enabled: true,
            various_package: true,
            hash_check: true,
            hash_retry: false,
            open_container: false,
            silent_mode: false,
        }
    }
}

fn load_settings_from_api(
    general: &GeneralSettings,
    linkgrabber: &LinkgrabberSettings,
    silent_mode: &SilentModeSettings,
) -> Option<GeneralSettingsData> {
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        if general.is_ready() {
            break;
        }
        thread::sleep(Duration::from_millis(500));
    }
    if !general.is_ready() {
        return None;
    }

    let mut d = GeneralSettingsData::default();

    if let Ok(v) = general.get_default_download_folder() {
        d.download_folder = v;
    }
    if let Ok(v) = general.get_cleanup_after_download_action() {
        d.cleanup_after_download = v;
    }
    if let Ok(v) = general.get_if_file_exists_action() {
        d.if_file_exists = v;
    }
    if let Ok(v) = general.get_auto_start_download_option() {
        d.auto_start = v;
    }
    if let Ok(v) = general.get_show_countdown_on_auto_start_downloads() {
        d.countdown_enabled = v;
    }
    if let Ok(v) = general.get_auto_start_countdown_seconds() {
        d.countdown = v;
    }
    if let Ok(v) = general.get_hash_check_enabled() {
        d.hash_check = v;
    }
    if let Ok(v) = general.get_hash_retry_enabled() {
        d.hash_retry = v;
    }
    if let Ok(v) = general.get_auto_open_container_after_download() {
        d.open_container = v;
    }
    if let Ok(v) = linkgrabber.get_various_package_enabled() {
        d.various_package = v;
    }
    if let Ok(v) = silent_mode.get_manual_enabled() {
        d.silent_mode = v;
    }

    Some(d)
}

/// What JDownloader calls the options of each row, in order.
const CLEANUP_VALUES: [&str; 4] = [
    "CLEANUP_IMMEDIATELY",
    "CLEANUP_ONCE_AT_STARTUP",
    "CLEANUP_AFTER_PACKAGE_HAS_FINISHED",
    "NEVER",
];
const EXISTS_VALUES: [&str; 4] = ["OVERWRITE_FILE", "SKIP_FILE", "AUTO_RENAME", "ASK_FOR_EACH_FILE"];
const AUTOSTART_VALUES: [&str; 3] = ["ALWAYS", "ONLY_IF_EXIT_WITH_RUNNING_DOWNLOADS", "NEVER"];

pub struct GeneralSettingsPage {
    pub widget: adw::PreferencesPage,
}

impl GeneralSettingsPage {
    pub fn build(download_limits: DownloadLimitsCache) -> Self {
        let api = Arc::new(JdApi::new(format!("http://localhost:{}", INTERNAL_JD_PORT)));
        let general = GeneralSettings::new(Arc::clone(&api));
        let linkgrabber = LinkgrabberSettings::new(Arc::clone(&api));
        let silent_mode = SilentModeSettings::new(Arc::clone(&api));

        let download_folder = rows::folder_row(tr!("Download Folder").as_ref(), {
            let general = general.clone();
            move |row| save_folder(&general, row)
        });
        download_folder.set_show_apply_button(true);
        download_folder.connect_apply({
            let general = general.clone();
            move |row| save_folder(&general, row)
        });
        let folder_group = rows::group(
            tr!("Download Folder").as_ref(),
            tr!("Set the default download path here. Changing default path here, affects only new downloads.").as_ref(),
            &[download_folder.upcast_ref()],
        );

        // The limits are populated from the `DownloadLimitsCache` further
        // down, not from the rest of the settings.
        let max_sim = rows::spin_row(tr!("Max. simultaneous Downloads").as_ref(), 1.0, 20.0, 1.0);
        let per_host_spin = rows::spin_row(tr!("Download").as_ref(), 1.0, 20.0, 1.0);
        let per_host = rows::optional_row(
            tr!("Maximum of simultaneous downloads per host").as_ref(),
            &[per_host_spin.upcast_ref()],
        );
        let max_chunks = rows::spin_row(tr!("Max. Chunks per Download").as_ref(), 1.0, 20.0, 1.0);
        let speed_value = SpeedRow::new(tr!("Speed limit").as_ref(), {
            let limits = download_limits.clone();
            move |speed| limits.update(|limits| limits.speed_limit = speed)
        });
        let speed = rows::optional_row(tr!("Speed limit").as_ref(), &[speed_value.row.upcast_ref()]);
        let pause_speed = SpeedRow::new(tr!("Speed limit while paused").as_ref(), {
            let limits = download_limits.clone();
            move |speed| limits.update(|limits| limits.pause_speed = speed)
        });

        let remove_combo = rows::combo_row(
            tr!("Remove finished downloads").as_ref(),
            &[
                tr!("Immediate").to_string(),
                tr!("At start").to_string(),
                tr!("Package ready").to_string(),
                tr!("Never").to_string(),
            ],
        );
        let exists_combo = rows::combo_row(
            tr!("If the file already exists").as_ref(),
            &[
                tr!("Overwrite existing file").to_string(),
                tr!("Skip file").to_string(),
                tr!("Auto-rename").to_string(),
                tr!("Ask for each file").to_string(),
            ],
        );
        let awake = rows::switch_row(tr!("Don't suspend while downloading").as_ref());
        awake.set_active(keep_awake::is_enabled());
        awake.connect_active_notify(|row| keep_awake::set_enabled(row.is_active()));
        let management_group = rows::group(
            tr!("Download Management").as_ref(),
            tr!("Connection limits, Download order, Priorities, ... Set up the Download controller details.").as_ref(),
            &[
                max_sim.upcast_ref(),
                per_host.upcast_ref(),
                max_chunks.upcast_ref(),
                speed.upcast_ref(),
                pause_speed.row.upcast_ref(),
                remove_combo.upcast_ref(),
                exists_combo.upcast_ref(),
                awake.upcast_ref(),
            ],
        );

        let auto_combo = rows::combo_row(
            tr!("Autostart downloads at application start").as_ref(),
            &[
                tr!("Always").to_string(),
                tr!("Only if downloads were running at last Session's end").to_string(),
                tr!("Never").to_string(),
            ],
        );
        let countdown_spin = rows::spin_row(tr!("Show Countdown (seconds)").as_ref(), 0.0, 120.0, 1.0);
        let countdown = rows::optional_row(tr!("Show Countdown").as_ref(), &[countdown_spin.upcast_ref()]);
        let autostart_group = rows::group(
            tr!("Autostart Downloads").as_ref(),
            tr!("Choose if, and when JDownloader should start pending downloads without user interaction.").as_ref(),
            &[auto_combo.upcast_ref(), countdown.upcast_ref()],
        );

        let various_package = rows::switch_row(tr!("Group single files in a Various package").as_ref());
        let open_container = rows::switch_row(tr!("Auto open Link Containers (dlc,rsdf,...)").as_ref());
        let links_group = rows::group(
            tr!("Links").as_ref(),
            "",
            &[various_package.upcast_ref(), open_container.upcast_ref()],
        );

        let auto_crc = rows::switch_row(tr!("SFV / CRC check when possible").as_ref());
        let restart_crc = rows::switch_row(tr!("Restart Downloads when SFV/CRC check fails").as_ref());
        let writing_group = rows::group(
            tr!("File Writing").as_ref(),
            tr!("JDownloader will verify your downloads for correctness after download using the hash/check option").as_ref(),
            &[auto_crc.upcast_ref(), restart_crc.upcast_ref()],
        );

        let extraction_group = extraction_group(ExtractionSettings::new(Arc::clone(&api)));

        let silent = rows::switch_row(tr!("Silent mode").as_ref());
        let autostart = rows::switch_row(tr!("Start when logging in").as_ref());
        autostart.set_subtitle(tr!("Hidden in the tray, if the desktop has one").as_ref());
        autostart.set_active(autostart::is_enabled());
        autostart.connect_active_notify(|row| {
            let enabled = row.is_active();
            if enabled == autostart::is_enabled() {
                return;
            }
            if let Err(e) = autostart::set_enabled(enabled) {
                log::warn!("starting when logging in couldn't be changed: {e}");
                row.set_active(!enabled);
            }
        });
        let silent_group = rows::group("", "", &[autostart.upcast_ref(), silent.upcast_ref()]);

        let widget = rows::page(&[
            &folder_group,
            &management_group,
            &autostart_group,
            &links_group,
            &writing_group,
            &extraction_group,
            &silent_group,
        ]);

        // Each setting is saved as soon as it changes, except while they are
        // being shown: what's in the rows isn't the user's doing then.
        let loading_limits = Rc::new(Cell::new(true));
        download_limits.subscribe({
            let loading_limits = loading_limits.clone();
            let (max_sim, per_host, per_host_spin) = (max_sim.clone(), per_host.clone(), per_host_spin.clone());
            let (max_chunks, speed) = (max_chunks.clone(), speed.clone());
            move |limits: DownloadLimits| {
                loading_limits.set(true);
                max_sim.set_value(limits.max_simultaneous as f64);
                per_host.set_enable_expansion(limits.max_simultaneous_per_host_enabled);
                per_host_spin.set_value(limits.max_simultaneous_per_host as f64);
                max_chunks.set_value(limits.max_chunks as f64);
                speed.set_enable_expansion(limits.speed_limit_enabled);
                speed_value.show(limits.speed_limit);
                pause_speed.show(limits.pause_speed);
                loading_limits.set(false);
            }
        });
        let on_limit = |row: &adw::SpinRow, change: fn(&mut DownloadLimits, i32)| {
            let (limits, loading) = (download_limits.clone(), loading_limits.clone());
            row.connect_value_notify(move |row| {
                if !loading.get() {
                    let value = row.value() as i32;
                    limits.update(|limits| change(limits, value));
                }
            });
        };
        on_limit(&max_sim, |limits, value| limits.max_simultaneous = value);
        on_limit(&per_host_spin, |limits, value| limits.max_simultaneous_per_host = value);
        on_limit(&max_chunks, |limits, value| limits.max_chunks = value);
        let on_limit_enabled = |row: &adw::ExpanderRow, change: fn(&mut DownloadLimits, bool)| {
            let (limits, loading) = (download_limits.clone(), loading_limits.clone());
            row.connect_enable_expansion_notify(move |row| {
                if !loading.get() {
                    let enabled = row.enables_expansion();
                    limits.update(|limits| change(limits, enabled));
                }
            });
        };
        on_limit_enabled(&per_host, |limits, on| limits.max_simultaneous_per_host_enabled = on);
        on_limit_enabled(&speed, |limits, on| limits.speed_limit_enabled = on);

        let loading = Rc::new(Cell::new(true));
        let on_choice = |row: &adw::ComboRow,
                         values: &'static [&'static str],
                         save: fn(&GeneralSettings, &str)| {
            let (general, loading) = (general.clone(), loading.clone());
            row.connect_selected_notify(move |row| {
                let Some(value) = values.get(row.selected() as usize) else { return };
                if !loading.get() {
                    let general = general.clone();
                    api_fire(move || save(&general, value));
                }
            });
        };
        on_choice(&remove_combo, &CLEANUP_VALUES, |general, value| {
            let _ = general.set_cleanup_after_download_action(value);
        });
        on_choice(&exists_combo, &EXISTS_VALUES, |general, value| {
            let _ = general.set_if_file_exists_action(value);
        });
        on_choice(&auto_combo, &AUTOSTART_VALUES, |general, value| {
            let _ = general.set_auto_start_download_option(value);
        });
        let on_switch = |row: &adw::SwitchRow, save: fn(&GeneralSettings, bool)| {
            let (general, loading) = (general.clone(), loading.clone());
            row.connect_active_notify(move |row| {
                if !loading.get() {
                    let (general, active) = (general.clone(), row.is_active());
                    api_fire(move || save(&general, active));
                }
            });
        };
        on_switch(&auto_crc, |general, active| {
            let _ = general.set_hash_check_enabled(active);
        });
        on_switch(&restart_crc, |general, active| {
            let _ = general.set_hash_retry_enabled(active);
        });
        on_switch(&open_container, |general, active| {
            let _ = general.set_auto_open_container_after_download(active);
        });
        various_package.connect_active_notify({
            let (linkgrabber, loading) = (linkgrabber.clone(), loading.clone());
            move |row| {
                if !loading.get() {
                    let (linkgrabber, active) = (linkgrabber.clone(), row.is_active());
                    api_fire(move || {
                        let _ = linkgrabber.set_various_package_enabled(active);
                    });
                }
            }
        });
        silent.connect_active_notify({
            let (silent_mode, loading) = (silent_mode.clone(), loading.clone());
            move |row| {
                if !loading.get() {
                    let (silent_mode, active) = (silent_mode.clone(), row.is_active());
                    api_fire(move || {
                        let _ = silent_mode.set_manual_enabled(active);
                    });
                }
            }
        });
        countdown.connect_enable_expansion_notify({
            let (general, loading) = (general.clone(), loading.clone());
            move |row| {
                if !loading.get() {
                    let (general, enabled) = (general.clone(), row.enables_expansion());
                    api_fire(move || {
                        let _ = general.set_show_countdown_on_auto_start_downloads(enabled);
                    });
                }
            }
        });
        countdown_spin.connect_value_notify({
            let (general, loading) = (general.clone(), loading.clone());
            move |row| {
                if !loading.get() {
                    let (general, seconds) = (general.clone(), row.value() as i32);
                    api_fire(move || {
                        let _ = general.set_auto_start_countdown_seconds(seconds);
                    });
                }
            }
        });

        // Loads the remaining settings from the internal JDownloader API
        // once (JDownloader never changes these on its own, and nothing
        // else in gDownloader edits them, so a single one-time load is
        // enough — unlike chunks/parallel downloads/parallel per host
        // above, which the Downloads list's Quick Settings menu can also
        // change and so need the shared, always-current cache instead).
        let (tx, rx) = async_channel::bounded::<GeneralSettingsData>(1);
        let general_for_load = general.clone();
        let linkgrabber_for_load = linkgrabber.clone();
        thread::spawn(move || {
            if let Some(settings) = load_settings_from_api(&general_for_load, &linkgrabber_for_load, &silent_mode) {
                let _ = tx.try_send(settings);
            }
        });

        glib::MainContext::default().spawn_local(async move {
            if let Ok(settings) = rx.recv().await {
                download_folder.set_text(&settings.download_folder);
                rows::select_value(&remove_combo, &CLEANUP_VALUES, &settings.cleanup_after_download);
                rows::select_value(&exists_combo, &EXISTS_VALUES, &settings.if_file_exists);
                rows::select_value(&auto_combo, &AUTOSTART_VALUES, &settings.auto_start);
                countdown.set_enable_expansion(settings.countdown_enabled);
                countdown_spin.set_value(settings.countdown as f64);
                various_package.set_active(settings.various_package);
                auto_crc.set_active(settings.hash_check);
                restart_crc.set_active(settings.hash_retry);
                open_container.set_active(settings.open_container);
                silent.set_active(settings.silent_mode);
                loading.set(false);
            }
        });

        Self { widget }
    }
}

/// The passwords for the archives, with how many there are.
fn extraction_group(settings: ExtractionSettings) -> adw::PreferencesGroup {
    let count = gtk4::Label::new(None);
    count.add_css_class("dim-label");
    count.add_css_class("numeric");
    let row = adw::ActionRow::builder().title(tr!("Passwords").to_string()).activatable(true).sensitive(false).build();
    row.add_suffix(&count);
    row.add_suffix(&gtk4::Image::from_icon_name("go-next-symbolic"));
    let group = rows::group(tr!("Extraction").as_ref(), "", &[row.upcast_ref()]);

    let show_count = {
        let (row, count) = (row.downgrade(), count.downgrade());
        move |passwords: usize| {
            if let (Some(row), Some(count)) = (row.upgrade(), count.upgrade()) {
                count.set_text(&passwords.to_string());
                row.set_sensitive(true);
            }
        }
    };
    group.connect_map({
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
    group
}

fn save_folder(general: &GeneralSettings, row: &adw::EntryRow) {
    let (general, folder) = (general.clone(), row.text().to_string());
    api_fire(move || {
        let _ = general.set_default_download_folder(&folder);
    });
}
