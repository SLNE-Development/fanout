//! Guarding the paths that reach ffmpeg.
//!
//! Projects can come from other users or agents through the Hub, so every path they contain is
//! treated as untrusted: it must be a plain local file path (no URL scheme, no leading `-`, no
//! control characters, no UNC share or device path). On top of that every ffmpeg/ffprobe input is
//! passed as a `file:` URL with `-protocol_whitelist file` so neither the path nor a crafted media
//! file (HLS/concat playlists, `subfile:`, `http:` …) can make ffmpeg open anything but local files.
//! A [`SourcePolicy`] can further confine paths to allowed root folders.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Input options placed before every `-i` (and before ffprobe's input).
pub(crate) const INPUT_GUARD: [&str; 2] = ["-protocol_whitelist", "file"];

/// Why a path is not accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathProblem {
    Empty,
    /// Starts with `-` (would be read as an option).
    LeadingDash,
    /// Looks like a URL or ffmpeg protocol (`http:`, `concat:`, `subfile,…:`, `pipe:` …).
    Scheme,
    ControlCharacter,
    /// UNC share or device namespace (`\\server\share`, `//server`, `\\?\`, `\\.\`, `\??\`):
    /// opening it on Windows can leak NTLM credentials or reach other hosts.
    NetworkOrDevice,
    /// Outside every allowed root of the active [`SourcePolicy`] (after resolving `..`/symlinks).
    OutsideAllowedRoots,
    /// Could not be resolved (missing file) while a [`SourcePolicy`] with roots is active.
    NotFound,
}

impl PathProblem {
    /// Stable snake_case code (used as `reason` of `unsafe_path` validation errors).
    pub fn code(&self) -> &'static str {
        match self {
            PathProblem::Empty => "empty",
            PathProblem::LeadingDash => "leading_dash",
            PathProblem::Scheme => "scheme",
            PathProblem::ControlCharacter => "control_character",
            PathProblem::NetworkOrDevice => "network_or_device",
            PathProblem::OutsideAllowedRoots => "outside_allowed_roots",
            PathProblem::NotFound => "not_found",
        }
    }
}

fn is_sep(c: char) -> bool {
    c == '/' || c == '\\'
}

/// Checks that `s` is a plain local path. Windows drive letters (`C:\…`, `C:/…`) are allowed;
/// UNC shares and device paths are not.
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
    let mut chars = s.chars();
    let (c0, c1) = (chars.next(), chars.next());
    // `\\server`, `//server`, `\\?\`, `\\.\` and mixed `\/` forms; `\??\` NT object paths.
    let double_sep = matches!((c0, c1), (Some(a), Some(b)) if is_sep(a) && is_sep(b));
    let nt_object = c0.is_some_and(is_sep) && s[1..].starts_with("??");
    if double_sep || nt_object {
        return Err(PathProblem::NetworkOrDevice);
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

/// Where project paths may point.
///
/// - **Trusted** (`allowed_roots` empty): projects the local user opened themselves. Paths only
///   have to pass [`check_local_path`].
/// - **Restricted** (roots given): projects from the Hub (`posts.project`) or created by an agent
///   (MCP/CLI). Every path must also resolve (canonicalised: `..` and symlinks resolved) to an
///   existing file inside one of the roots, e.g. the user's chosen media folders and the Fanout
///   cache dir that asset/media ids are downloaded into.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourcePolicy {
    pub allowed_roots: Vec<PathBuf>,
}

impl SourcePolicy {
    /// Local, trusted mode.
    pub fn trusted() -> SourcePolicy {
        SourcePolicy::default()
    }

    /// Only files below `roots` are allowed.
    pub fn restricted(roots: impl IntoIterator<Item = PathBuf>) -> SourcePolicy {
        SourcePolicy {
            allowed_roots: roots.into_iter().collect(),
        }
    }

    pub fn is_trusted(&self) -> bool {
        self.allowed_roots.is_empty()
    }

    /// Validates one path under this policy. Returns the canonical path in restricted mode.
    pub fn check(&self, path: &str) -> Result<Option<PathBuf>, PathProblem> {
        check_local_path(path)?;
        if self.is_trusted() {
            return Ok(None);
        }
        let real = std::fs::canonicalize(path).map_err(|_| PathProblem::NotFound)?;
        let inside = self.allowed_roots.iter().any(|root| {
            std::fs::canonicalize(root).is_ok_and(|root| real != root && real.starts_with(&root))
        });
        if inside {
            Ok(Some(real))
        } else {
            Err(PathProblem::OutsideAllowedRoots)
        }
    }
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
            r"\Users\u\a.mp4",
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
            (r"\\server\share\a.mp4", NetworkOrDevice),
            ("//server/share/a.mp4", NetworkOrDevice),
            (r"\/server\a.mp4", NetworkOrDevice),
            (r"/\server\a.mp4", NetworkOrDevice),
            (r"\\?\C:\a.mp4", NetworkOrDevice),
            (r"\\?\UNC\server\share\a.mp4", NetworkOrDevice),
            (r"\\.\pipe\x", NetworkOrDevice),
            (r"\??\C:\a.mp4", NetworkOrDevice),
        ] {
            assert_eq!(check_local_path(bad), Err(why), "{bad:?}");
        }
    }

    #[test]
    fn policy_roots() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("media");
        let other = dir.path().join("other");
        std::fs::create_dir_all(media.join("sub")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let inside = media.join("sub").join("a.mp4");
        let outside = other.join("b.mp4");
        std::fs::write(&inside, b"x").unwrap();
        std::fs::write(&outside, b"x").unwrap();
        let s = |p: &Path| p.to_string_lossy().into_owned();

        let trusted = SourcePolicy::trusted();
        assert_eq!(trusted.check(&s(&outside)), Ok(None));
        assert_eq!(trusted.check("missing.mp4"), Ok(None));
        assert_eq!(trusted.check("http://x/y"), Err(PathProblem::Scheme));

        let policy = SourcePolicy::restricted([media.clone()]);
        assert!(policy.check(&s(&inside)).unwrap().is_some());
        assert_eq!(
            policy.check(&s(&outside)),
            Err(PathProblem::OutsideAllowedRoots)
        );
        // `..` escapes are resolved before the comparison.
        let escape = media
            .join("sub")
            .join("..")
            .join("..")
            .join("other")
            .join("b.mp4");
        assert_eq!(
            policy.check(&s(&escape)),
            Err(PathProblem::OutsideAllowedRoots)
        );
        // The root itself is not a file inside the root.
        assert_eq!(
            policy.check(&s(&media)),
            Err(PathProblem::OutsideAllowedRoots)
        );
        assert_eq!(
            policy.check(&s(&media.join("nope.mp4"))),
            Err(PathProblem::NotFound)
        );
        assert_eq!(
            policy.check(r"\\server\share\a.mp4"),
            Err(PathProblem::NetworkOrDevice)
        );
        #[cfg(unix)]
        {
            let link = media.join("link.mp4");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            assert_eq!(
                policy.check(&s(&link)),
                Err(PathProblem::OutsideAllowedRoots)
            );
        }
    }

    #[test]
    fn builds_file_urls() {
        assert_eq!(file_url(Path::new("-x.mp4")), OsString::from("file:-x.mp4"));
        let args = input_args(Path::new("a.mp4"));
        assert_eq!(args, ["-protocol_whitelist", "file", "-i", "file:a.mp4"]);
    }
}
