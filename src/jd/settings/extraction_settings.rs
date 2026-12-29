use std::collections::HashSet;
use std::sync::Arc;

use anyhow::Result;
use serde_json::json;

use crate::jd::JdApi;

const INTERFACE: &str = "org.jdownloader.extensions.extraction.ExtractionConfig";
const STORAGE: &str = "cfg/org.jdownloader.extensions.extraction.ExtractionExtension";
const PASSWORDS: &str = "PasswordList";

/// What JDownloader's extension to extract archives does with all of them.
#[derive(Clone)]
pub struct ExtractionSettings {
    api: Arc<JdApi>,
}

impl ExtractionSettings {
    pub fn new(api: Arc<JdApi>) -> Self {
        Self { api }
    }

    /// The passwords that are tried with the archives that need one, in order.
    pub fn passwords(&self) -> Result<Vec<String>> {
        Ok(serde_json::from_value(self.api.get_secret_config(INTERFACE, STORAGE, PASSWORDS)?)?)
    }

    /// Changes the passwords from `old` to `new`, and returns those that there are then.
    /// JDownloader adds by itself those that it learns: they're kept if it did meanwhile.
    pub fn change_passwords(&self, old: &[String], new: &[String]) -> Result<Vec<String>> {
        let passwords = merge(&self.passwords()?, old, new);
        self.api.set_secret_config(INTERFACE, STORAGE, PASSWORDS, &json!(passwords))?;
        Ok(passwords)
    }
}

/// `new`, after what is in `current` but wasn't in `old`, without repeating any.
fn merge(current: &[String], old: &[String], new: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let learnt = current.iter().filter(|password| !old.contains(password));
    learnt.chain(new).filter(|password| !password.is_empty() && seen.insert(*password)).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_learnt_meanwhile_is_kept() {
        let list = |text: &str| text.split(',').map(str::to_string).collect::<Vec<_>>();
        assert_eq!(merge(&list("a,b"), &list("a,b"), &list("c,,a,c")), list("c,a"));
        assert_eq!(merge(&list("x,a,b"), &list("a,b"), &list("b")), list("x,b"));
    }
}
