//! The tags that the user gives to the downloads. JDownloader doesn't have them,
//! so they are kept here, by the id of the link, which it keeps between runs.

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
pub fn of(link: &str) -> String {
    TAGS.with_borrow_mut(|tags| {
        let tags = tags.get_or_insert_with(|| crate::config::read_file(FILE));
        tags.get(link).map(|tags| tags.join(", ")).unwrap_or_default()
    })
}

/// Sets those of a link, separated by commas.
pub fn set(link: &str, text: &str) {
    TAGS.with_borrow_mut(|tags| {
        let tags = tags.get_or_insert_with(|| crate::config::read_file(FILE));
        match parse(text) {
            new if new.is_empty() => tags.remove(link),
            new => tags.insert(link.to_string(), new),
        };
        crate::config::write_file(FILE, tags);
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn tidies_tags() {
        assert_eq!(super::tidy(" linux,, ISO , Linux,para ver "), "linux, ISO, para ver");
        assert_eq!(super::tidy(" , "), "");
    }
}
