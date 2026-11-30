# Fanout

Fanout veröffentlicht Videos geplant und gesammelt auf **YouTube**, **TikTok** und **Instagram**.
Ein Team bereitet Posts in einer Desktop-App vor, ein zentraler Server lädt sie zum geplanten Zeitpunkt
auf alle verbundenen Kanäle hoch.

- **Hub** – Rust/Axum-Server (`hub/`, Binary `fanout-hub`). Hält Benutzer, Rollen, Kanäle (OAuth-Tokens
  verschlüsselt), Posts, Medien und Assets, führt den Scheduler aus und spricht mit den Plattform-APIs.
  Liefert außerdem die Admin-Oberfläche aus.
- **Studio** – Desktop-App (Tauri, `apps/studio`) für die Redaktion: Medien hochladen, Posts verfassen,
  planen, freigeben, Kalender, Bibliothek, Analytics. Spricht per Bearer-Token mit dem Hub.
  Nicht Teil des Server-Deployments.
- **Admin** – Web-SPA (Vite/React, `apps/admin`) für Benutzer, Gruppen, Rollen, Kanalverbindungen und
  Systemstatus. Wird gebaut und vom Hub unter `/` ausgeliefert (`ADMIN_DIR`).
- **Mobil** – installierbare Web-App (PWA, `apps/mobile`) für unterwegs: Freigabe-Queue (Posts und
  Agenten-Vorschläge), Videos ansehen, freigeben/zurückweisen, Kommentare mit Zeitpunkt, Entwürfe und
  Wochenplan. Wird gebaut und vom Hub unter `/m` ausgeliefert (`MOBILE_DIR`, im Image `/app/mobile`).

- **CLI** – `fanout` (`crates/cli`, liegt dem Studio-Installer bei): Hub-Befehle im Terminal, lokale
  Medienwerkzeuge und `fanout mcp`, ein lokaler MCP-Server für Claude Desktop und Claude Code.

## Was Fanout kann

- **Planen & freigeben:** Kalender mit Feiertagen, Anlässen und Serien-Slots, beste Posting-Zeit aus
  eigenen Zahlen, Timecode-Kommentare, Freigabe am Handy, erster Kommentar automatisch,
  Discord-/Slack-Benachrichtigungen.
- **Formate:** Videos, Instagram-Bildposts und Karussells, TikTok-Fotokarussells, YouTube-Community-Posts
  (werden zum Termin als Aufgabe „von Hand posten“ angelegt, weil YouTube dafür keine offene API hat).
- **Schnitt im Studio:** Timeline (trimmen, teilen, zusammenfügen), Intro/Outro/Wasserzeichen,
  Musik mit Auto-Ducking, Lautheit auf −14 LUFS, Safe-Zones, eigenes Rendering je Plattform,
  Auto-Reframe 16:9 → 9:16, Zoom- und Jump-Cut-Effekte, B-Roll-Vorschläge.
- **Untertitel:** automatisch per Whisper, Stil-Vorlagen mit Karaoke-Effekt, eingebrannt für Shorts/Reels/
  TikTok oder als YouTube-Untertitelspur; Pausen und Füllwörter als Schnittvorschläge.
- **Musik:** eingebaute Synth-Engine mit Stil-Presets (Techno, House, Lo-Fi, …), Schnitt im Takt,
  Soundeffekte an Schnitten und „Aus Clips erstellen“ (Clips → Musik → fertiger Entwurf).
- **Texte & Bilder:** Caption-Vorschläge je Plattform, Hashtag-Empfehlungen aus eigenen Daten,
  Thumbnail-Generator, Titel-/Thumbnail-A/B-Tests (Rotation), Long → Shorts.
- **Community & Analytics:** Kommentar-Inbox (YouTube, Instagram) mit Stimmung, Trend-Radar und Ideen,
  Plattformvergleich je Video, Abbruchstellen mit Bild.
- **Claude & Agenten:** Command-Registry als gemeinsame Grundlage für Oberfläche, CLI und MCP, MCP-Server im
  Hub (`https://<hub>/mcp`, OAuth), lokaler MCP-Server, Claude-Skill (`skills/fanout`). Alles, was ein Agent
  veröffentlichen, löschen oder ändern will, landet als Vorschlag in der Freigabe.

**Nur lokale KI:** Fanout schickt nichts an KI-Anbieter. Transkription läuft mit whisper.cpp auf dem eigenen
Rechner, Texte über einen lokalen Server wie [Ollama](https://ollama.com) (Studio → Einstellungen →
„Medien & lokale KI“), Gesichtserkennung im Studio selbst. ffmpeg und die Whisper-Modelle lädt das Studio
beim ersten Gebrauch herunter (feste Versionen, Prüfsumme wird kontrolliert).

**Plattform-Einstellungen für die neuen Funktionen** (Details in [`docs/api.md`](docs/api.md), „Plattform-Setup“):
Meta-App: Berechtigung `instagram_manage_comments` freischalten und Instagram-Kanal neu verbinden (für Inbox
und ersten Kommentar). TikTok: Domain von `PUBLIC_BASE_URL` bzw. den Pfad `/public/media/` verifizieren (für
Fotoposts). YouTube: nichts Neues; eigene Thumbnails brauchen einen verifizierten Kanal.

## Architektur in Kürze

```
 Studio (Desktop) ──┐                       ┌──> YouTube Data API
                    ├── HTTPS ──> Hub ──────┼──> TikTok Content Posting API
 Admin (Browser) ───┘            │   │      └──> Instagram Graph API (lädt Videos von /public/media/…)
                                 │   │
                          PostgreSQL  S3 (SeaweedFS)
```

- **PostgreSQL 18** – sämtlicher Zustand inkl. Job-Queue des Schedulers. Migrationen sind ins Binary
  eingebettet (`sqlx::migrate!`) und laufen beim Start automatisch.
- **S3-kompatibler Objektspeicher** (SeaweedFS) – hochgeladene Videos, Cover, Untertitel und Assets.
  Der Bucket muss existieren; der Hub legt ihn nicht selbst an (in den Compose-Dateien erledigt das der
  One-Shot-Service `seaweedfs-init`).
- **Plattform-Tokens** und die **Zugangsdaten der Plattform-Apps** werden mit AES-256-GCM (`TOKEN_ENC_KEY`)
  verschlüsselt in Postgres gespeichert.
- Die HTTP-API ist in [`docs/api.md`](docs/api.md) beschrieben.

## Lokale Entwicklung

Voraussetzungen: Rust (stable, Edition 2024), Node 24 + pnpm, Docker. Für das Studio zusätzlich die
[Tauri-Voraussetzungen](https://tauri.app/start/prerequisites/) des Betriebssystems.

1. **Abhängigkeiten starten** (Postgres auf `127.0.0.1:5432`, SeaweedFS-S3 auf `127.0.0.1:8333`,
   Bucket `fanout` wird automatisch angelegt):

   ```sh
   docker compose -f deploy/compose.dev.yml up -d
   ```

2. **Hub starten** (Port 8080):

   ```sh
   # bash
   export DATABASE_URL=postgres://fanout:fanout@localhost:5432/fanout
   export TOKEN_ENC_KEY=$(openssl rand -base64 32)   # einmal erzeugen und behalten, sonst sind gespeicherte Tokens unlesbar
   export S3_ENDPOINT=http://localhost:8333
   export S3_ACCESS_KEY=fanout-dev S3_SECRET_KEY=fanout-dev-secret   # aus deploy/seaweedfs-s3.dev.json
   export BOOTSTRAP_ADMIN_EMAIL=admin@example.com BOOTSTRAP_ADMIN_PASSWORD=admin-passwort-123
   cargo run -p fanout-hub
   ```

   ```powershell
   # PowerShell
   $env:DATABASE_URL = "postgres://fanout:fanout@localhost:5432/fanout"
   $env:TOKEN_ENC_KEY = "<32 Byte base64 oder ≥ 32 Zeichen>"
   $env:S3_ENDPOINT = "http://localhost:8333"
   $env:S3_ACCESS_KEY = "fanout-dev"; $env:S3_SECRET_KEY = "fanout-dev-secret"
   $env:BOOTSTRAP_ADMIN_EMAIL = "admin@example.com"; $env:BOOTSTRAP_ADMIN_PASSWORD = "admin-passwort-123"
   cargo run -p fanout-hub
   ```

   Optional: `PUBLIC_BASE_URL` (Standard `http://localhost:8080`), `ADMIN_DIR=apps/admin/dist` um die
   gebaute Admin-UI direkt vom Hub auszuliefern, `MOBILE_DIR=apps/mobile/dist` für die Mobil-App unter `/m`. Die Zugangsdaten der Plattform-Apps werden nicht per ENV
   gesetzt, sondern in der Admin-UI unter „Kanäle“ hinterlegt. Alle Variablen sind in [`deploy/.env.example`](deploy/.env.example) dokumentiert.
   Der Bootstrap-Admin wird nur angelegt, solange es noch keine Benutzer gibt (Passwort ≥ 12 Zeichen).

3. **Admin-UI** (Vite-Dev-Server auf `http://localhost:5173`, proxyt `/api`, `/oauth`, `/health`,
   `/public` an den Hub):

   ```sh
   pnpm install
   pnpm dev:admin
   ```

   **Mobil-App** (Vite-Dev-Server auf `http://localhost:5174/m/`, proxyt `/api` an den Hub; für Anmelden und
   Freigeben `EXTRA_ALLOWED_ORIGINS=http://localhost:5174` am Hub setzen – oder `pnpm build:mobile` und
   `MOBILE_DIR=apps/mobile/dist`, dann liefert der Hub sie unter `/m` aus):

   ```sh
   pnpm dev:mobile
   ```

   Der Service Worker (nur App-Hülle, nie API-Antworten oder Videos) ist nur im Build aktiv.

4. **Studio** (Tauri-Dev-Modus):

   ```sh
   pnpm dev:studio
   ```

Weitere Skripte: `pnpm build:admin`, `pnpm build:mobile`, `pnpm build:studio`, `pnpm typecheck`.

## Tests

Die Hub-Tests laufen gegen eine echte PostgreSQL (pro Test eine frische Datenbank via `sqlx::test`)
und In-Memory-Objektspeicher. Das Dev-Compose reicht dafür:

```sh
DATABASE_URL=postgres://fanout:fanout@localhost:5432/fanout cargo test -p fanout-hub
```

PowerShell: `$env:DATABASE_URL = "postgres://fanout:fanout@localhost:5432/fanout"; cargo test -p fanout-hub`

## Produktiv-Deployment (Docker Compose)

[`deploy/compose.yml`](deploy/compose.yml) startet Postgres, SeaweedFS, die Bucket-Initialisierung und den
Hub. Es gibt **keinen Reverse Proxy** im Stack – TLS terminiert man selbst davor (z. B. vorhandener
Nginx/Caddy/Traefik, Load Balancer, Cloudflare Tunnel) und leitet auf den veröffentlichten Hub-Port
(Standard 8080) weiter. Postgres und SeaweedFS sind nicht vom Host aus erreichbar.

```sh
cp deploy/.env.example deploy/.env
# deploy/.env ausfüllen: PUBLIC_BASE_URL, TOKEN_ENC_KEY, POSTGRES_PASSWORD, S3_ACCESS_KEY, S3_SECRET_KEY,
# ggf. BOOTSTRAP_ADMIN_* (Plattform-Apps danach in der Admin-UI hinterlegen)
docker compose -f deploy/compose.yml up -d --build
docker compose -f deploy/compose.yml logs -f hub
```

- Das Image wird aus [`hub/Dockerfile`](hub/Dockerfile) gebaut (Kontext: Repo-Root): Stage 1 baut die
  Admin-UI (Node 24 + pnpm), Stage 2 `fanout-hub` im Release-Modus (nur der Hub, ohne die Tauri-App),
  das Laufzeit-Image ist `debian:bookworm-slim` mit Non-Root-User, `ADMIN_DIR=/app/admin`, Port 8080
  und Healthcheck auf `/health`. Einzeln bauen: `docker build -f hub/Dockerfile -t fanout-hub .`
- **`PUBLIC_BASE_URL` muss öffentlich per HTTPS erreichbar sein.** Daraus werden die OAuth-Redirect-URIs
  gebildet, und Instagram lädt die Videos beim Veröffentlichen selbst von
  `{PUBLIC_BASE_URL}/public/media/…` (signierte, zeitlich begrenzte URLs) herunter.
- `TOKEN_ENC_KEY` erzeugen mit `openssl rand -base64 32` (oder ein beliebiger String mit mindestens
  32 Zeichen, z. B. ein von Coolify generiertes Passwort – daraus wird der Schlüssel per SHA-256 abgeleitet)
  und sicher aufbewahren – geht er verloren, müssen alle Kanäle neu verbunden und die Zugangsdaten der
  Plattform-Apps neu hinterlegt werden.
- Ressourcenlimits: Postgres 512 MB / 1 CPU, SeaweedFS 512 MB / 0,5 CPU, Hub 256 MB / 0,5 CPU
  (`deploy.resources.limits` und `mem_limit`/`cpus`).
- Daten liegen in den Volumes `fanout_pg-data` und `fanout_weed-data` – diese sichern
  (z. B. `docker compose -f deploy/compose.yml exec postgres pg_dump -U fanout fanout`).
- Update: `docker compose -f deploy/compose.yml up -d --build` (Migrationen laufen beim Start).

## Plattform-Apps einrichten

Für jede Plattform braucht der Hub eine eigene Entwickler-App. Als Redirect-URI jeweils exakt eintragen:

| Plattform | Redirect-URI | Zugangsdaten |
|---|---|---|
| YouTube | `{PUBLIC_BASE_URL}/oauth/youtube/callback` | Client-ID, Client-Secret |
| TikTok | `{PUBLIC_BASE_URL}/oauth/tiktok/callback` | Client-Key, Client-Secret |
| Instagram | `{PUBLIC_BASE_URL}/oauth/instagram/callback` | App-ID, App-Secret (Meta-App), Konfigurations-ID (Facebook Login for Business) |

Die Zugangsdaten trägt ein Admin (Rechte `admin.access` + `channel.manage`) in der Admin-UI unter
„Kanäle“ → „Plattform-Apps“ ein; dort steht auch die Redirect-URI zum Kopieren. Sie werden verschlüsselt
gespeichert und nie wieder angezeigt (nur ersetzen oder entfernen). Ein Neustart ist nicht nötig.
Plattformen ohne Zugangsdaten lassen sich nicht verbinden; werden sie entfernt, bleiben verbundene Kanäle
erhalten, neue Verbindungen (und bei YouTube/TikTok das Erneuern der Tokens) schlagen aber fehl.
Verbunden werden Kanäle ebenfalls unter „Kanäle“.

### YouTube

1. In der Google Cloud Console ein Projekt anlegen und die **YouTube Data API v3** aktivieren.
2. **OAuth-Zustimmungsbildschirm** konfigurieren (Typ „Extern“), Scopes `youtube.upload`, `youtube` und
   `yt-analytics.readonly` eintragen; solange die App im Testmodus ist, die Google-Konten als Testnutzer hinzufügen.
3. OAuth-Client vom Typ **Webanwendung** anlegen, Redirect-URI eintragen, Client-ID/Secret in der Admin-UI hinterlegen.
4. Wichtig: Ohne bestandenes **YouTube API Audit** (Compliance-Prüfung für API-Projekte) werden per API
   hochgeladene Videos zwangsweise **privat** gesetzt. Für öffentliche Uploads das Audit beantragen;
   ggf. auch eine höhere Kontingent-Quota (Standard 10.000 Einheiten/Tag, ein Upload kostet viel davon).

### TikTok

1. Auf [developers.tiktok.com](https://developers.tiktok.com) eine App anlegen, **Login Kit** und die
   **Content Posting API** (Direct Post) hinzufügen, Redirect-URI eintragen. Benötigte Scopes:
   `user.info.basic`, `user.info.profile`, `user.info.stats`, `video.publish`, `video.upload`, `video.list`.
2. Client Key/Secret in der Admin-UI hinterlegen; die App muss den Review durchlaufen, um live zu gehen.
3. Ohne bestandenes **Audit** der Content Posting API können Posts nur mit Sichtbarkeit
   **`SELF_ONLY`** (privat) veröffentlicht werden, und nur auf privaten Konten. Erst nach dem Audit sind
   öffentliche Posts möglich.

### Instagram

Der Hub nutzt die **Instagram API mit Facebook Login for Business** („API-Einrichtung mit Unified Login“,
Aufrufe auf `graph.facebook.com`). Die frühere Einrichtung „Instagram API with Instagram Login“ bietet Meta
für neue Apps nicht mehr an.

1. Voraussetzung ist ein **Instagram-Business- oder Creator-Konto** (kein privates Konto), das einem
   Business-Portfolio (Meta Business Suite) zugeordnet ist.
2. Im [Meta-Entwicklerportal](https://developers.facebook.com/apps) eine App anlegen und den Anwendungsfall
   **Instagram** hinzufügen; dort **„API-Einrichtung mit Unified Login“** wählen.
3. Unter Facebook Login for Business eine **Konfiguration aus der Vorlage** erstellen (Anmeldeoption „Allgemein“,
   Tokentyp **System-User-Zugriffstoken**, Ablauf **„Nie“**, Assets: Instagram-Konten, Berechtigungen u. a.
   `instagram_basic`, `instagram_content_publish`, `instagram_manage_comments`, `instagram_manage_messages`;
   für Statistiken zusätzlich `instagram_manage_insights`, falls die Vorlage es anbietet).
4. Die Redirect-URI `{PUBLIC_BASE_URL}/oauth/instagram/callback` als gültige OAuth-Redirect-URI eintragen.
5. **App-ID** und **App-Secret** aus *App-Einstellungen → Allgemeines* sowie die **Konfigurations-ID** der
   eben erstellten Konfiguration in der Admin-UI unter „Kanäle“ → „Plattform-Apps“ hinterlegen.
6. Beim Verbinden wählt man im Facebook-Dialog die Instagram-Konten aus, die freigegeben werden; der Hub legt
   für **jedes** freigegebene Konto einen eigenen Kanal an. Das System-User-Token läuft nicht ab und wird nie
   erneuert; es wird ungültig, wenn die App im Business-Portfolio entfernt oder das Konto verschoben wird –
   dann einfach neu verbinden.
7. Für fremde Konten braucht die App den **App Review** für die genutzten Berechtigungen sowie eine
   Unternehmensverifizierung. Im Entwicklungsmodus funktionieren nur Konten mit Rolle in der App.
8. Instagram holt die Videodatei selbst vom Hub ab – `PUBLIC_BASE_URL` muss also öffentlich per HTTPS
   mit gültigem Zertifikat erreichbar sein.

### Zusätzliche Einstellungen für Karussells, Foto-Posts, Kommentare & Co.

- **Instagram – Kommentare** (erster Kommentar, Kommentar-Postfach): die Berechtigung
  **`instagram_manage_comments`** muss in der Meta-App aktiv (für fremde Konten per App Review freigegeben) und in
  der Login-Konfiguration ausgewählt sein. Danach den Kanal **neu verbinden**, damit das Token sie enthält.
  Fehlt sie, meldet der Hub „Dem Kanal fehlt die Berechtigung „instagram_manage_comments““. Bild- und
  Karussell-Posts brauchen nichts Neues (`instagram_content_publish`); Instagram nimmt nur **JPEG**-Bilder.
- **TikTok – Foto-Posts** holt TikTok per `PULL_FROM_URL` selbst vom Hub ab. Dafür im TikTok-Developer-Portal
  unter *URL properties* die **Domain** von `PUBLIC_BASE_URL` (per DNS-Eintrag, gilt dann für alle Pfade und
  Subdomains) oder den **URL-Präfix** `https://<hub-domain>/public/media/` verifizieren. Ohne Verifizierung
  scheitert der Post mit „Die Medien-URL gehört zu keiner bei TikTok verifizierten Domain“. Die URL muss HTTPS
  sein und darf nicht umleiten. Kommentare bietet die TikTok-API nicht an (kein erster Kommentar, kein Postfach).
- **YouTube** braucht nichts Neues: `youtube.force-ssl` deckt Kommentare, Titel- und Thumbnail-Wechsel ab.
  Eigene Thumbnails setzen voraus, dass der Kanal verifiziert ist. Community-Posts lassen sich per API nicht
  planen – der Hub erinnert zur geplanten Zeit („Jetzt in YouTube Studio posten“). Trend-Suchen kosten 101
  Einheiten je Suchbegriff und Tag, A/B-Tests ~101 Einheiten je Wechsel – bei vielen Uploads ggf. mehr Quota beantragen.

## Repo-Struktur

```
.
├── Cargo.toml              Cargo-Workspace (hub, apps/studio/src-tauri)
├── package.json            pnpm-Workspace-Skripte (dev:admin, dev:studio, …)
├── pnpm-workspace.yaml
├── hub/                    Hub-Server (Rust/Axum)
│   ├── src/                API, Auth/RBAC, Scheduler, Plattform-Clients, Storage
│   ├── migrations/         SQL-Migrationen (ins Binary eingebettet)
│   ├── tests/              API-Tests gegen PostgreSQL
│   └── Dockerfile          Produktions-Image (Admin-UI + Hub)
├── apps/
│   ├── admin/              Admin-SPA (Vite/React)
│   └── studio/             Desktop-App (Tauri; Frontend in src/, Rust in src-tauri/)
├── packages/
│   └── ui/                 Gemeinsame UI-Komponenten, Styles, Fonts
├── deploy/
│   ├── compose.dev.yml     Postgres + SeaweedFS für die lokale Entwicklung
│   ├── seaweedfs-s3.dev.json  S3-Zugangsdaten (nur Dev)
│   ├── compose.yml         Produktions-Stack
│   └── .env.example        Alle Produktions-Variablen, dokumentiert
└── docs/
    ├── api.md              HTTP-API des Hubs
    └── design/             UI-Entwürfe
```

## Studio veröffentlichen

Fanout Studio wird über GitHub Releases verteilt. Der Workflow
[`.github/workflows/release-studio.yml`](.github/workflows/release-studio.yml) baut die App für Windows
(NSIS-Setup `.exe`, Installation pro Benutzer, Deutsch/Englisch), macOS (Apple Silicon und Intel,
unsigniert) und Linux (`.deb`, `.AppImage`) und lädt Installer, signierte Updater-Pakete und
`latest.json` in ein Release „Fanout Studio vX.Y.Z“. Installierte Apps prüfen beim Start und alle
6 Stunden `https://github.com/SLNE-Development/fanout/releases/latest/download/latest.json` und bieten das
Update an (Einstellungen → Konto & Hub → „Nach Updates suchen“).

Releases laufen automatisch:

1. Version in `apps/studio/package.json` erhöhen (die App liest ihre Version von dort, siehe
   `"version": "../package.json"` in `apps/studio/src-tauri/tauri.conf.json`).
2. Auf `main` committen und pushen. Ändert der Push die Version, legt der Workflow den Tag `studio-vX.Y.Z` an,
   baut alle Plattformen und veröffentlicht das Release erst, wenn alle Builds durch sind. Bereits
   veröffentlichte Versionen werden übersprungen.

Manuell geht es über „Run workflow“ oder einen Tag `studio-vX.Y.Z`, der zur Version passen muss.

Voraussetzung sind die Repository-Secrets `TAURI_SIGNING_PRIVATE_KEY` (Inhalt der privaten
Updater-Schlüsseldatei) und `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (leer, wenn der Schlüssel kein Passwort hat).
Der öffentliche Schlüssel steht in `tauri.conf.json` unter `plugins.updater.pubkey`; geht der private
Schlüssel verloren, können bestehende Installationen keine Updates mehr annehmen.

Lokal bauen: `TAURI_SIGNING_PRIVATE_KEY=<Pfad zur Schlüsseldatei> pnpm build:studio` – das Setup liegt
danach unter `target/release/bundle/nsis/`.

## Deployment mit Coolify

1. In Coolify eine neue Ressource **Docker Compose Empty** anlegen und den Inhalt von
   [`deploy/coolify.compose.yml`](deploy/coolify.compose.yml) einfügen.
2. Beim Service `hub` die Domain setzen (Coolify übernimmt TLS, Port 8080).
3. Unter *Environment Variables* `BOOTSTRAP_ADMIN_EMAIL` eintragen. Alle Passwörter und Schlüssel
   (`SERVICE_PASSWORD_*`, `SERVICE_USER_S3`, `SERVICE_PASSWORD_64_TOKENKEY`) erzeugt Coolify selbst; das Passwort
   des ersten Admins steht in `SERVICE_PASSWORD_ADMIN`.
4. Deployen. Das Image `ghcr.io/slne-development/fanout-hub:latest` baut GitHub Actions bei jedem Push auf `main`.
5. In der Admin-Oberfläche unter **Kanäle** die App-Zugangsdaten für YouTube, TikTok und Instagram hinterlegen und
   die angezeigten Redirect-URIs in den Entwicklerkonsolen der Plattformen eintragen.

`SERVICE_PASSWORD_64_TOKENKEY` verschlüsselt die Plattform-Tokens in der Datenbank – nach dem ersten Start nicht mehr
ändern.
