// gJDownloader
// Copyright (c) 2026. jsunyermias
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! The progress of a package as a stripe for each of its files, for those that are missing to be seen without
//! expanding it.

use tr::tr;

use crate::gui::cells::row_progress::RowState;

/// The least that a stripe that failed takes, for it to be seen whatever its size is.
const MIN_FAILED: f64 = 0.006;
/// How wide the lines of those disabled are, and the gaps between them.
const LINE: f64 = 0.004;
/// How many of the missing files are named.
const MAX_NAMES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Color {
    Loaded,
    Missing,
    Failed,
    /// When it's most of the bar, for it not to stand out too much.
    SoftFailed,
    Disabled,
}

impl Color {
    fn css(self) -> &'static str {
        match self {
            Self::Loaded => "var(--part-loaded)",
            Self::Missing => "transparent",
            Self::Failed => "var(--part-failed)",
            Self::SoftFailed => "var(--part-soft-failed)",
            Self::Disabled => "var(--part-disabled)",
        }
    }
}

/// A file of the package, which may have several links.
pub struct File<'a> {
    pub name: &'a str,
    /// 0 if unknown.
    pub size: i64,
    /// 0.0-1.0.
    pub progress: f64,
    pub state: RowState,
}

/// Both are empty if there's just one file, or if the bar is of something else.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parts {
    /// The bar, as an image of CSS.
    pub image: String,
    /// Tells which files are missing.
    pub missing: String,
}

impl Parts {
    /// `links` are in the order they're listed.
    pub fn new<'a>(links: impl Iterator<Item = File<'a>>) -> Self {
        let files = without_mirrors(links);
        if files.len() < 2 {
            return Self::default();
        }
        Self { image: image(&files), missing: missing(&files) }
    }
}

fn missing(files: &[File]) -> String {
    let is_missing = |file: &&File| !matches!(file.state, RowState::Finished | RowState::Disabled);
    let mut missing: Vec<&File> = files.iter().filter(is_missing).collect();
    if missing.is_empty() {
        return String::new();
    }
    missing.sort_by_key(|file| file.state != RowState::Failed);
    let mut lines = vec![tr!("{} of {} files missing:", missing.len(), files.len())];
    lines.extend(missing.iter().take(MAX_NAMES).map(|file| file.name.to_string()));
    if missing.len() > MAX_NAMES {
        lines.push("…".to_string());
    }
    lines.join("\n")
}

fn image(files: &[File]) -> String {
    let known: Vec<f64> = files.iter().filter(|file| file.size > 0).map(|file| file.size as f64).collect();
    let average = if known.is_empty() { 1.0 } else { known.iter().sum::<f64>() / known.len() as f64 };
    let size = |file: &File| if file.size > 0 { file.size as f64 } else { average };
    let total: f64 = files.iter().map(size).sum();
    let width = |file: &File| {
        let width = size(file) / total;
        if file.state == RowState::Failed { width.max(MIN_FAILED) } else { width }
    };
    let whole: f64 = files.iter().map(width).sum();
    let failed: f64 = files.iter().filter(|file| file.state == RowState::Failed).map(width).sum();
    let failed_color = if failed > whole / 2.0 { Color::SoftFailed } else { Color::Failed };

    // Those that touch and have the same color are one.
    let mut stripes: Vec<(Color, f64)> = Vec::new();
    let mut end = 0.0;
    let mut add = |color: Color, width: f64| {
        if width <= 0.0 {
            return;
        }
        end += width / whole;
        match stripes.last_mut() {
            Some((last, last_end)) if *last == color => *last_end = end,
            _ => stripes.push((color, end)),
        }
    };
    let is_halfway = |file: &File| !matches!(file.state, RowState::Failed | RowState::Disabled | RowState::Finished);
    // Those halfway that are together fill up as one, or many at once would look like a bar code.
    for group in files.chunk_by(|a, b| is_halfway(a) && is_halfway(b)) {
        let group_width: f64 = group.iter().map(width).sum();
        match group[0].state {
            RowState::Failed => add(failed_color, group_width),
            RowState::Disabled => add(Color::Disabled, group_width),
            _ => {
                let loaded: f64 = group.iter().map(|file| width(file) * file.progress).sum();
                add(Color::Loaded, loaded);
                add(Color::Missing, group_width - loaded);
            }
        }
    }
    let mut start = 0.0;
    let stops: Vec<String> = with_lines(&stripes)
        .iter()
        .map(|(color, end)| {
            let (from, to) = (std::mem::replace(&mut start, *end) * 100.0, end * 100.0);
            format!("{0} {from:.2}%, {0} {to:.2}%", color.css())
        })
        .collect();
    format!("linear-gradient(to right, {})", stops.join(", "))
}

/// With the stripes of those disabled made of thin lines, as any plain gray would look like another state.
fn with_lines(stripes: &[(Color, f64)]) -> Vec<(Color, f64)> {
    let mut all = Vec::new();
    let mut start = 0.0;
    for &(color, end) in stripes {
        if color == Color::Disabled {
            let lines = ((end - start) / LINE) as usize;
            let line = |n: usize| if n % 2 == 0 { Color::Disabled } else { Color::Missing };
            all.extend((1..lines).map(|n| (line(n - 1), start + n as f64 * LINE)));
            all.push((line(lines.max(1) - 1), end));
        } else {
            all.push((color, end));
        }
        start = end;
    }
    all
}

/// With only the link of each file that has got further.
fn without_mirrors<'a>(links: impl Iterator<Item = File<'a>>) -> Vec<File<'a>> {
    let mut files: Vec<File> = Vec::new();
    let mut places = std::collections::HashMap::new();
    let rank = |file: &File| {
        let is_usable = !matches!(file.state, RowState::Failed | RowState::Disabled);
        (file.state == RowState::Finished, is_usable, file.progress)
    };
    for link in links {
        match places.get(link.name) {
            Some(&place) if rank(&link) > rank(&files[place]) => files[place] = link,
            Some(_) => {}
            None => {
                places.insert(link.name, files.len());
                files.push(link);
            }
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(files: &[(&str, i64, f64, RowState)]) -> Parts {
        Parts::new(files.iter().map(|&(name, size, progress, state)| File { name, size, progress, state }))
    }

    fn bar(files: &[(&str, i64, f64, RowState)]) -> String {
        parts(files).image
    }

    #[test]
    fn shows_what_is_missing() {
        use RowState::*;
        assert_eq!(bar(&[("a", 10, 0.5, Active)]), "");
        assert_eq!(
            bar(&[("a", 10, 1.0, Finished), ("b", 10, 1.0, Finished), ("c", 20, 0.5, Active)]),
            "linear-gradient(to right, var(--part-loaded) 0.00%, var(--part-loaded) 75.00%, transparent 75.00%, transparent 100.00%)"
        );
        let failed = bar(&[("a", 1_000_000, 1.0, Finished), ("b", 1, 0.0, Failed)]);
        assert!(failed.contains("var(--part-failed) 99.40%"), "{failed}");
        // Its mirror has it.
        let mirror = bar(&[("a", 10, 0.0, Failed), ("a", 10, 1.0, Finished), ("b", 0, 1.0, Finished)]);
        assert!(!mirror.contains("failed") && !mirror.contains("transparent"), "{mirror}");
    }

    #[test]
    fn those_disabled_have_lines() {
        let lines = with_lines(&[(Color::Loaded, 0.5), (Color::Disabled, 0.512), (Color::Missing, 1.0)]);
        let colors: Vec<Color> = lines.iter().map(|(color, _)| *color).collect();
        use Color::*;
        assert_eq!(colors[..3], [Loaded, Disabled, Missing]);
        assert!(lines.is_sorted_by(|a, b| a.1 <= b.1) && lines.contains(&(Missing, 1.0)));
        // Not even the narrowest is lost.
        assert_eq!(with_lines(&[(Disabled, 0.001), (Missing, 1.0)]), [(Disabled, 0.001), (Missing, 1.0)]);
    }

    #[test]
    fn those_halfway_are_one() {
        use RowState::*;
        assert_eq!(
            bar(&[("a", 10, 0.2, Active), ("b", 10, 0.8, Active), ("c", 20, 0.0, Waiting)]),
            "linear-gradient(to right, var(--part-loaded) 0.00%, var(--part-loaded) 25.00%, transparent 25.00%, transparent 100.00%)"
        );
    }

    #[test]
    fn many_that_failed_are_softer() {
        use RowState::*;
        let most = bar(&[("a", 10, 0.0, Failed), ("b", 10, 0.0, Failed), ("c", 10, 1.0, Finished)]);
        assert!(most.contains("--part-soft-failed") && !most.contains("--part-failed"), "{most}");
    }

    #[test]
    fn names_those_missing() {
        use RowState::*;
        let some = parts(&[("a", 1, 1.0, Finished), ("b", 1, 0.0, Waiting), ("c", 1, 0.0, Failed), ("d", 1, 0.0, Disabled)]);
        assert_eq!(some.missing, "2 of 4 files missing:\nc\nb");
        assert_eq!(parts(&[("a", 1, 1.0, Finished), ("d", 1, 0.0, Disabled)]).missing, "");
    }
}
