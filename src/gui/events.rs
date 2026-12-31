//! Finds out what has happened from how things are each time that JDownloader is asked, for
//! the notifications.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use gtk4::gio;
use gtk4::prelude::*;

/// A download, for [`CompletionWatch`].
pub struct LinkProgress<'a> {
    pub uuid: &'a str,
    pub running: bool,
    pub finished: bool,
    /// Will be downloaded if the downloads go on.
    pub pending: bool,
}

/// Tells when all the downloads are complete, as opposed to stopped.
#[derive(Default)]
pub struct CompletionWatch {
    /// Something has finished since the last time they completed or were
    /// stopped.
    active: bool,
    /// The links that were finished in the last update.
    last: HashSet<String>,
    /// The finished links that aren't news, `None` until first updated.
    known: Option<HashSet<String>>,
}

impl CompletionWatch {
    /// Takes the current state of `links`, and whether JDownloader is
    /// downloading. When they have just completed, returns those that finished
    /// since the previous time.
    pub fn update(&mut self, links: &[LinkProgress], started: bool) -> Option<Vec<String>> {
        let finished: HashSet<String> =
            links.iter().filter(|l| l.finished).map(|l| l.uuid.to_string()).collect();
        let known = self.known.get_or_insert_with(|| {
            self.last = finished.clone();
            finished.clone()
        });
        // A link may be reset and downloaded again.
        known.retain(|uuid| finished.contains(uuid));

        // Not whether any is running: small files are over between updates.
        self.active |= !finished.is_subset(&self.last);
        self.last = finished.clone();

        if links.iter().any(|l| l.running) {
            return None;
        }
        if links.iter().any(|l| l.pending) {
            self.active &= started;
            return None;
        }
        if !std::mem::take(&mut self.active) {
            return None;
        }
        let news: Vec<String> =
            links.iter().map(|l| l.uuid.to_string()).filter(|l| finished.contains(l) && !known.contains(l)).collect();
        *known = finished;
        (!news.is_empty()).then_some(news)
    }
}

/// Tells what has just become something: finished, failed...
#[derive(Default)]
pub struct NewsWatch {
    /// Those that already were, `None` until first updated.
    known: Option<HashSet<String>>,
}

impl NewsWatch {
    /// Takes all those that are now, and returns the new ones.
    pub fn update<'a>(&mut self, now: impl IntoIterator<Item = &'a str>) -> Vec<String> {
        let now: Vec<&str> = now.into_iter().collect();
        let Some(known) = self.known.replace(now.iter().map(|id| id.to_string()).collect()) else {
            return Vec::new();
        };
        now.into_iter().filter(|id| !known.contains(*id)).map(str::to_string).collect()
    }
}

/// Tells of the links that are added, all together once no more of them come.
#[derive(Default)]
pub struct CollectorWatch {
    news: NewsWatch,
    waiting: Vec<String>,
    /// How many updates they have been waiting for since the last one came.
    rounds: u32,
}

impl CollectorWatch {
    /// How long to wait for them to be checked.
    const MAX_ROUNDS: u32 = 15;

    /// Takes the links there are, and whether they have been checked.
    pub fn update(&mut self, links: &[(&str, bool)]) -> Vec<String> {
        let news = self.news.update(links.iter().map(|(uuid, _)| *uuid));
        if !self.waiting.is_empty() {
            let there: HashSet<&str> = links.iter().map(|(uuid, _)| *uuid).collect();
            self.waiting.retain(|uuid| there.contains(uuid.as_str()));
        }
        if !news.is_empty() {
            self.waiting.extend(news);
            self.rounds = 0;
            return Vec::new();
        }
        if self.waiting.is_empty() {
            return Vec::new();
        }
        self.rounds += 1;
        let unchecked: HashSet<&str> = links.iter().filter(|(_, is_checked)| !is_checked).map(|(uuid, _)| *uuid).collect();
        let are_checked = !self.waiting.iter().any(|uuid| unchecked.contains(uuid.as_str()));
        if are_checked || self.rounds >= Self::MAX_ROUNDS { std::mem::take(&mut self.waiting) } else { Vec::new() }
    }
}

/// Tells when something starts or ends being so, once it's known how it was.
#[derive(Default)]
pub struct ChangeWatch(Option<bool>);

impl ChangeWatch {
    pub fn update(&mut self, now: bool) -> Option<bool> {
        self.0.replace(now).filter(|before| *before != now).map(|_| now)
    }
}

/// Tells once that JDownloader hasn't answered for a while, if it did before.
#[derive(Default)]
pub struct AnswerWatch {
    last: Option<Instant>,
    is_told: bool,
}

impl AnswerWatch {
    /// It may be starting again.
    const PATIENCE: Duration = Duration::from_secs(60);

    pub fn update(&mut self, has_answered: bool, now: Instant) -> bool {
        if has_answered {
            *self = Self { last: Some(now), is_told: false };
            return false;
        }
        let is_late = self.last.is_some_and(|last| now.duration_since(last) >= Self::PATIENCE);
        let is_news = is_late && !self.is_told;
        self.is_told |= is_late;
        is_news
    }
}

/// How much is free and how much is needed, for the first file system where the downloads
/// don't fit. `needs` has the bytes left for each folder. Blocking.
pub fn lack_of_space(needs: &HashMap<String, u64>) -> Option<(u64, u64)> {
    if crate::jd::connection::is_remote() {
        return None;
    }
    let mut systems: HashMap<String, (u64, u64)> = HashMap::new();
    for (folder, needed) in needs {
        // It isn't there until something is downloaded to it.
        let Some(folder) = Path::new(folder).ancestors().find(|folder| folder.is_dir()) else {
            continue;
        };
        let folder = gio::File::for_path(folder);
        let id = folder
            .query_info("id::filesystem", gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE)
            .ok()
            .and_then(|info| info.attribute_string("id::filesystem"));
        let free = folder.query_filesystem_info("filesystem::free", gio::Cancellable::NONE).ok();
        let free = free.filter(|info| info.has_attribute("filesystem::free")).map(|info| info.attribute_uint64("filesystem::free"));
        let (Some(id), Some(free)) = (id, free) else {
            continue;
        };
        let system = systems.entry(id.to_string()).or_insert((free, 0));
        system.1 += needed;
    }
    systems.into_values().find(|(free, needed)| needed > free)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each link as a letter: running, finished, pending or error.
    fn update(watch: &mut CompletionWatch, links: &str, started: bool) -> Option<usize> {
        let uuids: Vec<String> = (0..links.len()).map(|i| i.to_string()).collect();
        let links: Vec<_> = links
            .chars()
            .zip(&uuids)
            .map(|(state, uuid)| LinkProgress {
                uuid,
                running: state == 'r',
                finished: state == 'f',
                pending: state == 'r' || state == 'p',
            })
            .collect();
        watch.update(&links, started).map(|news| news.len())
    }

    #[test]
    fn news_are_told_once() {
        let mut watch = NewsWatch::default();
        assert!(watch.update(["1"]).is_empty());
        assert_eq!(watch.update(["1", "2"]), ["2"]);
        assert!(watch.update(["1", "2"]).is_empty());
        // Tried again.
        assert!(watch.update(["2"]).is_empty());
        assert_eq!(watch.update(["2", "1"]), ["1"]);
    }

    #[test]
    fn links_are_told_together_once_checked() {
        let mut watch = CollectorWatch::default();
        assert!(watch.update(&[("1", true)]).is_empty());
        assert!(watch.update(&[("1", true), ("2", false)]).is_empty());
        assert!(watch.update(&[("1", true), ("2", true), ("3", false)]).is_empty());
        assert!(watch.update(&[("1", true), ("2", true), ("3", false)]).is_empty());
        assert_eq!(watch.update(&[("1", true), ("2", true), ("3", true)]), ["2", "3"]);
        assert!(watch.update(&[("1", true), ("2", true), ("3", true)]).is_empty());
        // Those that are never checked, and those that are removed before.
        assert!(watch.update(&[("4", false), ("5", true)]).is_empty());
        let told = (0..CollectorWatch::MAX_ROUNDS).map(|_| watch.update(&[("4", false)])).last();
        assert_eq!(told.unwrap(), ["4"]);
    }

    #[test]
    fn changes_need_something_before() {
        let mut watch = ChangeWatch::default();
        assert_eq!(watch.update(true), None);
        assert_eq!(watch.update(true), None);
        assert_eq!(watch.update(false), Some(false));
        assert_eq!(watch.update(true), Some(true));
    }

    #[test]
    fn silence_is_told_once_after_a_while() {
        let (mut watch, start) = (AnswerWatch::default(), Instant::now());
        let after = |seconds| start + Duration::from_secs(seconds);
        // It hasn't started yet.
        assert!(!watch.update(false, after(500)));
        assert!(!watch.update(true, after(501)));
        assert!(!watch.update(false, after(510)));
        assert!(watch.update(false, after(570)));
        assert!(!watch.update(false, after(700)));
        assert!(!watch.update(true, after(701)));
        assert!(watch.update(false, after(800)));
    }

    #[test]
    fn downloads_have_to_fit_together() {
        let folder = std::env::temp_dir().to_str().unwrap().to_string();
        assert_eq!(lack_of_space(&HashMap::from([(folder.clone(), 1)])), None);
        let (free, needed) = lack_of_space(&HashMap::from([(folder.clone(), 1 << 62), (folder + "/not/there", 5)])).unwrap();
        assert!(free < needed);
        assert_eq!(needed, (1 << 62) + 5);
    }

    #[test]
    fn completion_counts_what_finished_since_the_last_one() {
        let mut watch = CompletionWatch::default();
        assert_eq!(update(&mut watch, "ffrp", true), None);
        // Between a link and the next.
        assert_eq!(update(&mut watch, "fffp", true), None);
        assert_eq!(update(&mut watch, "ffff", true), Some(2));
        assert_eq!(update(&mut watch, "ffff", false), None);
        // The first one, again.
        assert_eq!(update(&mut watch, "rfff", true), None);
        assert_eq!(update(&mut watch, "ffff", false), Some(1));
    }

    #[test]
    fn stopping_is_not_completing() {
        let mut watch = CompletionWatch::default();
        assert_eq!(update(&mut watch, "frr", true), None);
        assert_eq!(update(&mut watch, "ffp", false), None);
        // The pending one is removed.
        assert_eq!(update(&mut watch, "ff", false), None);
        assert_eq!(update(&mut watch, "ffr", true), None);
        assert_eq!(update(&mut watch, "fff", false), Some(2));
    }

    #[test]
    fn small_files_may_not_be_seen_running() {
        let mut watch = CompletionWatch::default();
        assert_eq!(update(&mut watch, "fp", false), None);
        assert_eq!(update(&mut watch, "ff", false), Some(1));
    }

    #[test]
    fn nothing_to_tell_if_all_failed() {
        let mut watch = CompletionWatch::default();
        assert_eq!(update(&mut watch, "fr", true), None);
        assert_eq!(update(&mut watch, "fe", false), None);
    }
}
