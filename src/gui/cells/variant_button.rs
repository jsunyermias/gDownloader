//! The button to choose which variant of a link to download, such as the resolution
//! of a video, for those whose hoster offers several.

use std::sync::Arc;
use std::time::Duration;

use gtk4::gio;
use adw::prelude::*;
use serde_json::Value;

use crate::gui::downloads_panel::{get_str_at, Variant};
use crate::gui::media_format::variant_name;
use crate::jd::JdApi;

/// A link with several variants.
#[derive(Clone, Debug)]
pub struct Current {
    pub link: i64,
    pub package: i64,
    /// The id of its variant.
    pub variant: String,
}

/// What to do with a variant that the user chooses.
#[derive(Clone, Copy, PartialEq)]
pub enum Purpose {
    Change,
    Add,
}

/// Returns the id of the new link, if there's one: JDownloader says nothing when the package
/// already had it.
fn add_variant(api: &JdApi, current: &Current, variant: &str) -> anyhow::Result<Option<i64>> {
    let ids = || -> anyhow::Result<Vec<i64>> {
        let links = api.query_linkcollector_links()?;
        let links = links.iter().filter(|link| link.get("packageUUID").and_then(Value::as_i64) == Some(current.package));
        Ok(links.filter_map(|link| link.get("uuid").and_then(Value::as_i64)).collect())
    };
    let before = ids()?;
    api.add_link_variant(current.link, current.package, variant)?;
    // It may take a moment.
    for _ in 0..8 {
        if let Some(added) = ids()?.into_iter().find(|id| !before.contains(id)) {
            return Ok(Some(added));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Ok(None)
}

/// Hidden until it's given a variant by [`show`]. `on_chosen` is called once JDownloader
/// knows about another one.
pub fn new(
    api: &Arc<JdApi>,
    current: impl Fn() -> Option<Current> + 'static,
    on_chosen: impl Fn() + Clone + 'static,
) -> gtk4::MenuButton {
    let icon = gtk4::Image::new();
    let label = gtk4::Label::new(None);
    // Between the language and the quality.
    label.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
    let content = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    content.append(&icon);
    content.append(&label);
    content.append(&gtk4::Image::from_icon_name("pan-down-symbolic"));
    let button = gtk4::MenuButton::new();
    button.set_child(Some(&content));
    button.add_css_class("variant-button");
    button.set_valign(gtk4::Align::Center);
    button.set_visible(false);
    button.set_popover(Some(&variants_popover(api, current, Purpose::Change, move |_| on_chosen())));
    button
}

/// Adds the same link again with another variant. `on_added` is given its package and the new
/// link, if it wasn't there already.
pub fn new_adding(
    api: &Arc<JdApi>,
    current: impl Fn() -> Option<Current> + 'static,
    on_added: impl Fn(Option<(i64, i64)>) + Clone + 'static,
) -> gtk4::MenuButton {
    let button = gtk4::MenuButton::new();
    button.add_css_class("variant-button");
    button.set_valign(gtk4::Align::Center);
    button.set_popover(Some(&variants_popover(api, current, Purpose::Add, on_added)));
    button
}

/// The variants to choose from, for `purpose`. `on_chosen` is given the package and the new link,
/// if there's one.
pub fn variants_popover(
    api: &Arc<JdApi>,
    current: impl Fn() -> Option<Current> + 'static,
    purpose: Purpose,
    on_chosen: impl Fn(Option<(i64, i64)>) + Clone + 'static,
) -> gtk4::Popover {
    let popover = gtk4::Popover::new();
    popover.add_css_class("menu");

    // Each time it opens, as they aren't known until then.
    popover.connect_show({
        let api = api.clone();
        move |popover| {
            let Some(current) = current() else {
                return;
            };
            popover.set_child(Some(&adw::Spinner::new()));
            let (popover, set_api, on_chosen) = (popover.downgrade(), api.clone(), on_chosen.clone());
            let (api, link) = (api.clone(), current.link);
            crate::gui::spawn::api_call(
                move || api.get_link_variants(link),
                move |variants| {
                    let Some(popover) = popover.upgrade() else {
                        return;
                    };
                    match variants {
                        Ok(variants) if !variants.is_empty() => {
                            let close = {
                                let popover = popover.downgrade();
                                move || {
                                    if let Some(popover) = popover.upgrade() {
                                        popover.popdown();
                                    }
                                }
                            };
                            let list = variant_list(&set_api, current, purpose, &variants, &popover, close, on_chosen);
                            popover.set_child(Some(&list));
                        }
                        other => {
                            log::warn!("no variants for link {}: {:?}", link, other.err());
                            popover.popdown();
                        }
                    }
                },
            );
        }
    });
    popover
}

/// What adding a format does, as it could seem that the link would have both.
pub fn adding_note() -> String {
    tr!("It's added as a new link in the same package. The current one doesn't change.").to_string()
}

/// The same in a dialog about the link `name`, over `parent`.
pub fn ask_variant(
    parent: &impl IsA<gtk4::Widget>,
    api: &Arc<JdApi>,
    name: &str,
    current: Current,
    purpose: Purpose,
    on_chosen: impl Fn(Option<(i64, i64)>) + Clone + 'static,
) {
    let (heading, body) = match purpose {
        Purpose::Add => (tr!("Add Format"), format!("{name}\n\n{}", adding_note())),
        Purpose::Change => (tr!("Format"), name.to_string()),
    };
    let dialog = crate::gui::dialogs::alert(Some(heading.as_ref()), Some(&body));
    dialog.add_response("cancel", tr!("Cancel").as_ref());
    dialog.set_close_response("cancel");
    dialog.set_extra_child(Some(&adw::Spinner::new()));
    dialog.present(Some(parent));
    let (parent, dialog) = (parent.as_ref().clone(), dialog.downgrade());
    let (set_api, api, link) = (api.clone(), api.clone(), current.link);
    crate::gui::spawn::api_call(
        move || api.get_link_variants(link),
        move |variants| {
            let Some(dialog) = dialog.upgrade() else {
                return;
            };
            match variants {
                Ok(variants) if !variants.is_empty() => {
                    let close = {
                        let dialog = dialog.downgrade();
                        move || {
                            if let Some(dialog) = dialog.upgrade() {
                                dialog.close();
                            }
                        }
                    };
                    let list = variant_list(&set_api, current, purpose, &variants, &parent, close, on_chosen);
                    dialog.set_extra_child(Some(&list));
                }
                other => {
                    log::warn!("no variants for link {}: {:?}", link, other.err());
                    dialog.close();
                }
            }
        },
    );
}

/// The variants to choose from, which may be dozens.
fn variant_list(
    api: &Arc<JdApi>,
    current: Current,
    purpose: Purpose,
    variants: &[Value],
    parent: &impl IsA<gtk4::Widget>,
    close: impl Fn() + Clone + 'static,
    on_chosen: impl Fn(Option<(i64, i64)>) + Clone + 'static,
) -> gtk4::ScrolledWindow {
    let list = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let mut group: Option<gtk4::CheckButton> = None;
    for variant in variants {
        let id = get_str_at(variant, "id");
        let name = variant_name(&get_str_at(variant, "name"));
        let is_current = id == current.variant;
        let choose = {
            let (api, parent, on_chosen) = (api.clone(), parent.as_ref().downgrade(), on_chosen.clone());
            let close = close.clone();
            let (current, name) = (current.clone(), name.clone());
            move || {
                close();
                let Some(parent) = parent.upgrade() else { return };
                let overlay = parent.ancestor(adw::ToastOverlay::static_type()).and_downcast::<adw::ToastOverlay>();
                let (api, id, on_chosen) = (api.clone(), id.clone(), on_chosen.clone());
                let (current, link, package) = (current.clone(), current.link, current.package);
                let name = name.clone();
                crate::gui::spawn::api_call(
                    move || match purpose {
                        Purpose::Change => api.set_link_variant(current.link, &id).map(|_| None),
                        Purpose::Add => add_variant(&api, &current, &id),
                    },
                    move |result| {
                        let added = result.as_ref().ok().copied().flatten().map(|added| (package, added));
                        let outcome = match &result {
                            Ok(_) if purpose == Purpose::Change => None,
                            Ok(Some(_)) => Some(tr!("Added").to_string()),
                            Ok(None) => Some(tr!("File already exists").to_string()),
                            Err(e) => {
                                log::warn!("choosing the variant of link {}: {}", link, e);
                                Some(e.to_string())
                            }
                        };
                        if let Some((outcome, overlay)) = outcome.zip(overlay) {
                            let toast = adw::Toast::new(&format!("{outcome}: {name}"));
                            toast.set_use_markup(false);
                            overlay.add_toast(toast);
                        }
                        on_chosen(added);
                    },
                );
            }
        };
        match purpose {
            Purpose::Change => {
                let check = gtk4::CheckButton::with_label(&name);
                check.set_group(group.as_ref());
                check.set_active(is_current);
                group.get_or_insert_with(|| check.clone());
                check.connect_toggled(move |check| {
                    if check.is_active() {
                        choose();
                    }
                });
                list.append(&check);
            }
            // It's the one that there is.
            Purpose::Add if is_current => {}
            Purpose::Add => {
                let label = gtk4::Label::builder().label(&name).xalign(0.0).build();
                let button = gtk4::Button::builder().child(&label).css_classes(["flat", "body"]).build();
                button.connect_clicked(move |_| choose());
                list.append(&button);
            }
        }
    }
    gtk4::ScrolledWindow::builder()
        .child(&list)
        .max_content_height(320)
        .propagate_natural_height(true)
        .propagate_natural_width(true)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .build()
}

/// Shows the current variant in a button of [`new`], or hides it if there isn't one.
pub fn show(button: &gtk4::MenuButton, variant: Option<&Variant>) {
    button.set_visible(variant.is_some());
    let icon = button.child().and_then(|content| content.first_child()).and_downcast::<gtk4::Image>();
    let label = icon.as_ref().and_then(|icon| icon.next_sibling()).and_downcast::<gtk4::Label>();
    if let Some(((icon, label), variant)) = icon.zip(label).zip(variant) {
        icon.set_visible(variant.icon.is_some());
        if let Some(gicon) = &variant.icon {
            icon.set_from_gicon(gicon as &gio::Icon);
        }
        label.set_text(&variant.name);
        // It may not fit.
        button.set_tooltip_text(Some(&variant.name));
    }
}
