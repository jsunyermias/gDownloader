//! The tags that the user gives to the downloads. JDownloader doesn't have them,
//! so they are kept here, by the id of the link, which it keeps between runs and when
//! moving it from the Link Collector. It doesn't keep that of the package then, so the
//! tags of a package are those of its links.

use std::cell::RefCell;
use std::collections::HashMap;

const FILE: &str = "tags.json";

thread_local! {
    /// By link.
    static TAGS: RefCell<Option<HashMap<String, Vec<String>>>> = RefCell::default();
}

/// Reads tags separated by commas, without the empty and repeated ones.
fn parse(text: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for tag in text.split(',').map(str::trim).filter(|tag| !tag.is_empty()) {
        if !tags.iter().any(|other| other.to_lowercase() == tag.to_lowercase()) {
            tags.push(tag.to_string());
        }
    }
    tags
}

/// `text`, as it will be shown once it's saved.
pub fn tidy(text: &str) -> String {
    parse(text).join(", ")
}

/// Those of a link, separated by commas.
fn link_key(link: &str) -> String {
    if crate::jd::connection::is_remote() {
        crate::jd::api::direct::remote::link_key(link)
    } else {
        link.to_owned()
    }
}

pub fn of(link: &str) -> String {
    TAGS.with_borrow_mut(|tags| {
        let tags = tags.get_or_insert_with(|| crate::config::read_file(FILE));
        tags.get(&link_key(link)).map(|tags| tags.join(", ")).unwrap_or_default()
    })
}

/// Sets those of a link, separated by commas.
pub fn set(link: &str, text: &str) {
    set_all(std::iter::once((link.to_string(), text.to_string())));
}

/// Sets those of several links, each one with its own.
pub fn set_all(links: impl Iterator<Item = (String, String)>) {
    let mut links = links.peekable();
    if links.peek().is_none() {
        return;
    }
    TAGS.with_borrow_mut(|tags| {
        let tags = tags.get_or_insert_with(|| crate::config::read_file(FILE));
        for (link, text) in links {
            let link = link_key(&link);
            match parse(&text) {
                new if new.is_empty() => tags.remove(&link),
                new => tags.insert(link, new),
            };
        }
        crate::config::write_file(FILE, tags);
    });
}

/// Those that any of the links with `tags` has, separated by commas.
pub fn joined<'a>(tags: impl Iterator<Item = &'a str>) -> String {
    tidy(&tags.collect::<Vec<_>>().join(","))
}

/// Sets those of several links, which had `before` among them. Each one keeps its own,
/// except for those that are gone, and gets the new ones.
pub fn set_joined(links: &[String], before: &str, text: &str) {
    let changes: Vec<_> = links
        .iter()
        .filter_map(|link| {
            let own = of(link);
            let new = changed(&own, before, text);
            (new != own).then(|| (link.clone(), new))
        })
        .collect();
    set_all(changes.into_iter());
}

fn changed(own: &str, before: &str, text: &str) -> String {
    let has = |tags: &str, tag: &str| parse(tags).iter().any(|other| other.to_lowercase() == tag.to_lowercase());
    let mut tags = parse(text);
    tags.retain(|tag| has(own, tag) || !has(before, tag));
    tags.join(", ")
}

#[cfg(test)]
mod tests {
    #[test]
    fn changes_the_tags_of_several_links() {
        assert_eq!(super::joined(["linux, ISO", "", "iso, dvd"].into_iter()), "linux, ISO, dvd");
        let before = "linux, ISO, dvd";
        // A new one is for all, and one that only some have stays only in those.
        assert_eq!(super::changed("linux, ISO", before, "linux, ISO, dvd, x"), "linux, ISO, x");
        assert_eq!(super::changed("", before, "linux, ISO, dvd, x"), "x");
        assert_eq!(super::changed("linux, ISO", before, "ISO, dvd"), "ISO");
        assert_eq!(super::changed("linux", before, ""), "");
    }

    #[test]
    fn tidies_tags() {
        assert_eq!(super::tidy(" linux,, ISO , Linux,para ver "), "linux, ISO, para ver");
        assert_eq!(super::tidy(" , "), "");
    }
}
