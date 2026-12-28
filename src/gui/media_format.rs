//! The formats among which JDownloader lets one choose what to download of a video or a
//! song. It gets them with ffmpeg, joining or converting what the hoster has.

use serde_json::Value;

/// Of the ids of the variants, which are like `MP4_H264_1080P_30FPS_AAC_128KBIT_DASH`.
const CONTAINERS: [&str; 12] =
    ["MP4", "MKV", "WEBM", "FLV", "3GP", "THREEGP", "M4A", "AAC", "OPUS", "OGG", "MP3", "DEMUX"];
const CODECS: [&str; 11] =
    ["H263", "H264", "H265", "VP8", "VP9", "AV1", "AAC", "OPUS", "VORBIS", "MP3", "AMR"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaFormat {
    /// The kind of file, such as "MP4".
    pub container: String,
    /// What's in it, such as "H264 1080p 30 fps" and "AAC 128 kbit/s". Empty if unknown.
    pub streams: Vec<String>,
}

impl MediaFormat {
    /// The container and then the streams.
    pub fn parts(&self) -> impl Iterator<Item = &str> {
        std::iter::once(&self.container).chain(&self.streams).map(String::as_str)
    }
}

/// The name in the id of a variant, which may come with more data.
fn name_of(id: &str) -> String {
    let named = serde_json::from_str::<Value>(id).ok();
    let name = named.as_ref().and_then(|value| value.get("id").unwrap_or(value).as_str());
    name.unwrap_or(id).to_string()
}

/// The name JDownloader gives to a variant, without the language it repeats in those with
/// only audio, such as "Spanish (Original) 128 Spanish (Original) kbit/s.M4A".
pub fn variant_name(name: &str) -> String {
    let words: Vec<&str> = name.split(' ').collect();
    let number = words.iter().position(|word| word.parse::<u32>().is_ok());
    match number.map(|at| (&words[..at], &words[at], &words[at + 1..])) {
        Some((language, number, rest)) if !language.is_empty() && rest.starts_with(language) => {
            [language, &[*number], &rest[language.len()..]].concat().join(" ")
        }
        _ => name.to_string(),
    }
}

/// `None` if the id isn't that of a known format.
pub fn parse(id: &str) -> Option<MediaFormat> {
    let name = name_of(id);
    let mut parts = name.split('_');
    let container = parts.next().filter(|part| CONTAINERS.contains(part))?;
    let container = match container {
        // The audio of any video.
        "DEMUX" => match parts.next()? {
            "GENERIC" => return Some(MediaFormat { container: tr!("Audio").to_string(), ..Default::default() }),
            audio => audio,
        },
        "THREEGP" => "3GP",
        "WEBM" => "WebM",
        "OPUS" => "Opus",
        other => other,
    };
    let mut streams: Vec<String> = Vec::new();
    for part in parts {
        let number = |unit: &str| part.strip_suffix(unit).filter(|number| number.parse::<u32>().is_ok());
        let text = if CODECS.contains(&part) {
            streams.push(if part == "OPUS" { "Opus" } else { part }.to_string());
            continue;
        } else if let Some(height) = number("P") {
            format!("{height}p")
        } else if let Some(rate) = number("FPS") {
            format!("{rate} fps")
        } else if let Some(rate) = number("KBIT") {
            format!("{rate} kbit/s")
        } else {
            // How it's sent, such as DASH.
            continue;
        };
        match streams.last_mut() {
            Some(stream) => *stream = format!("{stream} {text}"),
            None => streams.push(text),
        }
    }
    Some(MediaFormat { container: container.to_string(), streams })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(id: &str) -> Option<String> {
        parse(id).map(|format| format.parts().collect::<Vec<_>>().join(" · "))
    }

    #[test]
    fn describes_the_formats() {
        let video = r#"{"data":"{\"fps\":30}","id":"MP4_H264_1080P_30FPS_AAC_128KBIT_DASH"}"#;
        assert_eq!(text(video).as_deref(), Some("MP4 · H264 1080p 30 fps · AAC 128 kbit/s"));
        assert_eq!(text("AAC_128KBIT_DASH").as_deref(), Some("AAC · 128 kbit/s"));
        assert_eq!(text("DEMUX_MP3").as_deref(), Some("MP3"));
        assert_eq!(text("ORIGINAL"), None);
        assert_eq!(text("1"), None);
    }

    #[test]
    fn names_the_language_once() {
        let audio = "Spanish (United States) (Original) 128 Spanish (United States) (Original) kbit/s.M4A";
        assert_eq!(variant_name(audio), "Spanish (United States) (Original) 128 kbit/s.M4A");
        assert_eq!(variant_name("Arabic 48 Arabic kbit/s.OPUS"), "Arabic 48 kbit/s.OPUS");
        for same in [
            "Spanish (Original) 1440p 60fps-AV1-Video & AAC-Audio.MP4",
            "128 kbit/s.M4A",
            "Image: Best Quality Image",
            "Subtitle: Arabic [Speech2Text]",
            "",
        ] {
            assert_eq!(variant_name(same), same);
        }
    }

    #[test]
    fn leaves_out_what_is_not_media() {
        assert_eq!(text(r#"{"data":"{}","id":"IMAGE_MAX"}"#), None);
        assert_eq!(text("DESCRIPTION"), None);
    }
}
