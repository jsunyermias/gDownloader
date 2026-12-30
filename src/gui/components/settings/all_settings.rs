//! The settings of JDownloader that have no page of their own: those of its plugins, by their
//! hoster, and the advanced ones. The rows are only made for what is opened or searched.

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use serde_json::Value;

use super::config_rows::load_when_shown;
use super::setting_row::{readable, setting_row, Known, Save};
use crate::gui::components::rows;
use crate::gui::spawn::api_call;
use crate::jd::{AllSettings, JdApi, Setting};

/// How many results are shown at first, and how many more each time.
const RESULTS: usize = 40;

#[derive(Clone, Copy, PartialEq)]
enum Which {
    Plugins,
    Advanced,
}

/// The settings of the same thing, in the parts that it has.
struct Topic {
    title: String,
    /// In the plugins, whether it solves captchas instead of downloading.
    is_captcha: bool,
    parts: Vec<(String, Vec<Rc<Known>>)>,
}

/// Where the settings of a plugin are: what the plugin does, and its hoster.
fn plugin_of(setting: &Setting) -> Option<(&str, &str)> {
    let (kind, host) = setting.storage.as_deref()?.strip_prefix("cfg/plugins/")?.split_once('/')?;
    Some((kind, if host == "Youtube" { "youtube.com" } else { host }))
}

/// "org.jdownloader.settings.GeneralSettings" as "General".
fn topic_of(interface: &str) -> String {
    let name = interface.rsplit('.').next().unwrap_or(interface);
    let short = ["ConfigInterface", "Settings", "Config", "Setup"].iter().find_map(|end| name.strip_suffix(end));
    readable(short.filter(|name| !name.is_empty()).unwrap_or(name))
}

/// As they are read, with the numbers in their order.
fn compare(a: &str, b: &str) -> Ordering {
    let split = |text: &str| {
        let words = text.split(' ').map(|word| (word.parse::<u64>().unwrap_or(u64::MAX), word.to_lowercase()));
        words.collect::<Vec<_>>()
    };
    split(a).cmp(&split(b))
}

fn topics(settings: Vec<Setting>, which: Which) -> Vec<Topic> {
    let mut found: BTreeMap<(bool, String), BTreeMap<&str, Vec<Rc<Known>>>> = BTreeMap::new();
    for setting in settings {
        let (topic, part) = match (which, plugin_of(&setting)) {
            (Which::Plugins, Some((kind, host))) => {
                let part = if kind == "CRAWLER" { "CRAWLER" } else { "" };
                ((kind != "CAPTCHA", host.to_string()), part)
            }
            (Which::Advanced, None) => ((true, topic_of(&setting.interface)), ""),
            _ => continue,
        };
        let value = RefCell::new(setting.value.clone());
        found.entry(topic).or_default().entry(part).or_default().push(Rc::new(Known { setting, value }));
    }
    let topics = found.into_iter().map(|((is_other, title), parts)| {
        let is_only = parts.len() == 1;
        let parts = parts.into_iter().map(|(part, mut settings)| {
            settings.sort_by(|a, b| {
                let (a, b) = (&a.setting.key, &b.setting.key);
                // What turns the rest on goes first.
                (a != "Enabled").cmp(&(b != "Enabled")).then_with(|| compare(&readable(a), &readable(b)))
            });
            let title = match part {
                _ if is_only => String::new(),
                "CRAWLER" => tr!("Links").to_string(),
                _ => tr!("Download").to_string(),
            };
            (title, settings)
        });
        Topic { title, is_captcha: !is_other, parts: parts.collect() }
    });
    let mut topics: Vec<Topic> = topics.collect();
    topics.sort_by_key(|topic| (!topic.is_captcha, topic.title.to_lowercase()));
    topics
}

/// Whether `text` has all of the `words`, which are in lower case.
fn matches(text: &str, words: &[String]) -> bool {
    let text = text.to_lowercase();
    words.iter().all(|word| text.contains(word))
}

fn words(search: &str) -> Vec<String> {
    search.to_lowercase().split_whitespace().map(String::from).collect()
}

struct Browser {
    which: Which,
    navigation: adw::NavigationView,
    stack: gtk4::Stack,
    /// What `stack` has in its page of the list, and in that of the results.
    list: adw::Bin,
    results: adw::Bin,
    search: gtk4::SearchEntry,
    topics: RefCell<Rc<Vec<Topic>>>,
    /// The rows of the topics, to hide those that aren't searched.
    rows: RefCell<Vec<(adw::ActionRow, adw::PreferencesGroup)>>,
    shown_results: Cell<usize>,
    save: Save,
}

pub fn plugins_page() -> adw::NavigationPage {
    Browser::build(Which::Plugins, tr!("Plugins").as_ref())
}

pub fn advanced_page() -> adw::NavigationPage {
    Browser::build(Which::Advanced, tr!("Advanced Settings").as_ref())
}

/// A page with its header bar.
fn page(title: &str, content: &impl IsA<gtk4::Widget>) -> (adw::NavigationPage, adw::ToolbarView) {
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(content));
    (adw::NavigationPage::new(&view, title), view)
}

impl Browser {
    fn build(which: Which, title: &str) -> adw::NavigationPage {
        let api = Arc::new(JdApi::new());
        let toasts = adw::ToastOverlay::new();
        let search = gtk4::SearchEntry::builder().placeholder_text(tr!("Search").to_string()).hexpand(true).build();
        let (list, results) = (adw::Bin::new(), adw::Bin::new());
        let empty = adw::StatusPage::builder()
            .icon_name("system-search-symbolic")
            .title(tr!("No Results Found").to_string())
            .css_classes(["compact"])
            .build();
        let stack = gtk4::Stack::builder().vexpand(true).transition_type(gtk4::StackTransitionType::Crossfade).build();
        stack.add_named(&list, Some("list"));
        stack.add_named(&results, Some("results"));
        stack.add_named(&empty, Some("empty"));

        let (root, view) = page(title, &stack);
        // As wide as the rows of the page.
        search.set_margin_start(12);
        search.set_margin_end(12);
        search.set_margin_bottom(6);
        let clamp = adw::Clamp::builder().maximum_size(600).child(&search).build();
        view.add_top_bar(&clamp);
        // Of the whole section: opening one of its pages isn't leaving it.
        let scope = if which == Which::Plugins { super::Scope::Plugins } else { super::Scope::Advanced };
        view.add_top_bar(&super::scope_banner(scope, &toasts));
        let navigation = adw::NavigationView::new();
        navigation.add(&root);
        toasts.set_child(Some(&navigation));

        let save = Self::saver(&api, &toasts);
        let browser = Rc::new(Self {
            which,
            navigation,
            stack,
            list,
            results,
            search,
            topics: RefCell::default(),
            rows: RefCell::default(),
            shown_results: Cell::new(RESULTS),
            save,
        });
        browser.search.connect_search_changed({
            let browser = Rc::downgrade(&browser);
            move |_| {
                if let Some(browser) = browser.upgrade() {
                    browser.shown_results.set(RESULTS);
                    browser.show_found();
                }
            }
        });
        let settings = Arc::new(AllSettings::new(api));
        let load = move || {
            let list = settings.list()?;
            anyhow::ensure!(!list.is_empty(), "JDownloader has no settings yet");
            Ok(list)
        };
        load_when_shown(&root, load, move |settings| browser.show(topics(settings, which)));
        adw::NavigationPage::new(&toasts, title)
    }

    fn saver(api: &Arc<JdApi>, toasts: &adw::ToastOverlay) -> Save {
        let (api, toasts) = (api.clone(), toasts.downgrade());
        Rc::new(move |known, value, on_saved| {
            let (settings, setting) = (AllSettings::new(api.clone()), known.setting.clone());
            let save = move || match value {
                Some(value) => settings.set(&setting, &value).map(|()| value),
                None => settings.reset(&setting),
            };
            let (known, toasts) = (known.clone(), toasts.clone());
            api_call(save, move |saved: anyhow::Result<Value>| {
                match saved {
                    Ok(value) => {
                        known.value.replace(value);
                    }
                    Err(e) => {
                        log::warn!("{e:#}");
                        if let Some(toasts) = toasts.upgrade() {
                            toasts.add_toast(adw::Toast::new(tr!("JDownloader doesn't accept that value").as_ref()));
                        }
                    }
                }
                let value = known.value.borrow().clone();
                on_saved(&value);
            });
        })
    }

    /// They may have changed since the last time.
    fn show(self: &Rc<Self>, topics: Vec<Topic>) {
        let is_same = {
            let old = self.topics.borrow();
            old.len() == topics.len() && old.iter().zip(&topics).all(|(old, new)| old.title == new.title)
        };
        self.topics.replace(Rc::new(topics));
        if !is_same {
            self.build_list();
        }
        self.show_found();
    }

    fn build_list(self: &Rc<Self>) {
        let topics = self.topics.borrow().clone();
        let page = adw::PreferencesPage::new();
        let mut made = Vec::new();
        for is_captcha in [true, false] {
            let of_kind: Vec<_> = topics.iter().enumerate().filter(|(_, topic)| topic.is_captcha == is_captcha).collect();
            if of_kind.is_empty() {
                continue;
            }
            let (title, description) = match self.which {
                Which::Plugins if is_captcha => (tr!("Captcha Services").to_string(), String::new()),
                Which::Plugins => (tr!("Hosters").to_string(), String::new()),
                Which::Advanced => {
                    (String::new(), tr!("A wrong value here can make JDownloader fail. These names are only in English.").to_string())
                }
            };
            let group = rows::group(&title, &description, &[]);
            for (index, topic) in of_kind {
                let row = adw::ActionRow::builder().title(&topic.title).use_markup(false).activatable(true).build();
                row.add_suffix(&gtk4::Image::from_icon_name("go-next-symbolic"));
                let browser = Rc::downgrade(self);
                row.connect_activated(move |_| {
                    if let Some(browser) = browser.upgrade() {
                        browser.open(index);
                    }
                });
                group.add(&row);
                made.push((row, group.clone()));
            }
            page.add(&group);
        }
        self.rows.replace(made);
        self.list.set_child(Some(&page));
    }

    fn open(&self, index: usize) {
        let topics = self.topics.borrow().clone();
        let Some(topic) = topics.get(index) else { return };
        let content = adw::PreferencesPage::new();
        for (title, settings) in &topic.parts {
            let group = rows::group(title, "", &[]);
            for known in settings {
                group.add(&setting_row(known, &self.save));
            }
            content.add(&group);
        }
        self.navigation.push(&page(&topic.title, &content).0);
    }

    fn show_found(self: &Rc<Self>) {
        let words = words(&self.search.text());
        let is_found = match self.which {
            Which::Plugins => self.filter_list(&words),
            Which::Advanced if words.is_empty() => true,
            Which::Advanced => {
                let is_found = self.build_results(&words);
                self.stack.set_visible_child_name(if is_found { "results" } else { "empty" });
                return;
            }
        };
        self.stack.set_visible_child_name(if is_found { "list" } else { "empty" });
        // Nothing keeps its rows then.
        self.results.set_child(gtk4::Widget::NONE);
    }

    /// Whether some row is left.
    fn filter_list(&self, words: &[String]) -> bool {
        let rows = self.rows.borrow();
        let mut groups: Vec<(&adw::PreferencesGroup, bool)> = Vec::new();
        for (row, group) in rows.iter() {
            let is_found = matches(&row.title(), words);
            row.set_visible(is_found);
            match groups.last_mut().filter(|(last, _)| *last == group) {
                Some((_, any)) => *any |= is_found,
                None => groups.push((group, is_found)),
            }
        }
        for (group, any) in &groups {
            group.set_visible(*any);
        }
        groups.iter().any(|(_, any)| *any)
    }

    /// The settings themselves, by their topics. Whether there's some.
    fn build_results(self: &Rc<Self>, words: &[String]) -> bool {
        let topics = self.topics.borrow().clone();
        let content = adw::PreferencesPage::new();
        let (mut left, mut rest) = (self.shown_results.get(), 0);
        for topic in topics.iter() {
            let found: Vec<_> = topic
                .parts
                .iter()
                .flat_map(|(_, settings)| settings)
                .filter(|known| {
                    let Setting { key, docs, .. } = &known.setting;
                    let docs = docs.as_deref().unwrap_or_default();
                    matches(&format!("{} {} {key} {docs}", topic.title, readable(key)), words)
                })
                .collect();
            let shown = found.len().min(left);
            left -= shown;
            rest += found.len() - shown;
            if shown > 0 {
                let group = rows::group(&topic.title, "", &[]);
                for known in &found[..shown] {
                    group.add(&setting_row(known, &self.save));
                }
                content.add(&group);
            }
        }
        if rest > 0 {
            let more = adw::ButtonRow::builder().title(tr!("Show {} more", rest.min(RESULTS)).to_string()).build();
            let browser = Rc::downgrade(self);
            more.connect_activated(move |_| {
                if let Some(browser) = browser.upgrade() {
                    browser.shown_results.set(browser.shown_results.get() + RESULTS);
                    browser.show_found();
                }
            });
            content.add(&rows::group("", "", &[more.upcast_ref()]));
        }
        self.results.set_child(Some(&content));
        left < self.shown_results.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(interface: &str, storage: Option<&str>, key: &str) -> Setting {
        serde_json::from_value(serde_json::json!({"interfaceName": interface, "storage": storage, "key": key})).unwrap()
    }

    #[test]
    fn the_parts_of_a_hoster_are_together() {
        let all = || {
            vec![
                setting("a.MegaNzConfig", Some("cfg/plugins/HOSTER/mega.nz"), "SelectQuality1080"),
                setting("a.MegaNzConfig", Some("cfg/plugins/HOSTER/mega.nz"), "SelectQuality360"),
                setting("a.MegaNzFolderConfig", Some("cfg/plugins/CRAWLER/mega.nz"), "B"),
                setting("a.TwoCaptcha", Some("cfg/plugins/CAPTCHA/2captcha.com"), "Apple"),
                setting("a.TwoCaptcha", Some("cfg/plugins/CAPTCHA/2captcha.com"), "Enabled"),
                setting("org.jdownloader.settings.GeneralSettings", None, "C"),
            ]
        };
        let plugins = topics(all(), Which::Plugins);
        let titles: Vec<_> = plugins.iter().map(|topic| (topic.title.as_str(), topic.parts.len())).collect();
        assert_eq!(titles, [("2captcha.com", 1), ("mega.nz", 2)]);
        assert_eq!(plugins[0].parts[0].1[0].setting.key, "Enabled");
        assert_eq!(plugins[1].parts[0].1[0].setting.key, "SelectQuality360");
        let advanced = topics(all(), Which::Advanced);
        assert_eq!(advanced.len(), 1);
        assert_eq!(advanced[0].title, "General");
    }

    #[test]
    fn a_search_needs_all_its_words() {
        assert!(matches("Max downloads per host", &words(" HOST max ")));
        assert!(!matches("Max downloads per host", &words("host min")));
    }
}
