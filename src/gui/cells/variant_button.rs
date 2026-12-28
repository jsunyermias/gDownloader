//! The button to choose which variant of a link to download, such as the resolution
//! of a video, for those whose hoster offers several.

use std::sync::Arc;

use gtk4::gio;
use gtk4::prelude::*;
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
type Choose = fn(&JdApi, &Current, &str) -> anyhow::Result<()>;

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
    let choose: Choose = |api, current, variant| api.set_link_variant(current.link, variant);
    button.set_popover(Some(&variants_popover(api, current, choose, on_chosen)));
    button
}

/// Adds the same link again with another variant.
pub fn new_adding(
    api: &Arc<JdApi>,
    current: impl Fn() -> Option<Current> + 'static,
    on_added: impl Fn() + Clone + 'static,
) -> gtk4::MenuButton {
    let button = gtk4::MenuButton::new();
    button.add_css_class("variant-button");
    button.set_valign(gtk4::Align::Center);
    let choose: Choose = |api, current, variant| api.add_link_variant(current.link, current.package, variant);
    button.set_popover(Some(&variants_popover(api, current, choose, on_added)));
    button
}

fn variants_popover(
    api: &Arc<JdApi>,
    current: impl Fn() -> Option<Current> + 'static,
    choose: Choose,
    on_chosen: impl Fn() + Clone + 'static,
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
                            let list = variant_list(&set_api, current, choose, &variants, &popover, on_chosen);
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

/// The variants to choose from, which may be dozens.
fn variant_list(
    api: &Arc<JdApi>,
    current: Current,
    choose: Choose,
    variants: &[Value],
    popover: &gtk4::Popover,
    on_chosen: impl Fn() + Clone + 'static,
) -> gtk4::ScrolledWindow {
    let list = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let mut group: Option<gtk4::CheckButton> = None;
    for variant in variants {
        let id = get_str_at(variant, "id");
        let check = gtk4::CheckButton::with_label(&variant_name(&get_str_at(variant, "name")));
        check.set_group(group.as_ref());
        check.set_active(id == current.variant);
        group.get_or_insert_with(|| check.clone());
        let (api, popover, on_chosen) = (api.clone(), popover.downgrade(), on_chosen.clone());
        let current = current.clone();
        check.connect_toggled(move |check| {
            if !check.is_active() {
                return;
            }
            let (api, id, on_chosen) = (api.clone(), id.clone(), on_chosen.clone());
            let (current, link) = (current.clone(), current.link);
            crate::gui::spawn::api_call(
                move || choose(&api, &current, &id),
                move |result| {
                    if let Err(e) = result {
                        log::warn!("choosing the variant of link {}: {}", link, e);
                    }
                    on_chosen();
                },
            );
            if let Some(popover) = popover.upgrade() {
                popover.popdown();
            }
        });
        list.append(&check);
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
