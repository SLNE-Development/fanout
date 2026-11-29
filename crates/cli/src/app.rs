//! Runs a parsed command line.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde_json::{Map, Value, json};

use crate::cli::*;
use crate::config;
use crate::error::{Error, Result};
use crate::hub::{HubClient, Outcome, UploadTarget};
use crate::local::{self, AnalyzeArgs, Ctx, SubtitleFormat, SynthRenderArgs};
use crate::output::{self, print};
use crate::session::{self, Session, TokenKind};
use crate::upload::{media_query, progress_line};

/// `--force` of this invocation (overwrite existing output files in trusted mode).
static FORCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub async fn run(cli: Cli) -> Result<()> {
    FORCE.store(cli.force, std::sync::atomic::Ordering::Relaxed);
    match cli.command {
        Command::Login(a) => login(a).await,
        Command::Logout => logout(),
        Command::Whoami(out) => whoami(out).await,
        Command::Commands(a) => commands(a).await,
        Command::Run(a) => run_command(a).await,
        Command::Post(p) => post(p).await,
        Command::Calendar(a) => calendar(a).await,
        Command::Stats(a) => stats(a).await,
        Command::Proposals(a) => proposals(a).await,
        Command::Channels(out) => simple("channel.list", json!({}), out).await,
        Command::Upload(a) => upload(a).await,
        Command::Media(m) => media(m).await,
        Command::Transcribe(a) => transcribe(a).await,
        Command::Cuts(a) => cuts(a).await,
        Command::Ai(a) => ai(a).await,
        Command::Synth(s) => synth(s).await,
        Command::Ffmpeg(f) => ffmpeg(f).await,
        Command::Models(m) => models(m).await,
        Command::Config(c) => configure(c),
        Command::Mcp(m) => mcp(m).await,
    }
}

fn trusted() -> Result<Ctx> {
    let mut ctx = Ctx::trusted(config::load()?);
    ctx.force = FORCE.load(std::sync::atomic::Ordering::Relaxed);
    Ok(ctx)
}

fn ask(question: &str) -> Result<String> {
    eprint!("{question}");
    std::io::stderr().flush()?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim().to_owned())
}

fn confirm(question: &str) -> Result<bool> {
    Ok(matches!(
        ask(&format!("{question} [j/N] "))?.to_lowercase().as_str(),
        "j" | "ja" | "y" | "yes"
    ))
}

// ---------------------------------------------------------------------------------------------
// Dates
// ---------------------------------------------------------------------------------------------

/// ISO 8601 with offset, or local `YYYY-MM-DD[ T]HH:MM[:SS]`, or a local date (midnight) → UTC RFC 3339.
pub fn parse_when(s: &str) -> Result<String> {
    let s = s.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Ok(dt
            .with_timezone(&Utc)
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
    }
    for fmt in [
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(s, fmt) {
            return local_to_utc(naive);
        }
    }
    if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return local_to_utc(d.and_hms_opt(0, 0, 0).expect("midnight"));
    }
    Err(Error::invalid(format!(
        "Unbekanntes Datum „{s}“ – z. B. 2026-12-01T17:00 oder 2026-12-01."
    )))
}

fn local_to_utc(naive: NaiveDateTime) -> Result<String> {
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|dt| {
            dt.with_timezone(&Utc)
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        })
        .ok_or_else(|| Error::invalid("Diese Uhrzeit gibt es in der lokalen Zeitzone nicht."))
}

/// Monday 00:00 local of the week containing `today` (+ `weeks`).
pub fn week_start(today: NaiveDate, weeks: i64) -> NaiveDate {
    today - Duration::days(today.weekday().num_days_from_monday() as i64) + Duration::weeks(weeks)
}

// ---------------------------------------------------------------------------------------------
// Login
// ---------------------------------------------------------------------------------------------

async fn login(a: LoginArgs) -> Result<()> {
    let hub_url = session::normalize_hub_url(&a.hub_url)?;
    let session = match a.token {
        Some(t) => {
            let token = if t.trim().is_empty() {
                eprintln!(
                    "Token in Fanout Studio unter Einstellungen → Claude verbinden anlegen (Art: Agent) und hier einfügen."
                );
                ask("Token: ")?
            } else {
                t.trim().to_owned()
            };
            if !token.starts_with("fanout_") {
                return Err(Error::invalid(
                    "Das sieht nicht wie ein Fanout-Token aus (fanout_…).",
                ));
            }
            Session::new(hub_url, token)
        }
        None => crate::oauth::browser_login(&hub_url, !a.no_browser, "Fanout CLI").await?,
    };
    let client = HubClient::new(session.clone())?;
    let me = client.me().await?;
    session::store(&client.session())?;
    eprintln!(
        "Angemeldet bei {} als {} ({}) – {}.",
        session.hub_url,
        me["name"].as_str().unwrap_or("?"),
        me["email"].as_str().unwrap_or("?"),
        session.kind().label()
    );
    if session.kind() != TokenKind::Agent {
        eprintln!(
            "Hinweis: `fanout mcp` bietet Hub-Werkzeuge nur mit einem Agent-Token an (Browser-Anmeldung oder Token-Art „Agent“)."
        );
    }
    Ok(())
}

fn logout() -> Result<()> {
    session::clear()?;
    eprintln!(
        "Abgemeldet. (Das Token selbst widerrufst du in Fanout Studio unter Einstellungen → Claude verbinden.)"
    );
    Ok(())
}

async fn whoami(out: Out) -> Result<()> {
    let client = HubClient::from_stored()?;
    let me = client.me().await?;
    let s = client.session();
    let v = json!({
        "hub": s.hub_url,
        "name": me["name"],
        "email": me["email"],
        "token": s.kind(),
        "token_label": s.kind().label(),
        "permissions": me["permissions"],
        "source": if s.from_env { "Umgebungsvariablen" } else { "Schlüsselbund" },
    });
    print(&v, out.json);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Hub commands
// ---------------------------------------------------------------------------------------------

async fn commands(a: CommandsArgs) -> Result<()> {
    let client = HubClient::from_stored()?;
    let mut list = client.commands().await?;
    if let Some(f) = &a.filter {
        list.retain(|c| {
            c.name.starts_with(f.as_str()) || c.name.replace('.', "_").starts_with(f.as_str())
        });
    }
    if a.out.json || a.schema {
        let v = if a.schema {
            serde_json::to_value(&list)?
        } else {
            json!(list.iter().map(|c| json!({"name": c.name, "title": c.title, "risk": c.risk, "approval": c.approval})).collect::<Vec<_>>())
        };
        output::print_json(&v);
        return Ok(());
    }
    let rows: Vec<Value> = list
        .iter()
        .map(|c| {
            json!({
                "name": c.name,
                "title": c.title,
                "risk": c.risk,
                "freigabe": match c.approval.as_str() { "always" => "ja", "if_post_released" => "wenn freigegeben", _ => "–" },
            })
        })
        .collect();
    let cols: Vec<String> = ["name", "title", "risk", "freigabe"]
        .map(String::from)
        .to_vec();
    print!("{}", output::table(&rows, &cols));
    eprintln!(
        "\nAusführen: fanout run <name> --arg feld=wert  ·  Eingaben: fanout commands <name> --schema"
    );
    Ok(())
}

/// `key=value` pairs → JSON object; values are parsed as JSON when possible.
pub fn parse_kv(args: &[String], base: Option<Value>) -> Result<Value> {
    let mut obj = match base {
        Some(Value::Object(m)) => m,
        Some(_) => return Err(Error::invalid("--json muss ein JSON-Objekt sein.")),
        None => Map::new(),
    };
    for a in args {
        let (k, v) = a
            .split_once('=')
            .ok_or_else(|| Error::invalid(format!("--arg „{a}“: Format key=value.")))?;
        let value =
            serde_json::from_str::<Value>(v).unwrap_or_else(|_| Value::String(v.to_owned()));
        obj.insert(k.trim().to_owned(), value);
    }
    Ok(Value::Object(obj))
}

fn read_json_arg(raw: &str) -> Result<Value> {
    let text = match raw.strip_prefix('@') {
        // Through the local-path checks (no UNC/device paths) before the filesystem is touched.
        Some(path) => std::fs::read_to_string(trusted()?.input(path)?)?,
        None => raw.to_owned(),
    };
    Ok(serde_json::from_str(&text)?)
}

fn print_outcome(o: &Outcome, json: bool) {
    match o {
        Outcome::Done { result } => print(result, json),
        Outcome::Proposed { proposal } => {
            if json {
                output::print_json(&json!({ "status": "proposed", "proposal": proposal }));
            } else {
                println!(
                    "Vorschlag angelegt – wartet auf Freigabe durch einen Menschen in Fanout:\n  {}  {}",
                    proposal["id"].as_str().unwrap_or("?"),
                    proposal["summary"].as_str().unwrap_or("")
                );
            }
        }
    }
}

async fn run_command(a: RunArgs) -> Result<()> {
    let client = HubClient::from_stored()?;
    let catalog = client.commands().await?;
    let cmd = catalog
        .iter()
        .find(|c| c.name == a.name || c.name.replace('.', "_") == a.name)
        .ok_or_else(|| {
            Error::new("not_found", format!("Unbekannter Befehl „{}“.", a.name))
                .with_hint("Alle Befehle: fanout commands")
        })?;
    let base = a.input.as_deref().map(read_json_arg).transpose()?;
    let input = parse_kv(&a.args, base)?;
    let outcome = client
        .run_command(&cmd.name, input, a.reason.as_deref())
        .await?;
    print_outcome(&outcome, a.raw);
    Ok(())
}

async fn simple(name: &str, input: Value, out: Out) -> Result<()> {
    let client = HubClient::from_stored()?;
    let o = client.run_command(name, input, None).await?;
    print_outcome(&o, out.json);
    Ok(())
}

async fn upload_with_progress(
    client: &HubClient,
    path: &Path,
    target: UploadTarget,
    extra: Vec<(&'static str, String)>,
) -> Result<Value> {
    let ctx = trusted()?;
    let checked = ctx.input(&path.to_string_lossy())?;
    let path = checked.as_path();
    let mut q = media_query(&ctx, path).await;
    q.extend(extra);
    let label = format!(
        "Hochladen {}",
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    );
    client
        .upload(path, target, &q, move |s, t| progress_line(&label, s, t))
        .await
}

async fn post(p: PostCmd) -> Result<()> {
    match p {
        PostCmd::List(a) => {
            let mut input = json!({});
            if let Some(s) = a.status {
                input["status"] = json!(s);
            }
            if let Some(c) = a.campaign {
                input["campaign"] = json!(c);
            }
            if let Some(q) = a.query {
                input["q"] = json!(q);
            }
            simple("post.list", input, a.out).await
        }
        PostCmd::Get { id, out } => simple("post.get", json!({ "id": id }), out).await,
        PostCmd::Create(a) => {
            let client = HubClient::from_stored()?;
            let media_id = match (&a.file, &a.media_id) {
                (Some(f), _) => upload_with_progress(&client, f, UploadTarget::Media, Vec::new())
                    .await?["id"]
                    .clone(),
                (None, Some(id)) => json!(id),
                (None, None) => Value::Null,
            };
            let targets: Vec<Value> = a
                .channels
                .iter()
                .map(|c| json!({ "channel_id": c, "options": {} }))
                .collect();
            let mut input =
                json!({ "title": a.title, "description": a.description, "targets": targets });
            if !media_id.is_null() {
                input["media_id"] = media_id;
            }
            if let Some(c) = a.campaign {
                input["campaign"] = json!(c);
            }
            if let Some(at) = a.at {
                input["scheduled_at"] = json!(parse_when(&at)?);
            }
            let o = client.run_command("post.create", input, None).await?;
            print_outcome(&o, a.out.json);
            Ok(())
        }
        PostCmd::Schedule(a) => {
            let client = HubClient::from_stored()?;
            let mut input = json!({ "id": a.id });
            if let Some(at) = a.at {
                input["scheduled_at"] = json!(parse_when(&at)?);
            }
            let o = client
                .run_command("post.schedule", input, a.reason.as_deref())
                .await?;
            print_outcome(&o, a.out.json);
            Ok(())
        }
    }
}

async fn calendar(a: CalendarArgs) -> Result<()> {
    let today = Local::now().date_naive();
    let start = week_start(today, if a.next_week { 1 } else { 0 });
    let from = match &a.from {
        Some(f) => parse_when(f)?,
        None => parse_when(&start.to_string())?,
    };
    let to = match &a.to {
        Some(t) => {
            let d = NaiveDate::parse_from_str(t.trim(), "%Y-%m-%d")
                .map_err(|_| Error::invalid("--to: JJJJ-MM-TT"))?;
            parse_when(&(d + Duration::days(1)).to_string())?
        }
        None => parse_when(&(start + Duration::days(7)).to_string())?,
    };
    simple("calendar.list", json!({ "from": from, "to": to }), a.out).await
}

async fn stats(a: StatsArgs) -> Result<()> {
    let mut input = json!({});
    if let Some(f) = a.from {
        input["from"] = json!(f);
    }
    if let Some(t) = a.to {
        input["to"] = json!(t);
    }
    let client = HubClient::from_stored()?;
    let o = client.run_command("analytics.summary", input, None).await?;
    match (&o, a.out.json) {
        (Outcome::Done { result }, false) => {
            println!("Gesamt");
            print!("{}", output::key_values(&result["totals"]));
            if let Some(rows) = result["by_platform"].as_array() {
                println!("\nNach Plattform");
                print!("{}", output::render(&json!(rows)));
            }
            if let Some(rows) = result["top_posts"].as_array() {
                println!("\nTop-Posts");
                print!("{}", output::render(&json!(rows)));
            }
        }
        _ => print_outcome(&o, a.out.json),
    }
    Ok(())
}

async fn proposals(a: ProposalsArgs) -> Result<()> {
    let mut input = json!({ "status": a.status });
    if a.mine {
        input["mine"] = json!(true);
    }
    simple("proposal.list", input, a.out).await
}

async fn upload(a: UploadArgs) -> Result<()> {
    let client = HubClient::from_stored()?;
    let target = if a.asset {
        UploadTarget::Asset
    } else {
        UploadTarget::Media
    };
    let extra = a.folder.map(|f| vec![("folder_id", f)]).unwrap_or_default();
    let v = upload_with_progress(&client, &a.file, target, extra).await?;
    print(&v, a.out.json);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Local tools
// ---------------------------------------------------------------------------------------------

fn media_progress(label: &'static str) -> fanout_media::ProgressFn {
    Arc::new(move |p: fanout_media::Progress| {
        let pct = (p.fraction * 100.0).round() as u64;
        eprint!("\r{label} {pct:>3} %   ");
        if p.fraction >= 1.0 {
            eprintln!();
        }
    })
}

async fn media(m: MediaCmd) -> Result<()> {
    let ctx = trusted()?;
    match m {
        MediaCmd::Probe { file, out } => print(&local::probe(&ctx, &file).await?, out.json),
        MediaCmd::Analyze {
            file,
            full,
            no_scenes,
            out,
        } => {
            let v = local::analyze(
                &ctx,
                &file,
                AnalyzeArgs {
                    full,
                    no_scenes,
                    no_beats: false,
                },
                Some(media_progress("Analyse")),
            )
            .await?;
            eprintln!();
            if out.json {
                output::print_json(&v);
            } else {
                summarize_analysis(&v);
            }
        }
        MediaCmd::Beats { file, out } => {
            let v = local::beats(&ctx, &file).await?;
            if out.json {
                output::print_json(&v);
            } else {
                println!(
                    "Tempo {:.1} BPM · Sicherheit {:.2} · {} Beats",
                    v["bpm"].as_f64().unwrap_or(0.0),
                    v["confidence"].as_f64().unwrap_or(0.0),
                    v["beats_ms"].as_array().map_or(0, Vec::len)
                );
            }
        }
        MediaCmd::Frames {
            file,
            at,
            count,
            max_width,
            out_dir,
        } => {
            for (p, t, _) in
                local::frames(&ctx, &file, &at, count, max_width, out_dir.as_deref()).await?
            {
                println!("{t:>9} ms  {}", config::display(&p));
            }
        }
        MediaCmd::Render {
            project,
            preset,
            out,
            json,
        } => {
            let v = local::render(
                &ctx,
                &project,
                &preset,
                out.as_deref(),
                Some(media_progress("Rendern")),
            )
            .await?;
            if json {
                output::print_json(&v);
            } else {
                println!("Fertig: {}", v["output"].as_str().unwrap_or("?"));
                for w in v["warnings"].as_array().into_iter().flatten() {
                    println!("Warnung: {}", w.as_str().unwrap_or_default());
                }
            }
        }
        MediaCmd::MakeVideo {
            clips,
            direction,
            seconds,
            style,
            prompt,
            sound_design,
            no_subtitles,
            model,
            language,
            download_model,
            no_render,
            out,
            json,
        } => {
            let args = crate::make_video::MakeVideoArgs {
                clips,
                style,
                seconds,
                direction: crate::make_video::Direction::parse(&direction)?,
                prompt,
                sound_design,
                subtitles: !no_subtitles,
                model,
                language,
                download_model,
                render: !no_render,
                output: out,
            };
            let v = crate::make_video::make_video(&ctx, &args, |_, note| {
                if !json {
                    eprintln!("… {note}");
                }
            })
            .await?;
            if json {
                output::print_json(&v);
            } else {
                for st in v["steps"].as_array().into_iter().flatten() {
                    let mark = if st["state"] == "done" { "✓" } else { "–" };
                    println!(
                        "{mark} {} {}",
                        st["step"].as_str().unwrap_or("?"),
                        st["note"].as_str().unwrap_or_default()
                    );
                }
                println!("Projekt: {}", v["project_path"].as_str().unwrap_or("?"));
                if let Some(o) = v["render"]["output"].as_str() {
                    println!("Video: {o}");
                }
            }
        }
    }
    Ok(())
}

fn summarize_analysis(v: &Value) {
    let info = &v["info"];
    println!("Dauer        {} ms", info["duration_ms"]);
    if let Some(l) = v["loudness"].as_object() {
        println!(
            "Lautheit     {:.1} LUFS (Spitze {:.1} dBTP)",
            l["integrated_lufs"].as_f64().unwrap_or(0.0),
            l["true_peak_dbtp"].as_f64().unwrap_or(0.0)
        );
    }
    if let Some(b) = v["beats"].as_object() {
        println!(
            "Tempo        {:.1} BPM (Sicherheit {:.2})",
            b["bpm"].as_f64().unwrap_or(0.0),
            b["confidence"].as_f64().unwrap_or(0.0)
        );
    }
    println!(
        "Stille       {} Abschnitte",
        v["silences"].as_array().map_or(0, Vec::len)
    );
    println!(
        "Szenen       {} Wechsel",
        v["scenes"].as_array().map_or(0, Vec::len)
    );
    if let Some(m) = v["moments"].as_array().filter(|m| !m.is_empty()) {
        println!("\nInteressante Momente");
        print!("{}", output::render(&json!(m)));
    }
}

fn transcribe_progress() -> Box<dyn FnMut(u8) + Send> {
    Box::new(|pct| {
        eprint!("\rTranskribiere {pct:>3} %   ");
        if pct >= 100 {
            eprintln!();
        }
    })
}

/// Transcribes (downloading the model with progress if needed – the user asked for it).
async fn transcript_for(
    ctx: &Ctx,
    file: &str,
    model: Option<String>,
    language: Option<String>,
    prompt: Option<String>,
) -> Result<(fanout_transcribe::Transcript, PathBuf)> {
    let is_json = file.to_ascii_lowercase().ends_with(".json");
    if !is_json {
        let id = ctx.model_id(model.as_deref());
        local::ensure_model(&id, true, |p| {
            progress_line(&format!("Modell {id}"), p.downloaded, p.total)
        })
        .await?;
    }
    let args = local::TranscribeArgs {
        model,
        language,
        download: false,
        initial_prompt: prompt,
    };
    local::transcribe(ctx, file, &args, Some(transcribe_progress())).await
}

async fn transcribe(a: TranscribeArgs) -> Result<()> {
    let ctx = trusted()?;
    let (t, json_path) = transcript_for(&ctx, &a.file, a.model, a.language, a.prompt).await?;
    let mut formats = Vec::new();
    if a.srt {
        formats.push(SubtitleFormat::Srt);
    }
    if a.vtt {
        formats.push(SubtitleFormat::Vtt);
    }
    if a.ass {
        formats.push(SubtitleFormat::Ass);
    }
    let style: Option<fanout_transcribe::SubtitleStyle> =
        a.style.as_deref().map(serde_json::from_str).transpose()?;
    let src = Path::new(&a.file);
    let out_dir = a.out_dir.clone().or_else(|| {
        src.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_string_lossy().into_owned())
    });
    let stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "untertitel".into());
    let size = if formats.contains(&SubtitleFormat::Ass) {
        local::subtitle_canvas(&ctx, &a.file).await
    } else {
        (1080, 1920)
    };
    let subs = local::write_subtitles(
        &ctx,
        &t,
        &stem,
        &formats,
        out_dir.as_deref(),
        style.as_ref(),
        size,
    )?;
    if a.out.json {
        output::print_json(&json!({
            "transcript_path": config::display(&json_path),
            "subtitles": subs.iter().map(|p| config::display(p)).collect::<Vec<_>>(),
            "transcript": t,
        }));
    } else {
        println!("{}", local::plain_text(&t));
        eprintln!("\nTranskript: {}", config::display(&json_path));
        for s in subs {
            eprintln!("Untertitel: {}", config::display(&s));
        }
    }
    Ok(())
}

fn fmt_ms(ms: u64) -> String {
    format!(
        "{:02}:{:02}.{}",
        ms / 60_000,
        (ms / 1000) % 60,
        (ms % 1000) / 100
    )
}

async fn cuts(a: CutsArgs) -> Result<()> {
    let ctx = trusted()?;
    let (t, _) = transcript_for(&ctx, &a.file, a.model, None, None).await?;
    let v = local::cut_suggestions(&t, a.soft)?;
    if a.out.json {
        output::print_json(&v);
        return Ok(());
    }
    for c in v["cuts"].as_array().into_iter().flatten() {
        let (s, e) = (
            c["start_ms"].as_u64().unwrap_or(0),
            c["end_ms"].as_u64().unwrap_or(0),
        );
        let what = match c["kind"]["kind"].as_str() {
            Some("filler") => format!(
                "Füllwort „{}“ ({})",
                c["kind"]["word"].as_str().unwrap_or(""),
                if c["kind"]["confidence"] == "high" {
                    "sicher"
                } else {
                    "prüfen"
                }
            ),
            Some("pause") => format!("Pause {} ms", c["kind"]["gap_ms"]),
            _ => "?".into(),
        };
        println!("{} – {}  {what}", fmt_ms(s), fmt_ms(e));
    }
    eprintln!(
        "{} Vorschläge, zusammen {:.1} s",
        v["count"],
        v["removable_ms"].as_u64().unwrap_or(0) as f64 / 1000.0
    );
    Ok(())
}

async fn ai(a: AiCmd) -> Result<()> {
    let ctx = trusted()?;
    match a {
        AiCmd::Caption {
            file,
            platform,
            text,
            topic,
            voice,
            hashtags,
            out,
        } => {
            let content = match (text, file) {
                (Some(t), _) => t,
                (None, Some(f))
                    if [".txt", ".md"]
                        .iter()
                        .any(|e| f.to_ascii_lowercase().ends_with(e)) =>
                {
                    std::fs::read_to_string(ctx.input(&f)?)?
                }
                (None, Some(f)) => {
                    local::plain_text(&transcript_for(&ctx, &f, None, None, None).await?.0)
                }
                (None, None) => return Err(Error::invalid("Datei oder --text angeben.")),
            };
            let v = local::ai_caption(&ctx, &platform, content, topic, voice, hashtags).await?;
            if out.json {
                output::print_json(&v);
            } else {
                if let Some(t) = v["title"].as_str() {
                    println!("{t}\n");
                }
                println!("{}", v["full_text"].as_str().unwrap_or_default());
            }
        }
        AiCmd::Chapters { file, out } => {
            let (t, _) = transcript_for(&ctx, &file, None, None, None).await?;
            let v = local::ai_chapters(&ctx, &t).await?;
            if out.json {
                output::print_json(&v);
            } else {
                println!("{}", v["youtube_text"].as_str().unwrap_or_default());
            }
        }
        AiCmd::Highlights { file, count, out } => {
            let (t, _) = transcript_for(&ctx, &file, None, None, None).await?;
            let media =
                (!file.to_ascii_lowercase().ends_with(".json")).then(|| PathBuf::from(&file));
            let v = local::ai_highlights(&ctx, &t, media.as_deref(), count).await?;
            print(&v, out.json);
        }
    }
    Ok(())
}

async fn synth(s: SynthCmd) -> Result<()> {
    let ctx = trusted()?;
    match s {
        SynthCmd::Presets(out) => print(&local::synth_presets()?, out.json),
        SynthCmd::Docs => println!("{}", fanout_synth::DOCS),
        SynthCmd::Preset {
            id,
            seconds,
            bpm,
            key,
            intensity,
            variation,
            text,
            out,
        } => {
            let params = fanout_synth::PresetParams {
                bpm,
                key,
                seconds,
                intensity,
                variation,
                ..Default::default()
            };
            let song = local::synth_instantiate(&id, &params)?;
            let body = if text { song.to_text() } else { song.to_json() };
            match out {
                Some(p) => {
                    let p = ctx.output(Some(&p.to_string_lossy()), "music", "")?;
                    std::fs::write(&p, body)?;
                    eprintln!("Gespeichert: {}", p.display());
                }
                None => println!("{body}"),
            }
        }
        SynthCmd::Render {
            song,
            seconds,
            out,
            stems,
            bits,
            json,
        } => {
            // Preset id first (no filesystem access); anything else is a file and goes through
            // `ctx.input` (path checks) inside `load_song`.
            let parsed = if local::is_preset_id(&song) {
                local::synth_instantiate(
                    song.trim(),
                    &fanout_synth::PresetParams {
                        seconds,
                        ..Default::default()
                    },
                )?
            } else {
                local::load_song(&ctx, &Value::String(song.clone())).map_err(|e| {
                    if e.code == "not_found" {
                        Error::invalid(format!(
                            "„{song}“ ist weder eine Song-Datei noch ein Preset."
                        ))
                        .with_hint("Presets: fanout synth presets")
                    } else {
                        e
                    }
                })?
            };
            let bit_depth = match bits {
                16 => fanout_synth::BitDepth::Pcm16,
                32 => fanout_synth::BitDepth::Float32,
                _ => fanout_synth::BitDepth::Pcm24,
            };
            let args = SynthRenderArgs {
                seconds,
                stems,
                bit_depth,
            };
            let v = local::synth_render(&ctx, &parsed, out.as_deref(), &args, |p| {
                eprint!("\rRendern {:>3} %   ", (p * 100.0).round() as u32);
            })?;
            eprintln!();
            if json {
                output::print_json(&v);
            } else {
                println!("Fertig: {}", v["path"].as_str().unwrap_or("?"));
                println!(
                    "{:.1} s · {:.1} LUFS · {} BPM · {} Takte",
                    v["duration_ms"].as_f64().unwrap_or(0.0) / 1000.0,
                    v["lufs"].as_f64().unwrap_or(0.0),
                    v["grid"]["bpm"]
                        .as_f64()
                        .map(|b| format!("{b:.1}"))
                        .unwrap_or_default(),
                    v["grid"]["bars_ms"].as_array().map_or(0, Vec::len)
                );
            }
        }
        SynthCmd::Sfx {
            markers,
            duration_ms,
            seed,
            out,
            json,
        } => {
            // Inline JSON list, else a file read through the path checks of `ctx.input`.
            let raw = local::inline_or_file(&ctx, &markers)?;
            let list: Vec<fanout_synth::SfxMarker> = serde_json::from_str(&raw)?;
            let v = local::synth_sfx(&ctx, &list, duration_ms, seed, out.as_deref())?;
            if json {
                output::print_json(&v);
            } else {
                println!("Fertig: {}", v["path"].as_str().unwrap_or("?"));
            }
        }
    }
    Ok(())
}

async fn ffmpeg(f: FfmpegCmd) -> Result<()> {
    let settings = config::load()?;
    match f {
        FfmpegCmd::Install => {
            let data = config::data_dir()?;
            fanout_media::ffmpeg::download_ffmpeg(
                &data,
                Some(media_progress("ffmpeg laden")),
                None,
            )
            .await?;
            eprintln!();
            let ff = config::ffmpeg(&settings).await?;
            println!("ffmpeg {} bereit: {}", ff.version.raw, ff.ffmpeg.display());
        }
        FfmpegCmd::Status(out) => match config::ffmpeg(&settings).await {
            Ok(ff) => print(
                &json!({ "ffmpeg": ff.ffmpeg, "ffprobe": ff.ffprobe, "version": ff.version.raw, "origin": ff.origin }),
                out.json,
            ),
            Err(e) => return Err(e),
        },
    }
    Ok(())
}

async fn models(m: ModelsCmd) -> Result<()> {
    let dir = config::models_dir()?;
    match m {
        ModelsCmd::List(out) => {
            let list = fanout_transcribe::list_models(&dir);
            if out.json {
                output::print_json(&serde_json::to_value(&list)?);
            } else {
                let rows: Vec<Value> = list
                    .iter()
                    .map(|s| json!({ "id": s.info.id, "name": s.info.label, "size": format!("{} MB", s.info.size_bytes / 1_000_000), "geladen": s.downloaded }))
                    .collect();
                print!(
                    "{}",
                    output::table(&rows, &["id", "name", "size", "geladen"].map(String::from))
                );
                eprintln!("Ordner: {}", dir.display());
            }
        }
        ModelsCmd::Download { id } => {
            let p = local::ensure_model(&id, true, move |p| {
                progress_line("Laden", p.downloaded, p.total)
            })
            .await?;
            println!("Bereit: {}", p.display());
        }
    }
    Ok(())
}

fn configure(c: ConfigCmd) -> Result<()> {
    let mut s = config::load()?;
    match c {
        ConfigCmd::Show(out) => {
            let mut v = serde_json::to_value(&s)?;
            v["settings_file"] = json!(config::settings_path()?.display().to_string());
            v["data_dir"] = json!(config::data_dir()?.display().to_string());
            v["cache_dir"] = json!(config::cache_dir()?.display().to_string());
            v["localai_effective"] = serde_json::to_value(config::localai(&s))?;
            print(&v, out.json);
            return Ok(());
        }
        ConfigCmd::AllowFolder { path } => {
            if s.allow_folder(&path)
                .map_err(|e| Error::invalid(format!("Ordner {}: {e}", path.display())))?
            {
                eprintln!(
                    "Freigegeben: {} – Claude darf dort Dateien lesen und neue schreiben. MCP-Server neu starten (Claude neu öffnen).",
                    path.display()
                );
            } else {
                eprintln!("War schon freigegeben.");
            }
        }
        ConfigCmd::DisallowFolder { path } => {
            if !s.disallow_folder(&path) {
                eprintln!("Dieser Ordner war nicht freigegeben.");
                return Ok(());
            }
            eprintln!("Freigabe entfernt.");
        }
        ConfigCmd::Ffmpeg { path } => s.ffmpeg_path = path,
        ConfigCmd::Localai {
            url,
            model,
            allow_remote,
        } => {
            let mut cfg = config::localai(&s);
            if let Some(u) = url {
                fanout_localai::validate_base_url(&u, allow_remote.unwrap_or(cfg.allow_remote))?;
                cfg.base_url = u;
            }
            if let Some(m) = model {
                cfg.model = m;
            }
            if let Some(r) = allow_remote {
                cfg.allow_remote = r;
            }
            s.localai = Some(serde_json::to_value(cfg)?);
        }
        ConfigCmd::WhisperModel { id } => {
            fanout_transcribe::WhisperModel::from_id(&id)
                .map_err(|_| Error::invalid("base, small, medium oder large-v3-turbo"))?;
            s.whisper_model = Some(id);
        }
    }
    config::save(&s)?;
    Ok(())
}

async fn mcp(m: McpArgs) -> Result<()> {
    match m.command {
        None => crate::mcp::serve_stdio().await,
        Some(McpCmd::ClaudeCode) => {
            let exe = std::env::current_exe().ok();
            println!(
                "{}",
                fanout_connect::claude_desktop::claude_code_command(exe.as_deref())
            );
            Ok(())
        }
        Some(McpCmd::InstallClaudeDesktop { dry_run, yes }) => {
            let exe = std::env::current_exe()?;
            let exe = fanout_connect::settings::strip_verbatim(exe);
            let entry = fanout_connect::ServerEntry::for_cli(&exe);
            let preview = fanout_connect::claude_desktop::install(&entry, true)?;
            println!(
                "Claude-Desktop-Konfiguration: {}",
                preview.config_path.display()
            );
            if !preview.changed {
                println!("Fanout ist schon eingetragen – nichts zu tun.");
                return Ok(());
            }
            println!("\n{}", preview.diff);
            if dry_run {
                return Ok(());
            }
            if !yes && !confirm("Änderung übernehmen?")? {
                println!("Nichts geändert.");
                return Ok(());
            }
            let report = fanout_connect::claude_desktop::install(&entry, false)?;
            if let Some(b) = &report.backup_path {
                println!("Sicherung: {}", b.display());
            }
            println!(
                "Eingetragen. Claude Desktop neu starten, dann erscheint „fanout“ bei den Werkzeugen."
            );
            println!(
                "Für Claude Code: {}",
                fanout_connect::claude_desktop::claude_code_command(Some(&exe))
            );
            let s = config::load()?;
            if s.allowed_folders.is_empty() {
                println!(
                    "Tipp: Noch kein Ordner freigegeben – z. B. `fanout config allow-folder ~/Videos`."
                );
            }
            if session::load()?.is_none() {
                println!("Tipp: Für Hub-Werkzeuge zuerst `fanout login <hub-adresse>`.");
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kv_args_parse_json_or_text() {
        let v = parse_kv(
            &[
                "id=abc".into(),
                "n=3".into(),
                "flag=true".into(),
                "tags=[\"a\"]".into(),
            ],
            None,
        )
        .unwrap();
        assert_eq!(
            v,
            json!({ "id": "abc", "n": 3, "flag": true, "tags": ["a"] })
        );
        let v = parse_kv(&["x=1".into()], Some(json!({ "y": 2 }))).unwrap();
        assert_eq!(v, json!({ "x": 1, "y": 2 }));
        assert!(parse_kv(&["nope".into()], None).is_err());
    }

    #[test]
    fn dates() {
        assert_eq!(
            parse_when("2026-12-01T17:00:00+01:00").unwrap(),
            "2026-12-01T16:00:00Z"
        );
        assert!(parse_when("2026-12-01 17:00").unwrap().ends_with('Z'));
        assert!(parse_when("2026-12-01").is_ok());
        assert!(parse_when("morgen").is_err());
        let thu = NaiveDate::from_ymd_opt(2026, 11, 26).unwrap();
        assert_eq!(
            week_start(thu, 0),
            NaiveDate::from_ymd_opt(2026, 11, 23).unwrap()
        );
        assert_eq!(
            week_start(thu, 1),
            NaiveDate::from_ymd_opt(2026, 11, 30).unwrap()
        );
    }
}
