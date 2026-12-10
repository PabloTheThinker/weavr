//! Multitrack recording settings and chapter markers.
//!
//! A recording always carries the Master mix as audio track 1. With
//! multitrack on, it also carries the selected mixer tracks (1–6, each the
//! sum of the channels assigned to it) and optionally the VOD mix (master
//! without channels whose "VOD" box is unticked, e.g. music). Every extra
//! bus is AAC-encoded once per canvas and shared by all recordings on it.

use serde::{Deserialize, Serialize};

use crate::audio::mixer::{Bus, MAX_TRACKS};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MultitrackSettings {
    pub enabled: bool,
    /// Which of tracks 1..6 to record.
    pub tracks: [bool; MAX_TRACKS],
    pub vod: bool,
}

impl Default for MultitrackSettings {
    fn default() -> Self {
        Self { enabled: false, tracks: [true, true, false, false, false, false], vod: false }
    }
}

impl MultitrackSettings {
    /// Audio buses a recording carries, in track order. Master is first.
    pub fn buses(&self) -> Vec<Bus> {
        let mut v = vec![Bus::Master];
        if self.enabled {
            v.extend(self.tracks.iter().enumerate().filter(|(_, on)| **on).map(|(i, _)| Bus::Track(i as u8)));
            if self.vod {
                v.push(Bus::Vod);
            }
        }
        v
    }
}

/// A chapter marker: offset from the start of the recording, and a title.
#[derive(Debug, Clone, PartialEq)]
pub struct Chapter {
    pub at_ns: u64,
    pub title: String,
}

/// Turn markers into non-overlapping chapters that cover the recording:
/// sorted, de-duplicated (markers closer than 1 s collapse into the later
/// title), each ending where the next starts and the last at `end_ns`. A
/// "Start" chapter is added when the first marker is not at 0.
pub fn chapter_spans(markers: &[Chapter], end_ns: u64) -> Vec<(u64, u64, String)> {
    let mut m: Vec<Chapter> = markers.iter().filter(|c| c.at_ns < end_ns).cloned().collect();
    m.sort_by_key(|c| c.at_ns);
    let mut dedup: Vec<Chapter> = Vec::new();
    for c in m {
        match dedup.last_mut() {
            Some(last) if c.at_ns.saturating_sub(last.at_ns) < 1_000_000_000 => *last = Chapter { at_ns: last.at_ns, title: c.title },
            _ => dedup.push(c),
        }
    }
    if dedup.is_empty() {
        return Vec::new();
    }
    if dedup[0].at_ns >= 1_000_000_000 {
        dedup.insert(0, Chapter { at_ns: 0, title: "Start".into() });
    } else {
        dedup[0].at_ns = 0;
    }
    let mut out = Vec::new();
    for (i, c) in dedup.iter().enumerate() {
        let stop = dedup.get(i + 1).map(|n| n.at_ns).unwrap_or(end_ns);
        out.push((c.at_ns, stop, c.title.clone()));
    }
    out
}

/// FFmpeg metadata file with the chapters (for tools and for MP4, which
/// GStreamer cannot write chapters into): `ffmpeg -i rec.mp4 -i
/// rec.chapters.txt -map_metadata 1 -codec copy out.mp4`.
pub fn ffmetadata(spans: &[(u64, u64, String)]) -> String {
    let mut s = String::from(";FFMETADATA1\n");
    for (a, b, t) in spans {
        let t = t.replace(['=', ';', '#', '\\', '\n'], " ");
        s.push_str(&format!("[CHAPTER]\nTIMEBASE=1/1000000000\nSTART={a}\nEND={b}\ntitle={t}\n"));
    }
    s
}

/// "1:02:03" / "2:03".
pub fn fmt_hms(d: std::time::Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1_000_000_000;

    #[test]
    fn buses_follow_settings() {
        assert_eq!(MultitrackSettings::default().buses(), vec![Bus::Master]);
        let m = MultitrackSettings { enabled: true, tracks: [true, false, true, false, false, false], vod: true };
        assert_eq!(m.buses(), vec![Bus::Master, Bus::Track(0), Bus::Track(2), Bus::Vod]);
    }

    #[test]
    fn chapters_cover_the_recording() {
        let marks = vec![
            Chapter { at_ns: 30 * S, title: "Q&A".into() },
            Chapter { at_ns: 10 * S, title: "Intro".into() },
            Chapter { at_ns: 10 * S + 200_000_000, title: "Intro (fixed)".into() },
            Chapter { at_ns: 99 * S, title: "after the end".into() },
        ];
        let spans = chapter_spans(&marks, 60 * S);
        assert_eq!(
            spans,
            vec![(0, 10 * S, "Start".to_string()), (10 * S, 30 * S, "Intro (fixed)".to_string()), (30 * S, 60 * S, "Q&A".to_string())]
        );
        assert!(chapter_spans(&[], 60 * S).is_empty());
        // a marker right at the start becomes the first chapter
        let spans = chapter_spans(&[Chapter { at_ns: 200_000_000, title: "Go".into() }], 5 * S);
        assert_eq!(spans, vec![(0, 5 * S, "Go".to_string())]);
        let meta = ffmetadata(&spans);
        assert!(meta.starts_with(";FFMETADATA1\n[CHAPTER]"));
        assert!(meta.contains("END=5000000000\ntitle=Go"));
        assert_eq!(fmt_hms(std::time::Duration::from_secs(3723)), "1:02:03");
        assert_eq!(fmt_hms(std::time::Duration::from_secs(123)), "2:03");
    }
}
