//! The slider for the scale of JDownloader's own window, in the settings.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk4::{gio, glib};
use tr::tr;

use crate::jd::window_scale;

/// Until the user moves it, it stays where the desktop has it.
pub fn row() -> adw::PreferencesRow {
    let title = tr!("Window Scale");
    let (least, most) = (f64::from(*window_scale::RANGE.start()), f64::from(*window_scale::RANGE.end()));
    // Java only takes whole numbers for the windows of X11.
    let slider = gtk4::Scale::with_range(gtk4::Orientation::Horizontal, least, most, 1.0);
    slider.set_round_digits(0);
    slider.set_draw_value(false);
    slider.set_hexpand(true);
    slider.set_increments(1.0, 1.0);
    slider.update_property(&[gtk4::accessible::Property::Label(title.as_ref())]);
    for scale in window_scale::RANGE {
        slider.add_mark(scale.into(), gtk4::PositionType::Bottom, Some(&percent(scale)));
    }
    // The wheel is for the page that it's in.
    let controllers = slider.observe_controllers();
    let wheels: Vec<_> = controllers.iter::<glib::Object>().flatten().filter_map(|each| each.downcast().ok()).collect();
    wheels.iter().for_each(|wheel: &gtk4::EventControllerScroll| slider.remove_controller(wheel));

    let label = |text: &str, classes: &[&str]| gtk4::Label::builder().label(text).xalign(0.0).css_classes(classes).build();
    let note = label("", &["dimmed", "caption"]);
    note.set_wrap(true);
    let texts = gtk4::Box::builder().orientation(gtk4::Orientation::Vertical).spacing(3).hexpand(true).build();
    texts.append(&label(title.as_ref(), &[]));
    texts.append(&note);
    let value = label("", &["dimmed", "numeric"]);
    let reset = gtk4::Button::builder()
        .icon_name("edit-undo-symbolic")
        .tooltip_text(tr!("Reset to Default").to_string())
        .valign(gtk4::Align::Center)
        .css_classes(["flat"])
        .build();
    let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    header.append(&texts);
    header.append(&value);
    header.append(&reset);
    let content = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(6)
        .margin_top(9)
        .margin_bottom(6)
        .margin_start(12)
        .margin_end(12)
        .build();
    content.append(&header);
    content.append(&slider);
    let row = adw::PreferencesRow::builder()
        .title(title.to_string())
        .activatable(false)
        .focusable(false)
        .child(&content)
        .build();

    // That of the desktop, once it's known, and whether the slider is being moved from here.
    let desktop = Rc::new(Cell::new(*window_scale::RANGE.start()));
    let is_showing = Rc::new(Cell::new(false));
    let show: Rc<dyn Fn()> = Rc::new({
        let (slider, desktop, is_showing, reset) =
            (slider.downgrade(), desktop.clone(), is_showing.clone(), reset.downgrade());
        move || {
            let (Some(slider), Some(reset)) = (slider.upgrade(), reset.upgrade()) else { return };
            let chosen = window_scale::chosen();
            let scale = chosen.unwrap_or(desktop.get());
            is_showing.set(true);
            slider.set_value(scale.into());
            is_showing.set(false);
            value.set_label(&percent(scale));
            note.set_label(&match chosen {
                None => tr!("Same as the desktop"),
                Some(_) => tr!("Used from the next time that the window opens"),
            });
            reset.set_sensitive(chosen.is_some());
        }
    });
    slider.connect_value_changed({
        let (show, is_showing) = (show.clone(), is_showing.clone());
        move |slider| {
            if !is_showing.get() {
                window_scale::choose(Some(slider.value().round() as u32));
                show();
            }
        }
    });
    reset.connect_clicked({
        let show = show.clone();
        move |_| {
            window_scale::choose(None);
            show();
        }
    });
    show();
    row.connect_map(move |_| {
        let (show, desktop) = (show.clone(), desktop.clone());
        glib::spawn_future_local(async move {
            // It may have to wait for the X server, which GNOME only starts when it's needed.
            if let Ok(scale) = gio::spawn_blocking(window_scale::of_desktop).await {
                desktop.set(scale);
                show();
            }
        });
    });
    row
}

fn percent(scale: u32) -> String {
    format!("{}%", scale * 100)
}
