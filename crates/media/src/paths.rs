//! Guarding the paths that reach ffmpeg.
//!
//! Projects can come from other users or agents through the Hub, so every path they contain is
//! treated as untrusted: it must be a plain local file path (no URL scheme, no leading `-`, no
//! control characters). On top of that every ffmpeg/ffprobe input is passed as a `file:` URL with
//! `-protocol_whitelist file` so neither the path nor a crafted media file (HLS/concat playlists,
//! `subfile:`, `http:` …) can make ffmpeg open anything but local files.

use std::ffi::OsString;
use std::path::Path;

/// Input options placed before every `-i` (and before ffprobe's input).
pub(crate) const INPUT_GUARD: [&str; 2] = ["-protocol_whitelist", "file"];

/// Why a path is not accepted as a plain local file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathProblem {
    Empty,
    /// Starts with `-` (would be read as an option).
    LeadingDash,
    /// Looks like a URL or ffmpeg protocol (`http:`, `concat:`, `subfile,…:`, `pipe:` …).
    Scheme,
    ControlCharacter,
}

/// Checks that `s` is a plain local path. Windows drive letters (`C:\…`, `C:/…`) are allowed,
/// as are UNC paths (`\\server\share`).
pub fn check_local_path(s: &str) -> Result<(), PathProblem> {
    if s.trim().is_empty() {
        return Err(PathProblem::Empty);
    }
    if s.chars().any(|c| c.is_control()) {
        return Err(PathProblem::ControlCharacter);
    }
    if s.starts_with('-') {
        return Err(PathProblem::LeadingDash);
    }
    if let Some(colon) = s.find(':') {
        let head = &s[..colon];
        let is_drive = head.len() == 1
            && head.chars().all(|c| c.is_ascii_alphabetic())
            && matches!(s[colon + 1..].chars().next(), Some('\\' | '/'));
        // Anything before the first ':' that does not contain a separator could be a protocol
        // name (ffmpeg also accepts `proto,options:`).
        let has_separator = head.contains(['/', '\\']);
        if !is_drive && !has_separator {
            return Err(PathProblem::Scheme);
        }
    }
    Ok(())
}

/// The path as an explicit `file:` URL for ffmpeg/ffprobe.
pub(crate) fn file_url(path: &Path) -> OsString {
    let mut s = OsString::from("file:");
    s.push(path.as_os_str());
    s
}

/// Guard options plus `-i file:<path>`.
pub(crate) fn input_args(path: &Path) -> Vec<OsString> {
    let mut v: Vec<OsString> = INPUT_GUARD.iter().map(OsString::from).collect();
    v.push("-i".into());
    v.push(file_url(path));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_plain_paths() {
        for ok in [
            "clip.mp4",
            "./a/b.mov",
            "/home/u/Videos/x:y.mp4",
            r"C:\Users\u\Videos\a.mp4",
            "C:/Users/u/a.mp4",
            r"\\server\share\a.mp4",
            "ordner mit leerzeichen/ä.mp4",
        ] {
            assert_eq!(check_local_path(ok), Ok(()), "{ok}");
        }
    }

    #[test]
    fn rejects_urls_options_and_tricks() {
        use PathProblem::*;
        for (bad, why) in [
            ("", Empty),
            ("   ", Empty),
            ("-i", LeadingDash),
            ("-f lavfi", LeadingDash),
            ("http://evil/x.mp4", Scheme),
            ("concat:a.mp4|b.mp4", Scheme),
            ("subfile,,start,0,end,100,,:secret.txt", Scheme),
            ("file:/etc/passwd", Scheme),
            ("pipe:0", Scheme),
            ("C:relative.mp4", Scheme),
            ("a\nb.mp4", ControlCharacter),
            ("a\0b", ControlCharacter),
        ] {
            assert_eq!(check_local_path(bad), Err(why), "{bad:?}");
        }
    }

    #[test]
    fn builds_file_urls() {
        assert_eq!(file_url(Path::new("-x.mp4")), OsString::from("file:-x.mp4"));
        let args = input_args(Path::new("a.mp4"));
        assert_eq!(args, ["-protocol_whitelist", "file", "-i", "file:a.mp4"]);
    }
}
