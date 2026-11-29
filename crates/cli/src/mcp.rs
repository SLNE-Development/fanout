//! `fanout mcp` – a local MCP server over stdio for Claude Desktop and Claude Code.
//!
//! * **Hub tools:** every command of `GET /api/commands` for the logged-in user (same names as the Hub's
//!   own `/mcp`: `post_create`, `proposal_list` …). Only offered with an **agent token** (`fanout login`
//!   creates one), so publishing, approving, scheduling and deleting become proposals a human approves.
//! * **Local tools:** probe, analyse, beats, frames, transcription, cut suggestions, rendering projects,
//!   "make me a video" from clips (`make_video`), uploading files, drafts from local files and music. They
//!   only touch files inside folders the user allowed with `fanout config allow-folder <path>` (plus the Fanout cache dir).
//!
//! The tool descriptions are Claude's documentation – keep them precise.

use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    JsonObject, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::Mutex;

use crate::config;
use crate::error::{Error, Result};
use crate::hub::{CommandInfo, HubClient, Outcome, UploadTarget};
use crate::local::{self, AnalyzeArgs, Ctx, SubtitleFormat, SynthRenderArgs, TranscribeArgs};
use crate::make_video::{self, Direction, MakeVideoArgs};
use crate::session::{self, TokenKind};

/// Extra argument on Hub tools that may need approval (same as the Hub's MCP endpoint).
const NOTE_ARG: &str = "approval_note";
const COMMAND_CACHE: Duration = Duration::from_secs(60);

const INSTRUCTIONS: &str = "Fanout plant und veröffentlicht Videos auf YouTube, TikTok und Instagram; dieser Server läuft lokal \
beim Nutzer. Starte mit fanout_status. Hub-Werkzeuge (post_*, calendar_list, analytics_*, proposal_*) arbeiten im Fanout Hub: \
Freigeben, Planen, Veröffentlichen und Löschen legen nur einen Vorschlag an, den ein Mensch freigibt – gib dafür approval_note an. \
Lokale Werkzeuge (media_*, transcribe, cut_suggestions, render_project, make_video, synth_*, upload_file, create_draft_from_file) lesen und \
schreiben nur in Ordnern, die der Nutzer mit `fanout config allow-folder <ordner>` freigegeben hat, und im Fanout-Cache. \
Ergebnisse ohne Ausgabepfad landen im Cache; die Pfade stehen in der Antwort.";

/// One local tool: name, title, description, input schema, hints.
struct LocalTool {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    schema: Value,
    read_only: bool,
    open_world: bool,
}

fn obj(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

fn path_prop(what: &str) -> Value {
    json!({ "type": "string", "description": format!("{what} – absoluter Pfad in einem freigegebenen Ordner.") })
}

fn output_prop() -> Value {
    json!({ "type": "string", "description": "Optional: Zieldatei in einem freigegebenen Ordner (vorhandene Dateien werden nicht überschrieben). Ohne Angabe: Fanout-Cache." })
}

fn local_tools() -> Vec<LocalTool> {
    vec![
        LocalTool {
            name: "fanout_status",
            title: "Fanout-Status",
            description: "Zeigt, ob eine Verbindung zum Fanout Hub besteht (Nutzer, Token-Art), welche lokalen Ordner freigegeben sind, \
                          wo der Cache liegt, ob ffmpeg und Sprachmodelle vorhanden sind und ob die lokale KI läuft. Zuerst aufrufen, \
                          wenn etwas nicht klappt.",
            schema: obj(json!({}), &[]),
            read_only: true,
            open_world: false,
        },
        LocalTool {
            name: "media_probe",
            title: "Mediendatei prüfen",
            description: "Liest Dauer, Auflösung (angezeigte Größe inkl. Drehung), Bildrate, Codecs und Tonspuren einer lokalen Video-, Audio- oder Bilddatei.",
            schema: obj(json!({ "path": path_prop("Mediendatei") }), &["path"]),
            read_only: true,
            open_world: false,
        },
        LocalTool {
            name: "media_analyze",
            title: "Medien analysieren",
            description: "Analysiert eine lokale Datei: Stille-Abschnitte, Lautheit (LUFS), Beats/Tempo, Szenenwechsel und die \
                          interessantesten Momente (score 0–1, gut für Highlights/Thumbnails). Alle Zeiten in Millisekunden. \
                          Bei langen Videos dauert das einige Sekunden bis Minuten.",
            schema: obj(
                json!({
                    "path": path_prop("Mediendatei"),
                    "scenes": { "type": "boolean", "description": "Szenenwechsel erkennen (Standard true; bei reinem Audio egal)." },
                    "beats": { "type": "boolean", "description": "Beats/Tempo erkennen (Standard true)." },
                    "full": { "type": "boolean", "description": "Vollständige Energie-Hüllkurve mitliefern (groß). Standard false." }
                }),
                &["path"],
            ),
            read_only: true,
            open_world: false,
        },
        LocalTool {
            name: "media_beats",
            title: "Beats erkennen",
            description: "Erkennt Tempo (BPM), Beats, Taktanfänge (downbeats_ms) und Onsets einer Musik- oder Videodatei – für Schnitte im Takt. \
                          confidence < 0.3 heißt: kein klarer Puls.",
            schema: obj(
                json!({ "path": path_prop("Audio- oder Videodatei") }),
                &["path"],
            ),
            read_only: true,
            open_world: false,
        },
        LocalTool {
            name: "media_frames",
            title: "Standbilder ziehen",
            description: "Extrahiert Standbilder (JPEG) aus einem Video und gibt sie als Bilder zurück, damit du den Inhalt sehen kannst \
                          (Thumbnail-Auswahl, Szenen beschreiben, Reframing prüfen). Entweder feste Zeitpunkte (times_ms) oder count \
                          gleichmäßig verteilte Bilder (Standard 6, höchstens 24). Die Dateien liegen danach im Cache.",
            schema: obj(
                json!({
                    "path": path_prop("Video"),
                    "times_ms": { "type": "array", "items": { "type": "integer", "minimum": 0 }, "description": "Zeitpunkte in ms." },
                    "count": { "type": "integer", "minimum": 1, "maximum": 24, "description": "Anzahl gleichmäßig verteilter Bilder, wenn times_ms fehlt." },
                    "max_width": { "type": "integer", "minimum": 64, "maximum": 1920, "description": "Maximale Breite in Pixeln (Standard 512)." }
                }),
                &["path"],
            ),
            read_only: true,
            open_world: false,
        },
        LocalTool {
            name: "transcribe",
            title: "Transkribieren",
            description: "Erkennt Sprache lokal mit whisper.cpp (keine Cloud) und liefert das Transkript mit Wort-Zeitstempeln als JSON-Datei, \
                          den Text und auf Wunsch Untertitel (srt, vtt, ass – ass mit Karaoke-Stil zum Einbrennen). Ergebnisse werden pro Datei \
                          zwischengespeichert. Standardsprache Deutsch (language \"auto\" erkennt sie). Ist das Modell noch nicht geladen, \
                          download_model=true setzen (small ≈ 490 MB, einmalig). Dauert etwa 0,2–1× Videolänge.",
            schema: obj(
                json!({
                    "path": path_prop("Video- oder Audiodatei"),
                    "model": { "type": "string", "enum": ["base", "small", "medium", "large-v3-turbo"], "description": "Standard: small (oder die Einstellung)." },
                    "language": { "type": "string", "description": "ISO-Code (de, en …) oder auto. Standard de." },
                    "formats": { "type": "array", "items": { "type": "string", "enum": ["srt", "vtt", "ass"] }, "description": "Untertiteldateien, die zusätzlich geschrieben werden." },
                    "subtitle_style": { "type": "object", "description": "Stil für ass (font_family, font_size, primary_color \"#RRGGBB\", highlight_color, outline_color, position bottom|center|top, uppercase, karaoke none|karaoke|word_highlight|word_pop …)." },
                    "initial_prompt": { "type": "string", "description": "Namen und Fachbegriffe, damit sie richtig geschrieben werden." },
                    "download_model": { "type": "boolean", "description": "Fehlendes Modell herunterladen (Hugging Face, geprüfte Prüfsumme)." },
                    "output_dir": { "type": "string", "description": "Optional: Ordner (freigegeben) für die Untertiteldateien." }
                }),
                &["path"],
            ),
            read_only: false,
            open_world: false,
        },
        LocalTool {
            name: "cut_suggestions",
            title: "Schnittvorschläge",
            description: "Findet Füllwörter (äh, ähm …; mit soft_fillers auch also/halt/quasi) und lange Pausen und gibt Schnittbereiche \
                          (start_ms/end_ms) zurück. path ist ein Video/Audio (wird transkribiert, siehe transcribe) oder eine \
                          Transkript-JSON aus transcribe. Weiche Füllwörter vor dem Schneiden mit dem Nutzer abstimmen.",
            schema: obj(
                json!({
                    "path": path_prop("Mediendatei oder Transkript-JSON"),
                    "soft_fillers": { "type": "boolean", "description": "Auch weiche Füllwörter (niedrige Sicherheit). Standard false." },
                    "model": { "type": "string", "description": "Whisper-Modell, falls transkribiert werden muss." },
                    "download_model": { "type": "boolean" }
                }),
                &["path"],
            ),
            read_only: true,
            open_world: false,
        },
        LocalTool {
            name: "render_project",
            title: "Projekt rendern",
            description: "Rendert ein Fanout-Projekt (Schnittliste, JSON version 1: canvas, video-Clips mit in_ms/out_ms, overlays, audio mit \
                          duck, subtitles, intro/outro, watermark, audio_fx) mit ffmpeg zu einer fertigen Datei im Plattformformat. \
                          preset: youtube (Leinwandgröße), shorts/reels/tiktok (1080×1920), master (hohe Qualität) oder preview \
                          (klein, schnell). Clip-Quellen müssen {\"kind\":\"path\",\"path\":…} in freigegebenen Ordnern sein. Lautheit wird \
                          auf -14 LUFS normalisiert. Liefert Ausgabepfad, Dauer, Größe und Warnungen.",
            schema: obj(
                json!({
                    "project": { "description": "Projekt als JSON-Objekt oder Pfad zu einer Projektdatei (.json)." },
                    "preset": { "type": "string", "enum": ["youtube", "shorts", "reels", "tiktok", "master", "preview"] },
                    "output": output_prop()
                }),
                &["project", "preset"],
            ),
            read_only: false,
            open_world: false,
        },
        LocalTool {
            name: "make_video",
            title: "Video aus Clips erstellen",
            description: "„Mach mir ein Video“: macht aus mehreren Clips ein fertiges, im Takt geschnittenes Video mit selbst erzeugter, lizenzfreier Musik – wie „Aus Clips erstellen“ im Studio. Schritte: Clips analysieren (Energie, Szenen, Momente) → schärfste, beste Stellen ohne Dopplungen wählen → Musik im gewünschten Stil passend zur Länge erzeugen → Schnitte auf Takte legen (energiereiche Stellen in Drops) → Format (Hochformat: mittiger Ausschnitt; die Gesichtsverfolgung gibt es nur im Studio) → optional Untertitel aus der Sprache (lokales whisper, eingebrannt bei tiktok/reels/shorts) → optional Soundeffekte an den Schnitten → Projekt-JSON und optional fertiges Video. Liefert Projektpfad, Musikpfad, Schnitte, einen Bericht je Schritt und ggf. den Render. Dauert je nach Clips einige Minuten. Danach mit create_draft_from_file als Entwurf anlegen.",
            schema: obj(
                json!({
                    "clips": { "type": "array", "items": { "type": "string" }, "minItems": 1, "description": "Absolute Pfade der Clips (freigegebene Ordner), beliebige Reihenfolge; besser 3–10." },
                    "direction": { "type": "string", "enum": ["tiktok", "reels", "shorts", "youtube"], "description": "Plattform und Format: tiktok/reels/shorts 1080×1920, youtube 1920×1080. Standard reels." },
                    "seconds": { "type": "number", "minimum": 5, "maximum": 300, "description": "Wunschlänge in Sekunden (Standard 30, YouTube 60; Hochformat höchstens 90)." },
                    "style": { "type": "string", "description": "Musik-Preset aus synth_presets (z. B. lofi_chill, house) oder auto (Standard: aus prompt gewählt)." },
                    "prompt": { "type": "string", "description": "Kurze Beschreibung des Videos; steuert den Musikstil bei auto." },
                    "sound_design": { "type": "boolean", "description": "Whoosh-Effekte an den Schnitten (Standard false)." },
                    "subtitles": { "type": "boolean", "description": "Untertitel, wenn jemand spricht (Standard true; braucht das Sprachmodell, siehe transcribe)." },
                    "model": { "type": "string", "description": "Whisper-Modell für die Untertitel." },
                    "language": { "type": "string", "description": "Gesprochene Sprache (Standard de, auto erkennt sie)." },
                    "download_model": { "type": "boolean", "description": "Fehlendes Sprachmodell herunterladen." },
                    "render": { "type": "boolean", "description": "Fertiges Video rendern (Standard true)." },
                    "output": { "type": "string", "description": "Optional: Projektdatei (.json) in einem freigegebenen Ordner; das Video landet daneben. Ohne Angabe: Fanout-Cache." }
                }),
                &["clips"],
            ),
            read_only: false,
            open_world: false,
        },
        LocalTool {
            name: "upload_file",
            title: "Datei in den Hub hochladen",
            description: "Lädt eine lokale Datei in den Fanout Hub: target media (Video, Cover-Bild oder .srt/.vtt-Untertitel für einen Post) \
                          oder asset (Asset-Bibliothek, z. B. Musik, Logos). Liefert die Media- bzw. Asset-ID; die Media-ID kommt als \
                          media_id in post_create/post_update.",
            schema: obj(
                json!({
                    "path": path_prop("Datei"),
                    "target": { "type": "string", "enum": ["media", "asset"], "description": "Standard media." },
                    "folder_id": { "type": "string", "description": "Asset-Ordner (nur bei asset), siehe asset_folders." }
                }),
                &["path"],
            ),
            read_only: false,
            open_world: false,
        },
        LocalTool {
            name: "create_draft_from_file",
            title: "Entwurf aus lokaler Datei",
            description: "Lädt ein lokales Video hoch und legt damit einen Post-Entwurf an (post_create). Kanäle mit channel_ids (siehe \
                          channel_list); Plattform-Optionen je Kanal optional in options_by_channel. scheduled_at ist nur der \
                          Wunschtermin – verbindlich geplant wird erst mit post_schedule (braucht Freigabe).",
            schema: obj(
                json!({
                    "path": path_prop("Video"),
                    "title": { "type": "string", "description": "Titel (höchstens 200 Zeichen)." },
                    "description": { "type": "string", "description": "Beschreibung / Caption." },
                    "campaign": { "type": "string" },
                    "channel_ids": { "type": "array", "items": { "type": "string" } },
                    "options_by_channel": { "type": "object", "description": "channel_id → Plattform-Optionen (YouTube: title, privacy, tags …; TikTok: privacy_level …; Instagram: media_type …)." },
                    "scheduled_at": { "type": "string", "description": "Wunschtermin, ISO 8601 (z. B. 2026-12-01T17:00:00Z)." }
                }),
                &["path", "title"],
            ),
            read_only: false,
            open_world: false,
        },
        LocalTool {
            name: "synth_docs",
            title: "Musik-Doku",
            description: "Die vollständige Anleitung für Fanouts Musik-Engine: Song-Format (JSON und Textform), Patterns, Instrumente, \
                          Automation, Effekte, Presets und Mix-Tipps. Vor dem Schreiben oder Ändern eines Songs lesen.",
            schema: obj(json!({}), &[]),
            read_only: true,
            open_world: false,
        },
        LocalTool {
            name: "synth_presets",
            title: "Musik-Presets",
            description: "Listet die Musik-Presets (Stil, Tempo, Tonart) – Ausgangspunkt für lizenzfreie Hintergrundmusik.",
            schema: obj(json!({}), &[]),
            read_only: true,
            open_world: false,
        },
        LocalTool {
            name: "synth_instantiate_preset",
            title: "Preset als Song",
            description: "Erzeugt aus einem Preset einen bearbeitbaren Song (gleiche Parameter = gleiches Ergebnis). seconds passt die Länge \
                          genau an; variation wählt andere Basslines/Akkorde/Melodien.",
            schema: obj(
                json!({
                    "preset": { "type": "string", "description": "Preset-ID aus synth_presets, z. B. lofi_chill." },
                    "bpm": { "type": "number" },
                    "key": { "type": "string", "description": "Grundton, z. B. A, F#, Eb." },
                    "scale": { "type": "string", "description": "major, minor, dorian, phrygian, pentatonic_minor …" },
                    "seconds": { "type": "number", "description": "Genaue Länge in Sekunden." },
                    "intensity": { "type": "number", "minimum": 0, "maximum": 1 },
                    "variation": { "type": "integer", "minimum": 0 },
                    "format": { "type": "string", "enum": ["json", "text"], "description": "Rückgabe als JSON (Standard) oder Textform." }
                }),
                &["preset"],
            ),
            read_only: true,
            open_world: false,
        },
        LocalTool {
            name: "synth_render",
            title: "Musik rendern",
            description: "Rendert einen Song (JSON-Objekt, Textform oder Pfad zu einer .json/.song-Datei) offline zu einer WAV-Datei \
                          (48 kHz Stereo). Liefert Pfad, Lautheit und das Beat-Raster (beats_ms, bars_ms, sections) für Schnitte im Takt. \
                          seconds passt die Länge an; stems=true schreibt zusätzlich eine Datei pro Spur.",
            schema: obj(
                json!({
                    "song": { "description": "Song als Objekt, Textform (beginnt mit `song …`), Dateipfad oder Preset-ID aus synth_presets (z. B. lofi_chill). Format siehe synth_docs." },
                    "seconds": { "type": "number" },
                    "stems": { "type": "boolean" },
                    "output": output_prop()
                }),
                &["song"],
            ),
            read_only: false,
            open_world: false,
        },
        LocalTool {
            name: "synth_sfx",
            title: "Soundeffekte zu Schnitten",
            description: "Rendert eine Effekt-Spur (WAV) passend zu Schnittmarken: riser und reverse_cymbal enden am Marker, whoosh ist \
                          mittig, impact, downlifter und sub_drop beginnen dort. Als Audiospur ins Projekt legen.",
            schema: obj(
                json!({
                    "markers": { "type": "array", "items": { "type": "object", "properties": {
                        "at_ms": { "type": "number" },
                        "kind": { "type": "string", "enum": ["riser", "downlifter", "impact", "whoosh", "sub_drop", "reverse_cymbal"] },
                        "length_ms": { "type": "number" },
                        "gain_db": { "type": "number" }
                    }, "required": ["at_ms", "kind"] } },
                    "duration_ms": { "type": "number", "description": "Länge der Spur (Standard: bis zum letzten Effekt)." },
                    "seed": { "type": "integer" },
                    "output": output_prop()
                }),
                &["markers"],
            ),
            read_only: false,
            open_world: false,
        },
    ]
}

fn to_tool(t: &LocalTool) -> Tool {
    let schema: JsonObject = t.schema.as_object().cloned().unwrap_or_default();
    let ann = ToolAnnotations::with_title(t.title)
        .read_only(t.read_only)
        .destructive(false)
        .open_world(t.open_world);
    Tool::new(t.name, t.description, Arc::new(schema))
        .with_title(t.title)
        .with_annotations(ann)
}

pub fn tool_name(command: &str) -> String {
    command.replace('.', "_")
}

fn hub_tool(cmd: &CommandInfo) -> Tool {
    let mut schema: JsonObject = cmd.input_schema.as_object().cloned().unwrap_or_default();
    schema.entry("type").or_insert(json!("object"));
    let mut description = format!("{}: {}", cmd.title, cmd.description);
    if cmd.needs_approval() {
        if let Some(Value::Object(props)) = schema.get_mut("properties") {
            props.insert(NOTE_ARG.into(), json!({ "type": "string", "description": "Kurze Begründung für den Menschen, der den Vorschlag freigibt." }));
        }
        description.push_str(if cmd.approval == "always" {
            " Braucht die Freigabe durch einen Menschen: Der Aufruf legt einen Vorschlag an."
        } else {
            " Bei schon freigegebenen oder geplanten Posts braucht das die Freigabe durch einen Menschen (Vorschlag)."
        });
    }
    let title = cmd.title.clone();
    let ann = ToolAnnotations::with_title(title.clone())
        .read_only(cmd.risk == "read")
        .destructive(cmd.risk == "destructive")
        .open_world(cmd.risk == "publish");
    Tool::new(tool_name(&cmd.name), description, Arc::new(schema))
        .with_title(title)
        .with_annotations(ann)
}

fn text(v: &Value) -> ContentBlock {
    ContentBlock::text(serde_json::to_string_pretty(v).unwrap_or_default())
}

fn ok(v: Value) -> CallToolResult {
    CallToolResult::success(vec![text(&v)])
}

fn fail(e: &Error) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(e.full())])
}

// ---- argument helpers ----

fn s<'a>(a: &'a JsonObject, k: &str) -> Option<&'a str> {
    a.get(k)
        .and_then(Value::as_str)
        .filter(|v| !v.trim().is_empty())
}

fn req<'a>(a: &'a JsonObject, k: &str) -> Result<&'a str> {
    s(a, k).ok_or_else(|| Error::invalid(format!("Argument „{k}“ fehlt.")))
}

fn b(a: &JsonObject, k: &str) -> Option<bool> {
    a.get(k).and_then(Value::as_bool)
}

fn n(a: &JsonObject, k: &str) -> Option<f64> {
    a.get(k).and_then(Value::as_f64)
}

pub struct FanoutMcp {
    ctx: Arc<Ctx>,
    hub: Option<Arc<HubClient>>,
    /// Why Hub tools are not offered (not logged in, human token).
    hub_note: Option<String>,
    commands: Mutex<Option<(Instant, Vec<CommandInfo>)>>,
}

impl FanoutMcp {
    /// Reads settings and the stored login. Hub tools only with an agent token.
    pub fn from_environment() -> Result<FanoutMcp> {
        let ctx = Ctx::restricted(config::load()?)?;
        let (hub, note) = match session::load() {
            Ok(Some(s)) if s.kind() == TokenKind::Agent => (Some(Arc::new(HubClient::new(s)?)), None),
            Ok(Some(_)) => (
                None,
                Some("Die gespeicherte Anmeldung ist kein Agent-Token. Für Claude bitte im Terminal `fanout login <hub-adresse>` ausführen (Browser-Anmeldung) oder ein Agent-Token mit `fanout login <hub-adresse> --token` hinterlegen – nur so greift die Freigabe durch einen Menschen.".to_owned()),
            ),
            Ok(None) => (None, Some("Nicht mit einem Fanout Hub verbunden. Im Terminal `fanout login <hub-adresse>` ausführen und den MCP-Server neu starten.".to_owned())),
            Err(e) => (None, Some(e.full())),
        };
        Ok(FanoutMcp::new(ctx, hub, note))
    }

    pub fn new(ctx: Ctx, hub: Option<Arc<HubClient>>, hub_note: Option<String>) -> FanoutMcp {
        FanoutMcp {
            ctx: Arc::new(ctx),
            hub,
            hub_note,
            commands: Mutex::new(None),
        }
    }

    fn hub(&self) -> Result<&HubClient> {
        self.hub.as_deref().ok_or_else(|| {
            Error::new(
                "not_logged_in",
                self.hub_note
                    .clone()
                    .unwrap_or_else(|| "Kein Hub verbunden.".into()),
            )
        })
    }

    async fn hub_commands(&self, refresh: bool) -> Result<Vec<CommandInfo>> {
        let hub = self.hub()?;
        let mut cache = self.commands.lock().await;
        if !refresh
            && let Some((at, list)) = cache.as_ref()
            && at.elapsed() < COMMAND_CACHE
        {
            return Ok(list.clone());
        }
        let list: Vec<CommandInfo> = hub
            .commands()
            .await?
            .into_iter()
            .filter(|c| !c.human_only)
            .collect();
        *cache = Some((Instant::now(), list.clone()));
        Ok(list)
    }

    async fn status(&self) -> Value {
        let mut hub = json!({ "connected": false });
        if let Some(h) = &self.hub {
            let s = h.session();
            hub = json!({ "url": s.hub_url, "token": s.kind().label() });
            match h.me().await {
                Ok(me) => {
                    hub["connected"] = json!(true);
                    hub["user"] = json!({ "name": me["name"], "email": me["email"], "permissions": me["permissions"] });
                }
                Err(e) => hub["error"] = json!(e.full()),
            }
        } else if let Some(n) = &self.hub_note {
            hub["note"] = json!(n);
        }
        let ffmpeg = match self.ctx.ffmpeg().await {
            Ok(f) => json!({ "found": true, "version": f.version.raw, "origin": f.origin }),
            Err(e) => json!({ "found": false, "hint": e.full() }),
        };
        let models = config::models_dir()
            .map(|d| {
                fanout_transcribe::list_models(&d)
                    .into_iter()
                    .filter(|m| m.downloaded)
                    .map(|m| m.info.id)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let ai = match self.ctx.localai() {
            Ok(ai) => match tokio::time::timeout(Duration::from_secs(4), ai.health()).await {
                Ok(Ok(h)) => {
                    json!({ "running": true, "base_url": h.base_url, "model_available": h.model_available, "models": h.models })
                }
                Ok(Err(e)) => json!({ "running": false, "hint": Error::from(e).full() }),
                Err(_) => json!({ "running": false, "hint": "Keine Antwort von der lokalen KI." }),
            },
            Err(e) => json!({ "running": false, "hint": e.full() }),
        };
        json!({
            "hub": hub,
            "allowed_folders": self.ctx.settings.allowed_folders,
            "allow_folder_hint": "Weitere Ordner gibt der Nutzer im Terminal frei: fanout config allow-folder <ordner> (danach MCP-Server neu starten).",
            "cache_dir": config::cache_dir().map(|p| config::display(&p)).ok(),
            "ffmpeg": ffmpeg,
            "whisper_models": models,
            "local_ai": ai,
        })
    }

    async fn call_local(&self, name: &str, a: &JsonObject) -> Option<Result<CallToolResult>> {
        let ctx = &self.ctx;
        let r: Result<CallToolResult> = match name {
            "fanout_status" => Ok(ok(self.status().await)),
            "media_probe" => async { Ok(ok(local::probe(ctx, req(a, "path")?).await?)) }.await,
            "media_analyze" => {
                async {
                    let args = AnalyzeArgs {
                        full: b(a, "full").unwrap_or(false),
                        no_scenes: b(a, "scenes") == Some(false),
                        no_beats: b(a, "beats") == Some(false),
                    };
                    Ok(ok(local::analyze(ctx, req(a, "path")?, args, None).await?))
                }
                .await
            }
            "media_beats" => async { Ok(ok(local::beats(ctx, req(a, "path")?).await?)) }.await,
            "media_frames" => {
                async {
                    let times: Vec<u64> = a.get("times_ms").and_then(Value::as_array).map(|t| t.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
                    let count = a.get("count").and_then(Value::as_u64).unwrap_or(6) as usize;
                    let width = a.get("max_width").and_then(Value::as_u64).unwrap_or(512) as u32;
                    let frames = local::frames(ctx, req(a, "path")?, &times, count, width, None).await?;
                    let listing: Vec<Value> = frames.iter().map(|(p, t, _)| json!({ "at_ms": t, "path": config::display(p) })).collect();
                    let mut content = vec![text(&json!({ "frames": listing }))];
                    for (_, _, bytes) in &frames {
                        content.push(ContentBlock::image(STANDARD.encode(bytes), "image/jpeg"));
                    }
                    Ok(CallToolResult::success(content))
                }
                .await
            }
            "transcribe" => {
                async {
                    let path = req(a, "path")?;
                    let args = TranscribeArgs {
                        model: s(a, "model").map(str::to_owned),
                        language: s(a, "language").map(str::to_owned),
                        download: b(a, "download_model").unwrap_or(false),
                        initial_prompt: s(a, "initial_prompt").map(str::to_owned),
                    };
                    let (t, json_path) = local::transcribe(ctx, path, &args, None).await?;
                    let formats: Vec<SubtitleFormat> = a
                        .get("formats")
                        .and_then(Value::as_array)
                        .map(|f| f.iter().filter_map(Value::as_str).map(SubtitleFormat::parse).collect::<Result<Vec<_>>>())
                        .transpose()?
                        .unwrap_or_default();
                    let style: Option<fanout_transcribe::SubtitleStyle> = a.get("subtitle_style").map(|v| serde_json::from_value(v.clone())).transpose()?;
                    let stem = std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "untertitel".into());
                    let size = if formats.contains(&SubtitleFormat::Ass) { local::subtitle_canvas(ctx, path).await } else { (1080, 1920) };
                    let subs = local::write_subtitles(ctx, &t, &stem, &formats, s(a, "output_dir"), style.as_ref(), size)?;
                    let full = local::plain_text(&t);
                    let shown: String = full.chars().take(6000).collect();
                    Ok(ok(json!({
                        "transcript_path": config::display(&json_path),
                        "language": t.language,
                        "segments": t.segments.len(),
                        "duration_ms": t.segments.last().map(|s| s.end_ms).unwrap_or(0),
                        "subtitles": subs.iter().map(|p| config::display(p)).collect::<Vec<_>>(),
                        "text": shown,
                        "text_truncated": full.chars().count() > 6000,
                        "segments_preview": t.segments.iter().take(80).map(|s| json!({ "start_ms": s.start_ms, "end_ms": s.end_ms, "text": s.text.trim() })).collect::<Vec<_>>(),
                    })))
                }
                .await
            }
            "cut_suggestions" => {
                async {
                    let args = TranscribeArgs { model: s(a, "model").map(str::to_owned), download: b(a, "download_model").unwrap_or(false), ..Default::default() };
                    let (t, _) = local::transcribe(ctx, req(a, "path")?, &args, None).await?;
                    Ok(ok(local::cut_suggestions(&t, b(a, "soft_fillers").unwrap_or(false))?))
                }
                .await
            }
            "render_project" => {
                async {
                    let project = match a.get("project") {
                        Some(Value::String(p)) => p.clone(),
                        Some(v @ Value::Object(_)) => serde_json::to_string(v)?,
                        _ => return Err(Error::invalid("Argument „project“ fehlt.")),
                    };
                    Ok(ok(local::render(ctx, &project, req(a, "preset")?, s(a, "output"), None).await?))
                }
                .await
            }
            "make_video" => {
                async {
                    let clips: Vec<String> = a
                        .get("clips")
                        .and_then(Value::as_array)
                        .map(|c| c.iter().filter_map(Value::as_str).map(str::to_owned).collect())
                        .unwrap_or_default();
                    let args = MakeVideoArgs {
                        clips,
                        style: s(a, "style").unwrap_or("auto").to_owned(),
                        seconds: n(a, "seconds"),
                        direction: Direction::parse(s(a, "direction").unwrap_or("reels"))?,
                        prompt: s(a, "prompt").unwrap_or("").to_owned(),
                        sound_design: b(a, "sound_design").unwrap_or(false),
                        subtitles: b(a, "subtitles").unwrap_or(true),
                        model: s(a, "model").map(str::to_owned),
                        language: s(a, "language").map(str::to_owned),
                        download_model: b(a, "download_model").unwrap_or(false),
                        render: b(a, "render").unwrap_or(true),
                        output: s(a, "output").map(str::to_owned),
                    };
                    Ok(ok(make_video::make_video(ctx, &args, |_, _| {}).await?))
                }
                .await
            }
            "upload_file" => {
                async {
                    let hub = self.hub()?;
                    let path = ctx.input(req(a, "path")?)?;
                    let target = if s(a, "target") == Some("asset") { UploadTarget::Asset } else { UploadTarget::Media };
                    let mut extra = crate::upload::media_query(ctx, &path).await;
                    if let Some(f) = s(a, "folder_id") {
                        extra.push(("folder_id", f.to_owned()));
                    }
                    Ok(ok(hub.upload(&path, target, &extra, |_, _| {}).await?))
                }
                .await
            }
            "create_draft_from_file" => {
                async {
                    let hub = self.hub()?;
                    let path = ctx.input(req(a, "path")?)?;
                    let extra = crate::upload::media_query(ctx, &path).await;
                    let media = hub.upload(&path, UploadTarget::Media, &extra, |_, _| {}).await?;
                    let channels: Vec<String> =
                        a.get("channel_ids").and_then(Value::as_array).map(|c| c.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default();
                    let options = a.get("options_by_channel").cloned().unwrap_or(json!({}));
                    let targets: Vec<Value> = channels.iter().map(|c| json!({ "channel_id": c, "options": options.get(c).cloned().unwrap_or(json!({})) })).collect();
                    let mut input = json!({ "title": req(a, "title")?, "description": s(a, "description").unwrap_or(""), "media_id": media["id"], "targets": targets });
                    if let Some(c) = s(a, "campaign") {
                        input["campaign"] = json!(c);
                    }
                    if let Some(at) = s(a, "scheduled_at") {
                        input["scheduled_at"] = json!(at);
                    }
                    let out = hub.run_command("post.create", input, None).await?;
                    Ok(ok(json!({ "media": media, "post": out })))
                }
                .await
            }
            "synth_docs" => Ok(CallToolResult::success(vec![ContentBlock::text(fanout_synth::DOCS)])),
            "synth_presets" => local::synth_presets().map(ok),
            "synth_instantiate_preset" => (|| {
                let params = fanout_synth::PresetParams {
                    bpm: n(a, "bpm").map(|v| v as f32),
                    key: s(a, "key").map(str::to_owned),
                    scale: a.get("scale").map(|v| serde_json::from_value(v.clone())).transpose()?,
                    seconds: n(a, "seconds"),
                    intensity: n(a, "intensity").map(|v| v as f32),
                    variation: a.get("variation").and_then(Value::as_u64),
                };
                let song = local::synth_instantiate(req(a, "preset")?, &params)?;
                Ok(if s(a, "format") == Some("text") {
                    CallToolResult::success(vec![ContentBlock::text(song.to_text())])
                } else {
                    CallToolResult::success(vec![ContentBlock::text(song.to_json())])
                })
            })(),
            "synth_render" => (|| {
                let song = local::load_song(ctx, a.get("song").ok_or_else(|| Error::invalid("Argument „song“ fehlt."))?)?;
                let args = SynthRenderArgs { seconds: n(a, "seconds"), stems: b(a, "stems").unwrap_or(false), ..Default::default() };
                Ok(ok(local::synth_render(ctx, &song, s(a, "output"), &args, |_| {})?))
            })(),
            "synth_sfx" => (|| {
                let markers: Vec<fanout_synth::SfxMarker> = serde_json::from_value(a.get("markers").cloned().unwrap_or(json!([])))?;
                let seed = a.get("seed").and_then(Value::as_u64).unwrap_or(1);
                Ok(ok(local::synth_sfx(ctx, &markers, n(a, "duration_ms"), seed, s(a, "output"))?))
            })(),
            _ => return None,
        };
        Some(r)
    }

    async fn call_hub(&self, name: &str, mut args: JsonObject) -> Result<CallToolResult> {
        let commands = self.hub_commands(false).await?;
        let cmd = match commands.iter().find(|c| tool_name(&c.name) == name) {
            Some(c) => c.clone(),
            None => self
                .hub_commands(true)
                .await?
                .into_iter()
                .find(|c| tool_name(&c.name) == name)
                .ok_or_else(|| {
                    Error::new("not_found", "Unbekanntes oder nicht erlaubtes Werkzeug.")
                })?,
        };
        let reason = args
            .remove(NOTE_ARG)
            .and_then(|v| v.as_str().map(str::to_owned));
        let outcome = self
            .hub()?
            .run_command(&cmd.name, Value::Object(args), reason.as_deref())
            .await?;
        Ok(match outcome {
            Outcome::Done { result } => ok(result),
            Outcome::Proposed { proposal } => CallToolResult::success(vec![
                ContentBlock::text(format!(
                    "Nicht ausgeführt – braucht eine Freigabe. Vorschlag {} („{}“) wartet auf einen Menschen in Fanout; den Stand liefert proposal_get.",
                    proposal["id"].as_str().unwrap_or("?"),
                    proposal["summary"].as_str().unwrap_or("")
                )),
                text(&proposal),
            ]),
        })
    }
}

impl ServerHandler for FanoutMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(
                Implementation::new("fanout", env!("CARGO_PKG_VERSION"))
                    .with_title("Fanout (lokal)"),
            )
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _ctx: RequestContext<RoleServer>,
    ) -> std::result::Result<ListToolsResult, ErrorData> {
        let mut tools: Vec<Tool> = local_tools().iter().map(to_tool).collect();
        if self.hub.is_some()
            && let Ok(commands) = self.hub_commands(false).await
        {
            let local: Vec<&str> = tools
                .iter()
                .map(|t| t.name.as_ref())
                .map(|n: &str| n)
                .collect::<Vec<_>>();
            let extra: Vec<Tool> = commands
                .iter()
                .filter(|c| !local.contains(&tool_name(&c.name).as_str()))
                .map(hub_tool)
                .collect();
            tools.extend(extra);
        }
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _ctx: RequestContext<RoleServer>,
    ) -> std::result::Result<CallToolResponse, ErrorData> {
        let args = request.arguments.unwrap_or_default();
        let result = match self.call_local(&request.name, &args).await {
            Some(r) => r,
            None => self.call_hub(&request.name, args).await,
        };
        Ok(result.unwrap_or_else(|e| fail(&e)).into())
    }
}

/// Serves MCP on any byte stream pair until the client disconnects.
pub async fn serve<R, W>(server: FanoutMcp, reader: R, writer: W) -> Result<()>
where
    R: AsyncRead + Send + Unpin + 'static,
    W: AsyncWrite + Send + Unpin + 'static,
{
    let running = server
        .serve((reader, writer))
        .await
        .map_err(|e| Error::new("mcp", format!("MCP-Start fehlgeschlagen: {e}")))?;
    running
        .waiting()
        .await
        .map_err(|e| Error::new("mcp", format!("MCP-Server beendet: {e}")))?;
    Ok(())
}

/// `fanout mcp`: stdio transport. Logs go to stderr; stdout carries only protocol messages.
pub async fn serve_stdio() -> Result<()> {
    let server = FanoutMcp::from_environment()?;
    if let Some(note) = &server.hub_note {
        eprintln!("fanout mcp: {note}");
    }
    let (stdin, stdout) = rmcp::transport::io::stdio();
    serve(server, stdin, stdout).await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: the make_video description contained runs of ~27 spaces (string continued over lines
    /// without `\`). Also: every required argument is a declared property.
    #[test]
    fn local_tool_definitions_are_clean() {
        for t in local_tools() {
            assert!(
                !t.description.contains("  "),
                "{}: double spaces in the description",
                t.name
            );
            let props = t.schema["properties"].as_object().expect("properties");
            for r in t.schema["required"].as_array().expect("required") {
                let r = r.as_str().expect("string");
                assert!(
                    props.contains_key(r),
                    "{}: required {r} is not a property",
                    t.name
                );
            }
        }
    }
}
