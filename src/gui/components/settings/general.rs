use adw::prelude::*;
use crate::jd::connection::both;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crate::gui::spawn::{api_call, api_read, api_save};

use crate::gui::components::rows;
use crate::gui::components::speed_row::SpeedRow;
use crate::gui::{autostart, background, details_place, keep_awake};
use crate::gui::download_limits::{DownloadLimits, DownloadLimitsCache};
use crate::jd::{GeneralSettings, JdApi, LinkgrabberSettings};

/// Tells what was chosen to do when the window is closed, and lets it be asked again.
fn show_background(row: &adw::SwitchRow, ask_again: Option<&gtk4::Button>, choice: Option<bool>) {
    row.set_subtitle(&match choice {
        Some(_) => tr!("Open gJDownloader again to get its window back"),
        None => tr!("It will be asked when the window is closed"),
    });
    if let Some(button) = ask_again {
        button.set_sensitive(choice.is_some());
    }
}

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
        }
    }
}

fn load_settings_from_api(
    general: &GeneralSettings,
    linkgrabber: &LinkgrabberSettings,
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

    let (folder, (texts, (countdown, (hashes, links)))) = both(
        || general.get_default_download_folder(),
        || {
            both(
                || {
                    both(
                        || general.get_cleanup_after_download_action(),
                        || both(|| general.get_if_file_exists_action(), || general.get_auto_start_download_option()),
                    )
                },
                || {
                    both(
                        || {
                            both(
                                || general.get_show_countdown_on_auto_start_downloads(),
                                || general.get_auto_start_countdown_seconds(),
                            )
                        },
                        || {
                            both(
                                || both(|| general.get_hash_check_enabled(), || general.get_hash_retry_enabled()),
                                || {
                                    both(
                                        || general.get_auto_open_container_after_download(),
                                        || linkgrabber.get_various_package_enabled(),
                                    )
                                },
                            )
                        },
                    )
                },
            )
        },
    );
    let default = GeneralSettingsData::default();
    let d = GeneralSettingsData {
        download_folder: folder.unwrap_or(default.download_folder),
        cleanup_after_download: texts.0.unwrap_or(default.cleanup_after_download),
        if_file_exists: texts.1.0.unwrap_or(default.if_file_exists),
        auto_start: texts.1.1.unwrap_or(default.auto_start),
        countdown_enabled: countdown.0.unwrap_or(default.countdown_enabled),
        countdown: countdown.1.unwrap_or(default.countdown),
        hash_check: hashes.0.unwrap_or(default.hash_check),
        hash_retry: hashes.1.unwrap_or(default.hash_retry),
        open_container: links.0.unwrap_or(default.open_container),
        various_package: links.1.unwrap_or(default.various_package),
    };
    Some(d)
}

/// What JDownloader calls the options of each row, in order.
const CLEANUP_VALUES: [&str; 4] = [
    "CLEANUP_IMMEDIATELY",
    "CLEANUP_ONCE_AT_STARTUP",
    "CLEANUP_AFTER_PACKAGE_HAS_FINISHED",
    "NEVER",
];
pub(super) const EXISTS_VALUES: [&str; 4] = ["OVERWRITE_FILE", "SKIP_FILE", "AUTO_RENAME", "ASK_FOR_EACH_FILE"];
const AUTOSTART_VALUES: [&str; 3] = ["ALWAYS", "ONLY_IF_EXIT_WITH_RUNNING_DOWNLOADS", "NEVER"];

/// The names of the [`EXISTS_VALUES`].
pub(super) fn exists_options() -> [String; 4] {
    [
        tr!("Overwrite existing file").to_string(),
        tr!("Skip file").to_string(),
        tr!("Auto-rename").to_string(),
        tr!("Ask for each file").to_string(),
    ]
}

pub struct GeneralSettingsPage {
    pub widget: adw::PreferencesPage,
}

impl GeneralSettingsPage {
    pub fn build(download_limits: DownloadLimitsCache, jdownloader: &adw::PreferencesGroup) -> Self {
        let api = Arc::new(JdApi::new());
        let general = GeneralSettings::new(Arc::clone(&api));
        let linkgrabber = LinkgrabberSettings::new(Arc::clone(&api));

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
            move |speed| limits.update(move |limits| limits.speed_limit = speed)
        });
        let speed = rows::optional_row(tr!("Speed limit").as_ref(), &[speed_value.row.upcast_ref()]);
        let pause_speed = SpeedRow::new(tr!("Speed limit in slow mode").as_ref(), {
            let limits = download_limits.clone();
            move |speed| limits.update(move |limits| limits.pause_speed = speed)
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
            &exists_options(),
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

        let autostart = rows::switch_row(tr!("Start when logging in").as_ref());
        autostart.set_subtitle(tr!("In the background, without its window").as_ref());
        autostart.set_active(autostart::is_enabled());
        autostart.connect_active_notify(|row| {
            let enabled = row.is_active();
            if enabled == autostart::is_enabled() {
                return;
            }
            // The desktop may ask the user.
            row.set_sensitive(false);
            let row = row.clone();
            api_call(move || autostart::set_enabled(enabled), move |result| {
                if let Err(e) = result {
                    log::warn!("starting when logging in couldn't be changed: {e:#}");
                }
                row.set_active(autostart::is_enabled());
                row.set_sensitive(true);
            });
        });
        let in_background = rows::switch_row(tr!("Keep running when the window is closed").as_ref());
        let ask_again = gtk4::Button::builder()
            .icon_name("edit-undo-symbolic")
            .tooltip_text(tr!("Ask again when closing"))
            .valign(gtk4::Align::Center)
            .css_classes(["flat"])
            .build();
        in_background.add_suffix(&ask_again);
        // Before the switch, for this to be in line with the others.
        if let Some(suffixes) = ask_again.parent().and_downcast::<gtk4::Box>() {
            suffixes.reorder_child_after(&ask_again, None::<&gtk4::Widget>);
        }
        // It also changes when it's asked.
        let show_choice = {
            let (row, ask_again) = (in_background.downgrade(), ask_again.downgrade());
            let is_showing = Rc::new(Cell::new(false));
            in_background.connect_active_notify({
                let (is_showing, ask_again) = (is_showing.clone(), ask_again.clone());
                move |row| {
                    if !is_showing.get() {
                        background::set_enabled(row.is_active());
                        show_background(row, ask_again.upgrade().as_ref(), Some(row.is_active()));
                    }
                }
            });
            move || {
                if let Some(row) = row.upgrade() {
                    let choice = background::choice();
                    is_showing.set(true);
                    row.set_active(choice.unwrap_or(true));
                    is_showing.set(false);
                    show_background(&row, ask_again.upgrade().as_ref(), choice);
                }
            }
        };
        show_choice();
        ask_again.connect_clicked({
            let show_choice = show_choice.clone();
            move |_| {
                background::forget_choice();
                show_choice();
            }
        });
        in_background.connect_map(move |_| show_choice());
        let details = rows::combo_row(
            tr!("Properties Panel").as_ref(),
            &[tr!("Beside the list").to_string(), tr!("Below the list").to_string()],
        );
        details.set_selected(details_place::is_below().into());
        details.connect_selected_notify(|row| details_place::set_below(row.selected() == 1));
        let running_group = rows::group(
            "gJDownloader",
            "",
            &[details.upcast_ref(), autostart.upcast_ref(), in_background.upcast_ref()],
        );

        let widget = rows::page(&[
            &folder_group,
            &management_group,
            &autostart_group,
            &links_group,
            &writing_group,
            &running_group,
            jdownloader,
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
                    limits.update(move |limits| change(limits, value));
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
                    limits.update(move |limits| change(limits, enabled));
                }
            });
        };
        on_limit_enabled(&per_host, |limits, on| limits.max_simultaneous_per_host_enabled = on);
        on_limit_enabled(&speed, |limits, on| limits.speed_limit_enabled = on);

        let loading = Rc::new(Cell::new(true));
        let on_choice = |row: &adw::ComboRow,
                         values: &'static [&'static str],
                         save: fn(&GeneralSettings, &str) -> anyhow::Result<bool>| {
            let (general, loading) = (general.clone(), loading.clone());
            row.connect_selected_notify(move |row| {
                let Some(value) = values.get(row.selected() as usize) else { return };
                if !loading.get() {
                    let general = general.clone();
                    api_save("a general setting", move || save(&general, value));
                }
            });
        };
        on_choice(&remove_combo, &CLEANUP_VALUES, |general, value| general.set_cleanup_after_download_action(value));
        on_choice(&exists_combo, &EXISTS_VALUES, |general, value| general.set_if_file_exists_action(value));
        on_choice(&auto_combo, &AUTOSTART_VALUES, |general, value| general.set_auto_start_download_option(value));
        let on_switch = |row: &adw::SwitchRow, save: fn(&GeneralSettings, bool) -> anyhow::Result<bool>| {
            let (general, loading) = (general.clone(), loading.clone());
            row.connect_active_notify(move |row| {
                if !loading.get() {
                    let (general, active) = (general.clone(), row.is_active());
                    api_save("a general setting", move || save(&general, active));
                }
            });
        };
        on_switch(&auto_crc, |general, active| general.set_hash_check_enabled(active));
        on_switch(&restart_crc, |general, active| general.set_hash_retry_enabled(active));
        on_switch(&open_container, |general, active| general.set_auto_open_container_after_download(active));
        various_package.connect_active_notify({
            let (linkgrabber, loading) = (linkgrabber.clone(), loading.clone());
            move |row| {
                if !loading.get() {
                    let (linkgrabber, active) = (linkgrabber.clone(), row.is_active());
                    api_save("various package", move || linkgrabber.set_various_package_enabled(active));
                }
            }
        });
        countdown.connect_enable_expansion_notify({
            let (general, loading) = (general.clone(), loading.clone());
            move |row| {
                if !loading.get() {
                    let (general, enabled) = (general.clone(), row.enables_expansion());
                    api_save("countdown", move || general.set_show_countdown_on_auto_start_downloads(enabled));
                }
            }
        });
        countdown_spin.connect_value_notify({
            let (general, loading) = (general.clone(), loading.clone());
            move |row| {
                if !loading.get() {
                    let (general, seconds) = (general.clone(), row.value() as i32);
                    api_save("countdown", move || general.set_auto_start_countdown_seconds(seconds));
                }
            }
        });

        // JDownloader never changes the rest on its own, and nothing else edits them, so they
        // are only read again when there's another JDownloader. The limits above can also be
        // changed from the list, so they are in a shared cache.
        let show = Rc::new(move |settings: GeneralSettingsData| {
            loading.set(true);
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
            loading.set(false);
        });
        let load = move || {
            let (general, linkgrabber, show) = (general.clone(), linkgrabber.clone(), show.clone());
            api_read(
                move || load_settings_from_api(&general, &linkgrabber),
                move |settings| {
                    if let Some(settings) = settings {
                        show(settings);
                        crate::gui::busy::updated(crate::gui::busy::Part::Settings);
                    }
                },
            );
        };
        load();
        crate::gui::devices::on_change(load);

        Self { widget }
    }
}

fn save_folder(general: &GeneralSettings, row: &adw::EntryRow) {
    let Some(folder) = crate::gui::save_to::usable(&row.text()) else {
        row.add_css_class("error");
        return;
    };
    row.remove_css_class("error");
    let general = general.clone();
    api_save("the download folder", move || general.set_default_download_folder(&folder));
}
