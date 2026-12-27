use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;
use std::rc::Rc;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crate::gui::components::editable_list::ListActions;
use crate::gui::components::{rows, EditableList};
use crate::gui::dialogs::ScriptEditDialog;
use crate::gui::spawn::api_fire;
use crate::jd::{EventScripterSettings, EventTrigger, JdApi, ScriptEntry, INTERNAL_JD_PORT};

/// Mirrors `EventScripterConfigPanel`'s "Example Scripts" menu
/// (`btnDefault`): a handful of ready-made scripts bundled with
/// JDownloader itself (`org/jdownloader/extensions/eventscripter/examples/*.js`),
/// offered as a quick way to add a working script instead of starting from
/// a blank one.
fn example_scripts() -> Vec<(EventTrigger, String, &'static str)> {
    vec![
        (
            EventTrigger::OnPackageFinished,
            tr!("Create an Info-File in the Download-Folder with detailed information")
                .to_string(),
            include_str!("../../../../data/resources/jd/eventscripter_examples/infofile.js"),
        ),
        (
            EventTrigger::OnDownloadControllerStopped,
            tr!("Play a Wav File").to_string(),
            include_str!("../../../../data/resources/jd/eventscripter_examples/playsound.js"),
        ),
        (
            EventTrigger::Interval,
            tr!("Play a Sound (Wav) when downloads and extraction stopped").to_string(),
            include_str!(
                "../../../../data/resources/jd/eventscripter_examples/playWavWhenInactive.js"
            ),
        ),
        (
            EventTrigger::Interval,
            tr!("Reset a Download if the speed is low").to_string(),
            include_str!("../../../../data/resources/jd/eventscripter_examples/speedReset.js"),
        ),
    ]
}

fn wait_ready(scripts: &EventScripterSettings) -> bool {
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        if scripts.is_ready() {
            return true;
        }
        thread::sleep(Duration::from_millis(500));
    }
    false
}

pub struct ScriptsPage {
    pub widget: adw::PreferencesPage,
    /// Whether the scripts run at all, set by whoever knows about the extension
    /// that runs them.
    pub enable: adw::SwitchRow,
    /// To be made insensitive while they don't.
    pub scripts: adw::PreferencesGroup,
}

impl ScriptsPage {
    pub fn build() -> Self {
        let api = Arc::new(JdApi::new(format!("http://localhost:{}", INTERNAL_JD_PORT)));
        let scripter = EventScripterSettings::new(api);

        let enable = rows::switch_row(tr!("Enable Scripts").as_ref());
        let enable_group = rows::group(
            "",
            tr!("Run JavaScript automatically when a chosen event occurs (Eventscripter).").as_ref(),
            &[enable.upcast_ref()],
        );
        let scripts = EditableList::new(
            tr!("Scripts").as_ref(),
            ListActions {
                describe: |script: &ScriptEntry| {
                    (script.name.clone().unwrap_or_default(), script.event_trigger.label())
                },
                is_enabled: |script| script.enabled,
                set_enabled: |script, enabled| script.enabled = enabled,
                create: || ScriptEntry::new(tr!("New script").as_ref()),
                edit: |parent, script, on_save| ScriptEditDialog::show(parent, script, on_save),
                duplicate: None,
                save: Box::new({
                    let scripter = scripter.clone();
                    move |scripts| {
                        let (scripter, scripts) = (scripter.clone(), scripts.to_vec());
                        api_fire(move || {
                            let _ = scripter.set_scripts(&scripts);
                        });
                    }
                }),
            },
        );
        scripts.group.set_header_suffix(Some(&examples_button(&scripts)));

        let (tx, rx) = async_channel::bounded::<Vec<ScriptEntry>>(1);
        thread::spawn(move || {
            if wait_ready(&scripter) {
                let _ = tx.try_send(scripter.get_scripts().unwrap_or_default());
            }
        });
        glib::MainContext::default().spawn_local({
            let scripts = scripts.clone();
            async move {
                if let Ok(list) = rx.recv().await {
                    scripts.load(list);
                }
            }
        });

        Self {
            widget: rows::page(&[&enable_group, &scripts.group]),
            enable,
            scripts: scripts.group.clone(),
        }
    }
}

/// Adds one of the example scripts, in the order of JDownloader's own menu: by
/// trigger and description.
fn examples_button(scripts: &Rc<EditableList<ScriptEntry>>) -> gtk4::MenuButton {
    let mut examples: Vec<_> = example_scripts()
        .into_iter()
        .map(|(trigger, description, script)| (trigger.label(), description, trigger, script))
        .collect();
    examples.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));

    let menu = gio::Menu::new();
    for (index, (_, description, ..)) in examples.iter().enumerate() {
        menu.append(Some(description), Some(&format!("examples.add({index})")));
    }
    let add = gio::SimpleAction::new("add", Some(glib::VariantTy::INT32));
    add.connect_activate({
        // The button, which this belongs to, is in the list's group.
        let scripts = Rc::downgrade(scripts);
        move |_, index| {
            let index = index.and_then(|index| index.get::<i32>()).unwrap_or(-1);
            let example = usize::try_from(index).ok().and_then(|index| examples.get(index));
            if let Some(((_, description, trigger, script), scripts)) = example.zip(scripts.upgrade()) {
                let mut entry = ScriptEntry::new(description);
                entry.event_trigger = *trigger;
                entry.script = Some(script.to_string());
                scripts.push(entry);
            }
        }
    });
    let actions = gio::SimpleActionGroup::new();
    actions.add_action(&add);

    let button = gtk4::MenuButton::builder()
        .label(tr!("Example Scripts").to_string())
        .valign(gtk4::Align::Center)
        .css_classes(["flat"])
        .menu_model(&menu)
        .build();
    button.insert_action_group("examples", Some(&actions));
    button
}
