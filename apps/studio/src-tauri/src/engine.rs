//! Shared state of the local media engine: the "Medien & lokale KI" settings, app directories, running jobs
//! (cancellation) and the source policy that decides which local files a project may read.
//!
//! Source policy (see `crates/media/README.md`):
//! * `trusted` – projects the user created in this Studio from files they picked themselves.
//! * `restricted` – projects loaded from the Hub (edited by teammates) or created by agents. Every local path
//!   must lie in one of the media folders the user allowed in the settings, in the Fanout cache dir (where Hub
//!   media and assets are downloaded to), or be a file the user picked in a file dialog on this computer.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use fanout_localai::LocalAiConfig;
use fanout_media::paths::{PathProblem, check_local_path};
use fanout_media::{CancellationToken, Ffmpeg, SourcePolicy};
use fanout_transcribe::{CancelToken, Transcriber, WhisperModel};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::error::{AppError, AppResult};

const SETTINGS_FILE: &str = "media-settings.json";
const MAX_PICKED_FILES: usize = 500;
const MAX_SUBTITLE_PRESETS: usize = 100;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
/// Event carrying [`JobProgress`] for every long-running engine job.
pub const PROGRESS_EVENT: &str = "engine-progress";

/// Settings of the section "Medien & lokale KI". Stored as JSON in the app config dir; all fields have
/// defaults so older files keep working.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaSettings {
    /// ffmpeg binary or folder chosen by the user; `None` = downloaded copy or `PATH`.
    pub ffmpeg_path: Option<String>,
    /// Default whisper model id (`base`, `small`, `medium`, `large-v3-turbo`).
    pub whisper_model: String,
    /// Default spoken language (ISO 639-1) or `auto`.
    pub whisper_language: String,
    pub localai: LocalAiConfig,
    /// Folders a project from the Hub or an agent may read local files from.
    pub media_folders: Vec<String>,
    /// Files the user picked in a file dialog (always allowed, newest last).
    pub picked_files: Vec<String>,
    /// Editor defaults per channel id (intro, outro, watermark …), owned by the frontend.
    pub channel_defaults: Map<String, Value>,
    /// Named subtitle styles of the team's brand (`{ id, name, style }`), owned by the frontend.
    pub subtitle_presets: Vec<Value>,
}

impl Default for MediaSettings {
    fn default() -> Self {
        Self {
            ffmpeg_path: None,
            whisper_model: WhisperModel::Small.id().to_owned(),
            whisper_language: "de".into(),
            localai: LocalAiConfig::default(),
            media_folders: Vec::new(),
            picked_files: Vec::new(),
            channel_defaults: Map::new(),
            subtitle_presets: Vec::new(),
        }
    }
}

/// Where a project comes from (decides the [`SourcePolicy`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trust {
    /// Created locally by the user from files they picked.
    Trusted,
    /// From the Hub or an agent (default – the safe choice).
    #[default]
    Restricted,
}

#[derive(Clone, Default)]
pub struct JobHandle {
    pub media: CancellationToken,
    pub whisper: CancelToken,
}

impl JobHandle {
    fn cancel(&self) {
        self.media.cancel();
        self.whisper.cancel();
    }
}

#[derive(Default)]
pub struct EngineState {
    settings: Mutex<Option<MediaSettings>>,
    jobs: Mutex<HashMap<String, JobHandle>>,
    /// Loaded whisper model (loading takes seconds, so it is kept between transcriptions).
    pub transcriber: tokio::sync::Mutex<Option<(PathBuf, Arc<Transcriber>)>>,
    /// Last located ffmpeg; cleared when the settings change or a download finishes.
    ffmpeg: Mutex<Option<Ffmpeg>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Removes the job from the registry when the command finishes (also on error or panic).
pub struct JobGuard<'a> {
    state: &'a EngineState,
    id: String,
    pub handle: JobHandle,
}

impl Drop for JobGuard<'_> {
    fn drop(&mut self) {
        lock(&self.state.jobs).remove(&self.id);
    }
}

impl EngineState {
    /// Registers a cancellable job. An empty id gets a private, uncancellable handle.
    pub fn job(&self, id: &str) -> JobGuard<'_> {
        let handle = JobHandle::default();
        if !id.is_empty() {
            lock(&self.jobs).insert(id.to_owned(), handle.clone());
        }
        JobGuard { state: self, id: id.to_owned(), handle }
    }

    pub fn cancel(&self, id: &str) -> bool {
        match lock(&self.jobs).get(id) {
            Some(job) => {
                job.cancel();
                true
            }
            None => false,
        }
    }

    pub fn settings(&self, app: &AppHandle) -> MediaSettings {
        let mut guard = lock(&self.settings);
        if guard.is_none() {
            *guard = Some(read_settings(app).unwrap_or_default());
        }
        guard.clone().unwrap_or_default()
    }

    fn store_settings(&self, app: &AppHandle, settings: MediaSettings) -> AppResult<MediaSettings> {
        write_settings(app, &settings)?;
        *lock(&self.settings) = Some(settings.clone());
        Ok(settings)
    }

    pub fn cached_ffmpeg(&self) -> Option<Ffmpeg> {
        lock(&self.ffmpeg).clone()
    }

    pub fn set_ffmpeg(&self, ff: Option<Ffmpeg>) {
        *lock(&self.ffmpeg) = ff;
    }
}

// ---------------------------------------------------------------------------------------------------------
// Directories
// ---------------------------------------------------------------------------------------------------------

/// `<app data>`: downloaded ffmpeg lives in `<data>/bin`.
pub fn data_dir(app: &AppHandle) -> AppResult<PathBuf> {
    Ok(app.path().app_data_dir()?)
}

pub fn models_dir(app: &AppHandle) -> AppResult<PathBuf> {
    Ok(data_dir(app)?.join("models"))
}

/// `<app cache>`; Hub media and assets are downloaded into `<cache>/media` (see `hub::cache_media`).
pub fn cache_dir(app: &AppHandle) -> AppResult<PathBuf> {
    Ok(app.path().app_cache_dir()?)
}

/// Sub folder of `<cache>/media` holding files downloaded from the Hub (assets, post media). The only cache folder
/// restricted (untrusted) projects may reference – renders, work files and analysis stay off limits.
pub const HUB_DOWNLOADS: &str = "hub";

/// A sub folder of `<cache>/media` (served by the asset protocol), created on demand.
pub fn media_cache(app: &AppHandle, sub: &str) -> AppResult<PathBuf> {
    let dir = cache_dir(app)?.join("media").join(sub);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn read_settings(app: &AppHandle) -> Option<MediaSettings> {
    let path = app.path().app_config_dir().ok()?.join(SETTINGS_FILE);
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

fn write_settings(app: &AppHandle, settings: &MediaSettings) -> AppResult<()> {
    let dir = app.path().app_config_dir()?;
    std::fs::create_dir_all(&dir)?;
    let raw = serde_json::to_string_pretty(settings).map_err(|e| AppError::new("internal", e.to_string()))?;
    let tmp = dir.join(format!("{SETTINGS_FILE}.tmp"));
    std::fs::write(&tmp, raw)?;
    std::fs::rename(tmp, dir.join(SETTINGS_FILE))?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------------------------------------

/// Checks and normalises settings coming from the UI.
pub fn validate_settings(mut s: MediaSettings) -> AppResult<MediaSettings> {
    s.ffmpeg_path = s.ffmpeg_path.map(|p| p.trim().to_owned()).filter(|p| !p.is_empty());
    if let Some(p) = &s.ffmpeg_path {
        check_local_path(p).map_err(|_| AppError::invalid("Der Pfad zum Video-Werkzeug ist ungültig."))?;
    }
    WhisperModel::from_id(&s.whisper_model).map_err(|_| AppError::invalid("Unbekanntes Sprachmodell."))?;
    let lang = s.whisper_language.trim().to_ascii_lowercase();
    if lang != "auto" && !(lang.len() == 2 && lang.chars().all(|c| c.is_ascii_lowercase())) {
        return Err(AppError::invalid("Ungültige Sprache für die Spracherkennung."));
    }
    s.whisper_language = lang;
    s.localai.base_url = s.localai.base_url.trim().trim_end_matches('/').to_owned();
    fanout_localai::validate_base_url(&s.localai.base_url, s.localai.allow_remote).map_err(|e| AppError::new("invalid_url", e.to_string()))?;
    s.localai.model = s.localai.model.trim().to_owned();

    let mut seen = HashSet::new();
    let mut folders = Vec::new();
    for folder in s.media_folders {
        let folder = folder.trim().to_owned();
        if folder.is_empty() {
            continue;
        }
        check_local_path(&folder).map_err(|_| AppError::invalid(format!("Der Ordner „{folder}“ ist nicht erlaubt.")))?;
        let path = Path::new(&folder);
        if !path.is_absolute() || !path.is_dir() {
            return Err(AppError::invalid(format!("Der Ordner „{folder}“ existiert nicht.")));
        }
        if path.parent().is_none() {
            return Err(AppError::invalid("Ein ganzes Laufwerk kann nicht freigegeben werden – bitte einen Ordner wählen."));
        }
        if seen.insert(folder.to_lowercase()) {
            folders.push(folder);
        }
    }
    s.media_folders = folders;
    s.picked_files.retain(|f| check_local_path(f).is_ok());
    let excess = s.picked_files.len().saturating_sub(MAX_PICKED_FILES);
    s.picked_files.drain(..excess);
    Ok(s)
}

/// Channel defaults are applied to new (trusted) projects automatically, so every local path in them must be a
/// file the user picked on this computer; asset/media ids are fine. This keeps a shared project from planting
/// arbitrary paths into the defaults.
pub fn check_channel_defaults(defaults: &Map<String, Value>, picked: &[String]) -> AppResult<()> {
    fn walk(v: &Value, picked: &[String]) -> bool {
        match v {
            Value::Object(o) => {
                if o.get("kind").and_then(Value::as_str) == Some("path") {
                    let ok = o.get("path").and_then(Value::as_str).is_some_and(|p| check_local_path(p).is_ok() && picked.iter().any(|f| f == p));
                    if !ok {
                        return false;
                    }
                }
                o.values().all(|x| walk(x, picked))
            }
            Value::Array(a) => a.iter().all(|x| walk(x, picked)),
            _ => true,
        }
    }
    if defaults.values().all(|v| walk(v, picked)) {
        Ok(())
    } else {
        Err(AppError::invalid("Standards dürfen nur Dateien aus der Bibliothek oder selbst ausgewählte Dateien enthalten."))
    }
}

fn problem_message(file: &str, problem: PathProblem) -> AppError {
    let name = Path::new(file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| file.to_owned());
    let message = match problem {
        PathProblem::OutsideAllowedRoots => format!(
            "„{name}“ liegt nicht in einem freigegebenen Medienordner. Ordner in den Einstellungen unter „Medien & lokale KI“ freigeben oder die Datei neu auswählen."
        ),
        PathProblem::NotFound => format!("„{name}“ wurde auf diesem Computer nicht gefunden."),
        _ => format!("„{name}“ ist keine erlaubte lokale Datei."),
    };
    AppError::new("unsafe_path", message).with_detail(format!("{file}: {}", problem.code()))
}

/// The source policy for `trust` plus the files the user picked (allowed in every mode).
pub struct PathGate {
    policy: SourcePolicy,
    picked: HashSet<PathBuf>,
}

impl PathGate {
    pub fn new(app: &AppHandle, state: &EngineState, trust: Trust) -> AppResult<PathGate> {
        let settings = state.settings(app);
        let policy = match trust {
            Trust::Trusted => SourcePolicy::trusted(),
            Trust::Restricted => {
                let mut roots: Vec<PathBuf> = settings.media_folders.iter().map(PathBuf::from).collect();
                roots.push(media_cache(app, HUB_DOWNLOADS)?);
                SourcePolicy::restricted(roots)
            }
        };
        let picked = settings.picked_files.iter().filter_map(|f| std::fs::canonicalize(f).ok()).collect();
        Ok(PathGate { policy, picked })
    }

    #[cfg(test)]
    pub(crate) fn from_parts(policy: SourcePolicy, picked: HashSet<PathBuf>) -> PathGate {
        PathGate { policy, picked }
    }

    pub fn check(&self, path: &str) -> AppResult<()> {
        check_local_path(path).map_err(|p| problem_message(path, p))?;
        if self.policy.is_trusted() {
            return Ok(());
        }
        if std::fs::canonicalize(path).is_ok_and(|real| self.picked.contains(&real)) {
            return Ok(());
        }
        self.policy.check(path).map(|_| ()).map_err(|p| problem_message(path, p))
    }

    pub fn check_all<'a>(&self, paths: impl IntoIterator<Item = &'a str>) -> AppResult<()> {
        paths.into_iter().try_for_each(|p| self.check(p))
    }
}

// ---------------------------------------------------------------------------------------------------------
// Progress
// ---------------------------------------------------------------------------------------------------------

#[derive(Clone, Serialize)]
pub struct JobProgress {
    pub job_id: String,
    /// `download | extract | analyse | measure | render | transcribe | decode | load`.
    pub stage: String,
    pub fraction: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
}

/// Throttled emitter for one job (at most every 100 ms, the final 100 % always goes through).
pub struct Reporter {
    app: AppHandle,
    job_id: String,
    last: Mutex<Option<Instant>>,
}

impl Reporter {
    pub fn new(app: &AppHandle, job_id: &str) -> Arc<Reporter> {
        Arc::new(Reporter { app: app.clone(), job_id: job_id.to_owned(), last: Mutex::new(None) })
    }

    pub fn emit(&self, stage: &str, fraction: f64, done: Option<u64>, total: Option<u64>) {
        if self.job_id.is_empty() {
            return;
        }
        let fraction = fraction.clamp(0.0, 1.0);
        {
            let mut last = lock(&self.last);
            if fraction < 1.0 && last.is_some_and(|t| t.elapsed() < PROGRESS_INTERVAL) {
                return;
            }
            *last = Some(Instant::now());
        }
        let _ = self.app.emit(PROGRESS_EVENT, JobProgress { job_id: self.job_id.clone(), stage: stage.to_owned(), fraction, done, total });
    }
}

// ---------------------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------------------

/// Short hex key (cache file names).
pub fn hash_key(parts: &[&[u8]]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p);
    }
    hex::encode(h.finalize())[..24].to_owned()
}

/// Rejects UNC/device paths, URLs and other non-local strings *before* the filesystem is touched: on
/// Windows even a `metadata`/`canonicalize` of `\\host\share\x` opens an SMB connection and can leak
/// NTLM credentials.
pub fn plain_local_path(path: &str) -> AppResult<()> {
    check_local_path(path).map_err(|p| problem_message(path, p))
}

/// Identity of a local file for caches: canonical path, size and modification time.
pub fn file_identity(path: &str) -> AppResult<String> {
    plain_local_path(path)?;
    let meta = std::fs::metadata(path)?;
    let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis());
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path));
    Ok(format!("{}|{}|{}", real.display(), meta.len(), modified))
}

// ---------------------------------------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------------------------------------

#[derive(Serialize)]
pub struct EnginePaths {
    data_dir: String,
    models_dir: String,
    cache_dir: String,
}

#[tauri::command]
pub fn engine_settings(app: AppHandle, state: State<'_, EngineState>) -> MediaSettings {
    state.settings(&app)
}

#[tauri::command]
pub fn engine_save_settings(app: AppHandle, state: State<'_, EngineState>, settings: MediaSettings) -> AppResult<MediaSettings> {
    let mut next = validate_settings(settings)?;
    // The list of picked files is only ever extended by `engine_allow_file`, never by the settings form.
    next.picked_files = state.settings(&app).picked_files;
    check_channel_defaults(&next.channel_defaults, &next.picked_files)?;
    // Subtitle presets may carry a font file: the same rule as for channel defaults.
    next.subtitle_presets.truncate(MAX_SUBTITLE_PRESETS);
    let presets = Map::from_iter([("subtitle_presets".to_owned(), Value::Array(next.subtitle_presets.clone()))]);
    check_channel_defaults(&presets, &next.picked_files)?;
    state.set_ffmpeg(None);
    state.store_settings(&app, next)
}

/// Records a file the user picked in a file dialog for the editor (music, intro, logo …). Picked files may
/// be used by every project, also ones loaded from the Hub, and the webview may display them.
#[tauri::command]
pub fn engine_allow_file(app: AppHandle, state: State<'_, EngineState>, path: String) -> AppResult<()> {
    check_local_path(&path).map_err(|p| problem_message(&path, p))?;
    if !Path::new(&path).is_file() {
        return Err(AppError::invalid("Das ist keine Datei."));
    }
    let mut settings = state.settings(&app);
    settings.picked_files.retain(|f| f != &path);
    settings.picked_files.push(path.clone());
    let excess = settings.picked_files.len().saturating_sub(MAX_PICKED_FILES);
    settings.picked_files.drain(..excess);
    state.store_settings(&app, settings)?;
    app.asset_protocol_scope().allow_file(&path)?;
    Ok(())
}

#[tauri::command]
pub fn engine_paths(app: AppHandle) -> AppResult<EnginePaths> {
    let s = |p: PathBuf| p.to_string_lossy().into_owned();
    Ok(EnginePaths { data_dir: s(data_dir(&app)?), models_dir: s(models_dir(&app)?), cache_dir: s(cache_dir(&app)?) })
}

/// Cancels a running job (render, analysis, download, transcription). Returns false if it already ended.
#[tauri::command]
pub fn engine_cancel(state: State<'_, EngineState>, job_id: String) -> bool {
    state.cancel(&job_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_defaults_and_unknown_fields() {
        let s: MediaSettings = serde_json::from_str(r#"{"whisper_model":"base","something":1}"#).unwrap();
        assert_eq!(s.whisper_model, "base");
        assert_eq!(s.whisper_language, "de");
        assert_eq!(s.localai.base_url, fanout_localai::DEFAULT_BASE_URL);
    }

    #[test]
    fn validates_settings() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_string_lossy().into_owned();
        let s = MediaSettings { media_folders: vec![folder.clone(), folder.clone(), "  ".into()], ..Default::default() };
        let v = validate_settings(s).unwrap();
        assert_eq!(v.media_folders, vec![folder]);

        let bad = MediaSettings { media_folders: vec![dir.path().join("missing").to_string_lossy().into_owned()], ..Default::default() };
        assert!(validate_settings(bad).is_err());
        let unc = MediaSettings { media_folders: vec![r"\\server\share".into()], ..Default::default() };
        assert!(validate_settings(unc).is_err());
        let remote = MediaSettings { localai: LocalAiConfig { base_url: "http://10.1.2.3:11434/v1".into(), ..Default::default() }, ..Default::default() };
        assert!(validate_settings(remote).is_err());
        let model = MediaSettings { whisper_model: "huge".into(), ..Default::default() };
        assert!(validate_settings(model).is_err());
        let lang = MediaSettings { whisper_language: "AUTO".into(), ..Default::default() };
        assert_eq!(validate_settings(lang).unwrap().whisper_language, "auto");
    }

    /// Security regression: raw strings from the webview reached `metadata`/`canonicalize` (SMB/NTLM).
    #[test]
    fn unc_paths_are_refused_before_io() {
        for unc in [r"\\203.0.113.9\share\a.mp4", "//203.0.113.9/share/a.mp4", r"\\?\UNC\h\s\a.mp4"] {
            assert!(plain_local_path(unc).is_err(), "{unc}");
            assert!(file_identity(unc).is_err(), "{unc}");
        }
    }

    #[test]
    fn restricted_gate_allows_roots_and_picked_files() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let inside = root.path().join("a.mp4");
        let outside = other.path().join("b.mp4");
        let picked = other.path().join("c.mp3");
        for f in [&inside, &outside, &picked] {
            std::fs::write(f, b"x").unwrap();
        }
        let gate = PathGate::from_parts(
            SourcePolicy::restricted([root.path().to_path_buf()]),
            [std::fs::canonicalize(&picked).unwrap()].into_iter().collect(),
        );
        assert!(gate.check(&inside.to_string_lossy()).is_ok());
        assert!(gate.check(&picked.to_string_lossy()).is_ok());
        let err = gate.check(&outside.to_string_lossy()).unwrap_err();
        assert_eq!(err.code, "unsafe_path");
        assert!(gate.check("http://example.com/a.mp4").is_err());
        let escape = root.path().join("..").join(other.path().file_name().unwrap()).join("b.mp4");
        assert!(gate.check(&escape.to_string_lossy()).is_err());

        let trusted = PathGate::from_parts(SourcePolicy::trusted(), HashSet::new());
        assert!(trusted.check(&outside.to_string_lossy()).is_ok());
        assert!(trusted.check("-i").is_err());
    }

    #[test]
    fn trust_defaults_to_restricted() {
        assert_eq!(Trust::default(), Trust::Restricted);
        let t: Option<Trust> = serde_json::from_str("null").unwrap();
        assert_eq!(t.unwrap_or_default(), Trust::Restricted);
    }

    #[test]
    fn channel_defaults_only_allow_assets_and_picked_files() {
        let picked = vec![r"C:\Users\u\logo.png".to_string()];
        let ok: Map<String, Value> = serde_json::from_value(serde_json::json!({
            "ch1": { "intro": { "source": { "kind": "asset", "id": "a1" } }, "watermark": { "source": { "kind": "path", "path": r"C:\Users\u\logo.png" } } }
        }))
        .unwrap();
        assert!(check_channel_defaults(&ok, &picked).is_ok());
        let planted: Map<String, Value> = serde_json::from_value(serde_json::json!({
            "ch1": { "outro": { "source": { "kind": "path", "path": r"C:\Users\u\.ssh\id_rsa" } } }
        }))
        .unwrap();
        assert!(check_channel_defaults(&planted, &picked).is_err());
        let unc: Map<String, Value> = serde_json::from_value(serde_json::json!({ "c": { "watermark": { "source": { "kind": "path", "path": r"\\host\share\x.png" } } } })).unwrap();
        assert!(check_channel_defaults(&unc, &[r"\\host\share\x.png".to_string()]).is_err());
    }

    #[test]
    fn hash_keys_are_stable_and_distinct() {
        assert_eq!(hash_key(&[b"a", b"bc"]), hash_key(&[b"a", b"bc"]));
        assert_ne!(hash_key(&[b"ab", b"c"]), hash_key(&[b"a", b"bc"]));
        assert_eq!(hash_key(&[b"x"]).len(), 24);
    }
}
