//! Command line definition (clap). Subcommands and flags are English, help texts German.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(
    name = "fanout",
    version,
    about = "Fanout auf der Kommandozeile: Hub-Befehle, lokale Medien-Werkzeuge und ein MCP-Server für Claude.",
    long_about = "Fanout auf der Kommandozeile.\n\n\
                  Hub: `fanout login <hub>`, dann z. B. `fanout post list`, `fanout calendar`, `fanout run <befehl>`.\n\
                  Lokal (ohne Hub): `fanout media probe <datei>`, `fanout transcribe <datei> --srt`, `fanout synth presets`.\n\
                  Claude: `fanout mcp install-claude-desktop` bzw. `claude mcp add fanout -- fanout mcp`.",
    disable_help_subcommand = true
)]
pub struct Cli {
    /// Vorhandene Ausgabedateien überschreiben (lokale Werkzeuge).
    #[arg(long, global = true)]
    pub force: bool,
    /// Keine Fortschrittsanzeige. (Ohne Kurzform: `-q` ist bei `fanout commands` die Suche.)
    #[arg(long, global = true)]
    pub quiet: bool,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Args, Clone, Copy, Default)]
pub struct Out {
    /// Ausgabe als JSON (für Skripte).
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Mit einem Fanout Hub verbinden (Browser-Anmeldung oder Token einfügen).
    Login(LoginArgs),
    /// Anmeldung aus dem Schlüsselbund entfernen.
    Logout,
    /// Zeigt, mit welchem Hub und Konto die CLI verbunden ist.
    Whoami(Out),
    /// Listet alle Hub-Befehle, die du (bzw. dein Token) nutzen darfst.
    Commands(CommandsArgs),
    /// Führt einen Hub-Befehl aus, z. B. `fanout run post.list --arg status=draft`.
    Run(RunArgs),
    /// Posts: auflisten, anzeigen, anlegen, planen.
    #[command(subcommand)]
    Post(PostCmd),
    /// Kalender: geplante und veröffentlichte Posts im Zeitraum (Standard: diese Woche).
    Calendar(CalendarArgs),
    /// Analytics-Übersicht (Standard: letzte 28 Tage).
    Stats(StatsArgs),
    /// Vorschläge, die auf eine Freigabe warten (Freigeben nur in Studio, Admin oder Mobil).
    Proposals(ProposalsArgs),
    /// Verbundene Kanäle.
    Channels(Out),
    /// Datei in den Hub hochladen (Post-Medien oder Asset-Bibliothek).
    Upload(UploadArgs),
    /// Lokale Medien-Werkzeuge (ffmpeg).
    #[command(subcommand)]
    Media(MediaCmd),
    /// Sprache lokal erkennen (whisper.cpp) und Untertitel schreiben.
    Transcribe(TranscribeArgs),
    /// Schnittvorschläge: Füllwörter und lange Pausen.
    Cuts(CutsArgs),
    /// Texte mit der lokalen KI (Ollama, LM Studio, llama.cpp).
    #[command(subcommand)]
    Ai(AiCmd),
    /// Musik und Soundeffekte erzeugen (lokal, lizenzfrei).
    #[command(subcommand)]
    Synth(SynthCmd),
    /// ffmpeg einrichten.
    #[command(subcommand)]
    Ffmpeg(FfmpegCmd),
    /// Sprachmodelle für die Transkription.
    #[command(subcommand)]
    Models(ModelsCmd),
    /// Einstellungen: freigegebene Ordner, ffmpeg, lokale KI.
    #[command(subcommand)]
    Config(ConfigCmd),
    /// Lokaler MCP-Server für Claude (stdio). Ohne Unterbefehl: Server starten.
    Mcp(McpArgs),
}

#[derive(Debug, Args)]
pub struct LoginArgs {
    /// Adresse des Hubs, z. B. https://fanout.example.de
    pub hub_url: String,
    /// Statt Browser-Anmeldung ein Token einfügen (in Studio unter Einstellungen → Claude verbinden anlegen).
    /// Ohne Wert wird es abgefragt (empfohlen, landet nicht im Verlauf der Shell).
    #[arg(long, num_args = 0..=1, default_missing_value = "")]
    pub token: Option<String>,
    /// Browser nicht automatisch öffnen, nur die Adresse anzeigen.
    #[arg(long)]
    pub no_browser: bool,
}

#[derive(Debug, Args)]
pub struct CommandsArgs {
    /// Nur Befehle, deren Name so beginnt (z. B. post).
    pub filter: Option<String>,
    /// Eingabe-Schema eines Befehls anzeigen.
    #[arg(long)]
    pub schema: bool,
    #[command(flatten)]
    pub out: Out,
}

#[derive(Debug, Args)]
pub struct RunArgs {
    /// Befehlsname (z. B. post.schedule; `_` statt `.` geht auch).
    pub name: String,
    /// Eingabe als JSON-Objekt, z. B. --json '{"id":"…"}'. Mit @datei.json aus einer Datei.
    #[arg(long = "json", value_name = "JSON")]
    pub input: Option<String>,
    /// Einzelne Felder: --arg key=value (mehrfach; Werte werden als JSON gelesen, sonst als Text).
    #[arg(long = "arg", value_name = "KEY=VALUE")]
    pub args: Vec<String>,
    /// Begründung, die bei Vorschlägen angezeigt wird.
    #[arg(long)]
    pub reason: Option<String>,
    /// Ergebnis als JSON ausgeben.
    #[arg(long)]
    pub raw: bool,
}

#[derive(Debug, Subcommand)]
pub enum PostCmd {
    /// Posts auflisten.
    List(PostListArgs),
    /// Einen Post anzeigen.
    Get {
        id: String,
        #[command(flatten)]
        out: Out,
    },
    /// Post-Entwurf anlegen (optional mit Video-Upload).
    Create(PostCreateArgs),
    /// Post planen (Agent-Token: legt einen Vorschlag zur Freigabe an).
    Schedule(PostScheduleArgs),
}

#[derive(Debug, Args)]
pub struct PostListArgs {
    /// draft, in_review, approved, scheduled, publishing, published, partially_failed, failed
    #[arg(long)]
    pub status: Option<String>,
    #[arg(long)]
    pub campaign: Option<String>,
    /// Suche im Titel.
    #[arg(long, short)]
    pub query: Option<String>,
    #[command(flatten)]
    pub out: Out,
}

#[derive(Debug, Args)]
pub struct PostCreateArgs {
    #[arg(long)]
    pub title: String,
    #[arg(long, default_value = "")]
    pub description: String,
    /// Lokales Video, das vorher hochgeladen wird.
    #[arg(long, conflicts_with = "media_id")]
    pub file: Option<PathBuf>,
    /// Schon hochgeladene Mediendatei.
    #[arg(long)]
    pub media_id: Option<String>,
    /// Kanal-ID (mehrfach), siehe `fanout channels`.
    #[arg(long = "channel")]
    pub channels: Vec<String>,
    /// Wunschtermin, z. B. 2026-12-01T17:00 (Ortszeit) oder mit Zeitzone.
    #[arg(long)]
    pub at: Option<String>,
    #[arg(long)]
    pub campaign: Option<String>,
    #[command(flatten)]
    pub out: Out,
}

#[derive(Debug, Args)]
pub struct PostScheduleArgs {
    pub id: String,
    /// Zeitpunkt (Ortszeit oder mit Zeitzone); ohne Angabe: sofort.
    #[arg(long)]
    pub at: Option<String>,
    /// Begründung für die Freigabe.
    #[arg(long)]
    pub reason: Option<String>,
    #[command(flatten)]
    pub out: Out,
}

#[derive(Debug, Args)]
pub struct CalendarArgs {
    /// Beginn (JJJJ-MM-TT, Ortszeit).
    #[arg(long)]
    pub from: Option<String>,
    /// Ende (JJJJ-MM-TT, einschließlich).
    #[arg(long)]
    pub to: Option<String>,
    /// Nächste Woche statt dieser.
    #[arg(long)]
    pub next_week: bool,
    #[command(flatten)]
    pub out: Out,
}

#[derive(Debug, Args)]
pub struct StatsArgs {
    #[arg(long)]
    pub from: Option<String>,
    #[arg(long)]
    pub to: Option<String>,
    #[command(flatten)]
    pub out: Out,
}

#[derive(Debug, Args)]
pub struct ProposalsArgs {
    /// pending, approved, rejected, expired, failed
    #[arg(long, default_value = "pending")]
    pub status: String,
    /// Nur eigene Vorschläge.
    #[arg(long)]
    pub mine: bool,
    #[command(flatten)]
    pub out: Out,
}

#[derive(Debug, Args)]
pub struct UploadArgs {
    pub file: PathBuf,
    /// In die Asset-Bibliothek statt als Post-Medien.
    #[arg(long)]
    pub asset: bool,
    /// Asset-Ordner.
    #[arg(long, requires = "asset")]
    pub folder: Option<String>,
    #[command(flatten)]
    pub out: Out,
}

#[derive(Debug, Subcommand)]
pub enum MediaCmd {
    /// Dauer, Auflösung, Codecs.
    Probe {
        file: String,
        #[command(flatten)]
        out: Out,
    },
    /// Stille, Lautheit, Beats, Szenen, interessante Momente.
    Analyze {
        file: String,
        /// Vollständige Energie-Hüllkurve ausgeben.
        #[arg(long)]
        full: bool,
        #[arg(long)]
        no_scenes: bool,
        #[command(flatten)]
        out: Out,
    },
    /// Tempo und Beats.
    Beats {
        file: String,
        #[command(flatten)]
        out: Out,
    },
    /// Standbilder (JPEG) ziehen.
    Frames {
        file: String,
        /// Zeitpunkte in ms (mehrfach).
        #[arg(long = "at")]
        at: Vec<u64>,
        /// Anzahl gleichmäßig verteilter Bilder, wenn --at fehlt.
        #[arg(long, default_value_t = 6)]
        count: usize,
        #[arg(long, default_value_t = 1280)]
        max_width: u32,
        /// Zielordner (Standard: Cache).
        #[arg(long)]
        out_dir: Option<String>,
    },
    /// Projekt (Schnittliste JSON) rendern.
    Render {
        project: String,
        /// youtube, shorts, reels, tiktok, master, preview
        #[arg(long, default_value = "youtube")]
        preset: String,
        /// Zieldatei (Standard: Cache).
        #[arg(long, short)]
        out: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Video aus Clips: beste Stellen, eigene Musik, Schnitt im Takt (wie „Aus Clips erstellen“ im Studio).
    MakeVideo {
        /// Clips (Videodateien), beliebige Reihenfolge.
        #[arg(required = true)]
        clips: Vec<String>,
        /// tiktok, reels, shorts (Hochformat) oder youtube (quer).
        #[arg(long, default_value = "reels")]
        direction: String,
        /// Wunschlänge in Sekunden (Standard 30, YouTube 60).
        #[arg(long)]
        seconds: Option<f64>,
        /// Musik-Preset (fanout synth presets) oder auto.
        #[arg(long, default_value = "auto")]
        style: String,
        /// Beschreibung; wählt bei auto den Musikstil.
        #[arg(long, default_value = "")]
        prompt: String,
        /// Whoosh-Effekte an den Schnitten.
        #[arg(long)]
        sound_design: bool,
        /// Keine Untertitel aus der Sprache.
        #[arg(long)]
        no_subtitles: bool,
        /// Sprachmodell für die Untertitel (base, small, …; Standard: Einstellung).
        #[arg(long)]
        model: Option<String>,
        /// Gesprochene Sprache (de, en, …, auto). Standard de.
        #[arg(long)]
        language: Option<String>,
        /// Fehlendes Sprachmodell herunterladen.
        #[arg(long)]
        download_model: bool,
        /// Nur das Projekt anlegen, nicht rendern.
        #[arg(long)]
        no_render: bool,
        /// Projektdatei (.json); das Video landet daneben (Standard: Cache).
        #[arg(long, short)]
        out: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Args)]
pub struct TranscribeArgs {
    pub file: String,
    /// base, small, medium, large-v3-turbo
    #[arg(long)]
    pub model: Option<String>,
    /// Sprache (de, en, …, auto). Standard de.
    #[arg(long)]
    pub language: Option<String>,
    #[arg(long)]
    pub srt: bool,
    #[arg(long)]
    pub vtt: bool,
    /// ASS mit Karaoke-Stil (zum Einbrennen).
    #[arg(long)]
    pub ass: bool,
    /// Stil für ASS als JSON (font_family, font_size, karaoke …).
    #[arg(long)]
    pub style: Option<String>,
    /// Zielordner für Untertitel (Standard: neben der Datei).
    #[arg(long)]
    pub out_dir: Option<String>,
    /// Namen und Fachbegriffe für die richtige Schreibweise.
    #[arg(long)]
    pub prompt: Option<String>,
    #[command(flatten)]
    pub out: Out,
}

#[derive(Debug, Args)]
pub struct CutsArgs {
    /// Video/Audio oder Transkript-JSON.
    pub file: String,
    /// Auch weiche Füllwörter (also, halt, quasi …).
    #[arg(long)]
    pub soft: bool,
    #[arg(long)]
    pub model: Option<String>,
    #[command(flatten)]
    pub out: Out,
}

#[derive(Debug, Subcommand)]
pub enum AiCmd {
    /// Caption (und Titel) für eine Plattform.
    Caption {
        /// Video/Audio, Transkript-JSON oder Textdatei.
        file: Option<String>,
        /// youtube, tiktok, instagram
        #[arg(long, default_value = "youtube")]
        platform: String,
        /// Inhalt direkt als Text statt aus einer Datei.
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        topic: Option<String>,
        /// Markenstimme / Tonalität.
        #[arg(long)]
        voice: Option<String>,
        #[arg(long)]
        hashtags: Option<usize>,
        #[command(flatten)]
        out: Out,
    },
    /// YouTube-Kapitel aus einem Transkript.
    Chapters {
        /// Video/Audio oder Transkript-JSON.
        file: String,
        #[command(flatten)]
        out: Out,
    },
    /// Highlights für Shorts aus einem langen Video.
    Highlights {
        file: String,
        #[arg(long, default_value_t = 5)]
        count: usize,
        #[command(flatten)]
        out: Out,
    },
}

#[derive(Debug, Subcommand)]
pub enum SynthCmd {
    /// Musik-Presets auflisten.
    Presets(Out),
    /// Preset als Song-Datei ausgeben (zum Bearbeiten).
    Preset {
        id: String,
        #[arg(long)]
        seconds: Option<f64>,
        #[arg(long)]
        bpm: Option<f32>,
        #[arg(long)]
        key: Option<String>,
        #[arg(long)]
        intensity: Option<f32>,
        #[arg(long)]
        variation: Option<u64>,
        /// Textform statt JSON.
        #[arg(long)]
        text: bool,
        /// Zieldatei (Standard: Ausgabe im Terminal).
        #[arg(long, short)]
        out: Option<PathBuf>,
    },
    /// Song (JSON oder Textform) oder Preset-ID zu WAV rendern.
    Render {
        /// Song-Datei (.json/.song/.txt) oder Preset-ID.
        song: String,
        #[arg(long)]
        seconds: Option<f64>,
        /// Zieldatei (Standard: Cache).
        #[arg(long, short)]
        out: Option<String>,
        /// Zusätzlich eine Datei pro Spur.
        #[arg(long)]
        stems: bool,
        /// 16, 24 oder 32 (float).
        #[arg(long, default_value_t = 24)]
        bits: u8,
        #[arg(long)]
        json: bool,
    },
    /// Soundeffekte zu Schnittmarken (JSON-Liste aus {at_ms, kind}).
    Sfx {
        /// Datei mit Markern oder JSON direkt.
        markers: String,
        #[arg(long)]
        duration_ms: Option<f64>,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        #[arg(long, short)]
        out: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Vollständige Doku des Song-Formats.
    Docs,
}

#[derive(Debug, Subcommand)]
pub enum FfmpegCmd {
    /// Geprüfte ffmpeg-Version in den gemeinsamen Datenordner laden (wie die Studio).
    Install,
    /// Welches ffmpeg verwendet wird.
    Status(Out),
}

#[derive(Debug, Subcommand)]
pub enum ModelsCmd {
    /// Verfügbare und geladene Sprachmodelle.
    List(Out),
    /// Modell laden (base, small, medium, large-v3-turbo).
    Download { id: String },
}

#[derive(Debug, Subcommand)]
pub enum ConfigCmd {
    /// Einstellungen anzeigen.
    Show(Out),
    /// Ordner für Claude/MCP freigeben (lesen und schreiben).
    AllowFolder { path: PathBuf },
    /// Freigabe eines Ordners entfernen.
    DisallowFolder { path: PathBuf },
    /// ffmpeg-Pfad setzen (leer = automatisch).
    Ffmpeg { path: Option<PathBuf> },
    /// Lokale KI einstellen.
    Localai {
        /// z. B. http://127.0.0.1:11434/v1 (Ollama)
        #[arg(long)]
        url: Option<String>,
        #[arg(long)]
        model: Option<String>,
        /// Auch Adressen im LAN erlauben (z. B. GPU-Rechner).
        #[arg(long)]
        allow_remote: Option<bool>,
    },
    /// Standard-Sprachmodell.
    WhisperModel { id: String },
}

#[derive(Debug, Args)]
pub struct McpArgs {
    #[command(subcommand)]
    pub command: Option<McpCmd>,
}

#[derive(Debug, Subcommand)]
pub enum McpCmd {
    /// Trägt den Server in die Konfiguration von Claude Desktop ein (mit Sicherung und Vorschau).
    InstallClaudeDesktop {
        /// Nur zeigen, was sich ändern würde.
        #[arg(long)]
        dry_run: bool,
        /// Ohne Rückfrage schreiben.
        #[arg(long, short)]
        yes: bool,
    },
    /// Befehl für Claude Code anzeigen.
    ClaudeCode,
}
