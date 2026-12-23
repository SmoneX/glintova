// SPDX-License-Identifier: GPL-3.0-or-later
//! Sidecar subtitle discovery for media opened through `glintova://`.
//!
//! mpv's built-in `sub-auto` looks for subtitle files next to the media path it
//! was given, but our media streams come from the custom `glintova://<id>`
//! protocol, which has no directory on disk. The app therefore finds
//! same-directory subtitle files itself and hands them to mpv with `sub-add`.

use std::path::{Path, PathBuf};

/// Subtitle extensions accepted for sidecar auto-loading, manual loading and
/// drag & drop.
pub const SUBTITLE_EXTS: &[&str] = &["srt", "ass", "ssa", "vtt", "sub", "idx", "sup"];

/// Upper bound of sidecar files added for one media file.
const SIDECAR_MAX: usize = 16;

pub fn is_subtitle_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| SUBTITLE_EXTS.iter().any(|s| s.eq_ignore_ascii_case(ext)))
        .unwrap_or(false)
}

/// Subtitle files next to `video` whose stem is the video's stem or starts
/// with `<video stem>.` (e.g. `movie.srt`, `movie.zh.ass`, `movie.forced.vtt`).
///
/// Exact-stem files come first, the rest sorted by file name (case-insensitive).
pub fn sidecar_subtitles(video: &Path) -> Vec<PathBuf> {
    let Some(dir) = video.parent() else {
        return Vec::new();
    };
    let Some(stem) = video.file_stem().and_then(|s| s.to_str()) else {
        return Vec::new();
    };
    if stem.is_empty() {
        return Vec::new();
    }
    let stem_lc = stem.to_lowercase();
    let prefix = format!("{stem_lc}.");
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = Vec::new();
    for entry in rd.flatten() {
        if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let path = entry.path();
        if !is_subtitle_path(&path) {
            continue;
        }
        let Some(cstem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let cstem_lc = cstem.to_lowercase();
        if cstem_lc == stem_lc || cstem_lc.starts_with(&prefix) {
            out.push(path);
        }
    }
    out.sort_by_cached_key(|p| {
        let name_lc = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        let cstem_lc = p
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        let exact = u8::from(cstem_lc != stem_lc);
        (exact, name_lc)
    });
    out.truncate(SIDECAR_MAX);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static SEQ: AtomicU32 = AtomicU32::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "glintova-subs-{}-{n}-{tag}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn detects_subtitle_extensions() {
        for name in ["movie.srt", "movie.ASS", "x.ssa", "x.vtt", "x.sub", "x.idx", "x.sup"] {
            assert!(is_subtitle_path(Path::new(name)), "{name}");
        }
        for name in ["movie.mp4", "movie.mkv", "srt", "movie.srt.bak", "movie.txt"] {
            assert!(!is_subtitle_path(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn sidecar_matches_stem_and_puts_exact_first() {
        let dir = temp_dir("match");
        for name in [
            "Clip.mp4",
            "clip.zh.ass",
            "clip.srt",
            "clip.en.vtt",
            "other.srt",
            "clipx.srt",
            "clip.sub.txt",
        ] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        let got = sidecar_subtitles(&dir.join("Clip.mp4"));
        let names: Vec<String> = got
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["clip.srt", "clip.en.vtt", "clip.zh.ass"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sidecar_empty_without_siblings() {
        let dir = temp_dir("empty");
        std::fs::write(dir.join("movie.mkv"), b"x").unwrap();
        assert!(sidecar_subtitles(&dir.join("movie.mkv")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
