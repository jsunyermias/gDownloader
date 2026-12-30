//! The log, without the names of the folders and files of the user, which the errors of the system also tell.

use std::io::Write;

pub fn init() {
    env_logger::Builder::from_default_env()
        .format(|out, record| {
            let text = without_paths(&record.args().to_string());
            writeln!(out, "[{} {:<5} {}] {text}", out.timestamp(), record.level(), record.target())
        })
        .init();
}

/// With `…` instead of each absolute path or address, which are taken to end where their quotes do. Without
/// them it can't be told, as a name may have anything: only what follows the last colon of the line is left.
/// So it's better not to write them.
fn without_paths(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    let mut before = None;
    while let Some(letter) = rest.chars().next() {
        let starts = letter == '/' || rest.starts_with("~/");
        let is_inside = before.is_some_and(|before: char| before.is_alphanumeric() || "._-<".contains(before));
        let is_alone = rest.chars().nth(1).is_none_or(char::is_whitespace) && letter == '/';
        if !starts || is_inside || is_alone {
            result.push(letter);
            before = Some(letter);
            rest = &rest[letter.len_utf8()..];
            continue;
        }
        let quote = match before {
            Some('"') => Some('"'),
            Some('\'') => Some('\''),
            Some('“') => Some('”'),
            Some('‘') => Some('’'),
            Some('«') => Some('»'),
            _ => None,
        };
        let end = match quote {
            Some(quote) => rest.find(quote),
            None => {
                let line = rest.find('\n').unwrap_or(rest.len());
                Some(rest[..line].rfind(": ").unwrap_or(line))
            }
        };
        result.push('…');
        before = Some('…');
        rest = &rest[end.unwrap_or(rest.len())..];
    }
    result
}

#[cfg(test)]
mod tests {
    use super::without_paths;

    #[test]
    fn hides_only_the_paths() {
        for (text, expected) in [
            ("opening /home/ana/Mis fotos/a.zip: No such file", "opening …: No such file"),
            ("opening /home/ana/Informe: privado.pdf: denied", "opening …: denied"),
            ("a /b c\nd /e: f", "a …\nd …: f"),
            ("Error opening file “/home/ana/x: y.zip”: denied", "Error opening file “…”: denied"),
            (r#"Folder { real: "/mnt/a b" }"#, r#"Folder { real: "…" }"#),
            ("showing ~/a", "showing …"),
            ("file:///home/ana/ñ", "file:…"),
            ("JDownloader API downloadsV2/queryLinks returned 500", "JDownloader API downloadsV2/queryLinks returned 500"),
            ("5 / 10 KiB/s", "5 / 10 KiB/s"),
            ("", ""),
        ] {
            assert_eq!(without_paths(text), expected);
        }
    }
}
