//! The windows to limit the speed and the simultaneous downloads. What's chosen is saved as
//! soon as it changes, as in the settings.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

use crate::gui::components::rows;
use crate::gui::components::speed_row::SpeedRow;
use crate::gui::download_limits::{DownloadLimits, DownloadLimitsCache};
use crate::gui::downloads_panel::format_size_jd;

const KIB: i32 = 1 << 10;
const MIB: i32 = 1 << 20;
/// The frequent ones, in bytes per second.
const SPEEDS: [i32; 7] = [512 * KIB, MIB, 2 * MIB, 5 * MIB, 10 * MIB, 20 * MIB, 50 * MIB];
const SIMULTANEOUS: [i32; 7] = [1, 2, 3, 4, 5, 10, 20];

/// Limits the speed, also while the downloads are paused. The function that's returned
/// opens it.
pub fn speed_dialog(limits: &DownloadLimitsCache) -> impl Fn(&adw::ApplicationWindow) + 'static {
    let enabled = rows::switch_row(tr!("Limit speed").as_ref());
    let speed = SpeedRow::new(tr!("Speed limit").as_ref(), {
        let limits = limits.clone();
        move |speed| limits.update(move |limits| limits.speed_limit = speed)
    });
    let main = rows::group("", "", &[enabled.upcast_ref(), speed.row.upcast_ref()]);
    let (frequent, show_frequent) = frequent_values(&SPEEDS, |speed| format!("{}/s", format_size_jd(speed.into())), {
        let limits = limits.clone();
        move |speed| {
            limits.update(move |limits| {
                limits.speed_limit_enabled = true;
                limits.speed_limit = speed;
            });
        }
    });
    let paused = SpeedRow::new(tr!("Slow Mode").as_ref(), {
        let limits = limits.clone();
        move |speed| limits.update(move |limits| limits.pause_speed = speed)
    });
    let paused_group = rows::group("", "", &[paused.row.upcast_ref()]);

    enabled.connect_active_notify({
        let limits = limits.clone();
        move |row| {
            let enabled = row.is_active();
            limits.update(move |limits| limits.speed_limit_enabled = enabled);
        }
    });
    limits.subscribe(move |limits| {
        enabled.set_active(limits.speed_limit_enabled);
        speed.row.set_sensitive(limits.speed_limit_enabled);
        speed.show(limits.speed_limit);
        paused.show(limits.pause_speed);
        show_frequent(limits.speed_limit_enabled.then_some(limits.speed_limit));
    });

    let dialog = dialog(tr!("Speed limit").as_ref(), &[&main, &frequent, &paused_group]);
    move |window| dialog.present(Some(window))
}

/// Limits the downloads at once, in total and from each hoster, and their chunks. The
/// function that's returned opens it.
pub fn simultaneous_dialog(limits: &DownloadLimitsCache) -> impl Fn(&adw::ApplicationWindow) + 'static {
    let total = rows::spin_row(tr!("In total").as_ref(), 1.0, 20.0, 1.0);
    let main = rows::group("", "", &[total.upcast_ref()]);
    let (frequent, show_frequent) = frequent_values(&SIMULTANEOUS, |number| number.to_string(), {
        let limits = limits.clone();
        move |number| limits.update(move |limits| limits.max_simultaneous = number)
    });
    let per_host_number = rows::spin_row(tr!("Download").as_ref(), 1.0, 20.0, 1.0);
    let per_host = rows::optional_row(
        tr!("Maximum of simultaneous downloads per host").as_ref(),
        &[per_host_number.upcast_ref()],
    );
    let chunks = rows::spin_row(tr!("Max. Chunks per Download").as_ref(), 1.0, 20.0, 1.0);
    let others = rows::group("", "", &[per_host.upcast_ref(), chunks.upcast_ref()]);

    // While they are being shown, what's in the rows isn't the user's doing.
    let loading = Rc::new(Cell::new(true));
    for (row, change) in [
        (&total, (|limits, value| limits.max_simultaneous = value) as fn(&mut DownloadLimits, i32)),
        (&per_host_number, |limits, value| limits.max_simultaneous_per_host = value),
        (&chunks, |limits, value| limits.max_chunks = value),
    ] {
        let (limits, loading) = (limits.clone(), loading.clone());
        row.connect_value_notify(move |row| {
            if !loading.get() {
                let value = row.value() as i32;
                limits.update(move |limits| change(limits, value));
            }
        });
    }
    per_host.connect_enable_expansion_notify({
        let (limits, loading) = (limits.clone(), loading.clone());
        move |row| {
            if !loading.get() {
                let enabled = row.enables_expansion();
                limits.update(move |limits| limits.max_simultaneous_per_host_enabled = enabled);
            }
        }
    });
    limits.subscribe(move |limits| {
        loading.set(true);
        total.set_value(limits.max_simultaneous.into());
        per_host.set_enable_expansion(limits.max_simultaneous_per_host_enabled);
        per_host_number.set_value(limits.max_simultaneous_per_host.into());
        chunks.set_value(limits.max_chunks.into());
        show_frequent(Some(limits.max_simultaneous));
        loading.set(false);
    });

    let dialog = dialog(tr!("Max. simultaneous downloads").as_ref(), &[&main, &frequent, &others]);
    move |window| dialog.present(Some(window))
}

fn dialog(title: &str, groups: &[&adw::PreferencesGroup]) -> adw::Dialog {
    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 18);
    content.add_css_class("limits");
    for group in groups {
        content.append(*group);
    }
    let scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .propagate_natural_height(true)
        .child(&content)
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&scroll));
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&view));
    adw::Dialog::builder().title(title).content_width(420).child(&toasts).build()
}

/// Buttons to choose one of `values`, and a function to tell which one is the current one.
fn frequent_values(
    values: &[i32],
    name: impl Fn(i32) -> String,
    on_chosen: impl Fn(i32) + 'static,
) -> (adw::PreferencesGroup, impl Fn(Option<i32>) + 'static) {
    let list = adw::WrapBox::builder().child_spacing(6).line_spacing(6).build();
    let on_chosen = Rc::new(on_chosen);
    let mut buttons = Vec::new();
    for &value in values {
        let button = gtk4::ToggleButton::builder().label(name(value)).css_classes(["frequent-value"]).build();
        let on_chosen = on_chosen.clone();
        button.connect_clicked(move |button| {
            on_chosen(value);
            // Nothing has changed if it already was.
            button.set_active(true);
        });
        list.append(&button);
        buttons.push((value, button));
    }
    let group = rows::group(tr!("Frequent values").as_ref(), "", &[list.upcast_ref()]);
    let show = move |current: Option<i32>| {
        for (value, button) in &buttons {
            button.set_active(current == Some(*value));
        }
    };
    (group, show)
}
