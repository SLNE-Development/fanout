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
- **Plattform-Tokens** werden mit AES-256-GCM (`TOKEN_ENC_KEY`) verschlüsselt gespeichert.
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
   $env:TOKEN_ENC_KEY = "<32 Byte base64>"
   $env:S3_ENDPOINT = "http://localhost:8333"
   $env:S3_ACCESS_KEY = "fanout-dev"; $env:S3_SECRET_KEY = "fanout-dev-secret"
   $env:BOOTSTRAP_ADMIN_EMAIL = "admin@example.com"; $env:BOOTSTRAP_ADMIN_PASSWORD = "admin-passwort-123"
   cargo run -p fanout-hub
   ```

   Optional: `PUBLIC_BASE_URL` (Standard `http://localhost:8080`), Plattform-Credentials
   (`YOUTUBE_CLIENT_ID` …), `ADMIN_DIR=apps/admin/dist` um die gebaute Admin-UI direkt vom Hub
   auszuliefern. Alle Variablen sind in [`deploy/.env.example`](deploy/.env.example) dokumentiert.
   Der Bootstrap-Admin wird nur angelegt, solange es noch keine Benutzer gibt (Passwort ≥ 12 Zeichen).

3. **Admin-UI** (Vite-Dev-Server auf `http://localhost:5173`, proxyt `/api`, `/oauth`, `/health`,
   `/public` an den Hub):

   ```sh
   pnpm install
   pnpm dev:admin
   ```

4. **Studio** (Tauri-Dev-Modus):

   ```sh
   pnpm dev:studio
   ```

Weitere Skripte: `pnpm build:admin`, `pnpm build:studio`, `pnpm typecheck`.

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
# Plattform-Credentials, ggf. BOOTSTRAP_ADMIN_*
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
- `TOKEN_ENC_KEY` erzeugen mit `openssl rand -base64 32` und sicher aufbewahren – geht er verloren,
  müssen alle Kanäle neu verbunden werden.
- Ressourcenlimits: Postgres 512 MB / 1 CPU, SeaweedFS 512 MB / 0,5 CPU, Hub 256 MB / 0,5 CPU
  (`deploy.resources.limits` und `mem_limit`/`cpus`).
- Daten liegen in den Volumes `fanout_pg-data` und `fanout_weed-data` – diese sichern
  (z. B. `docker compose -f deploy/compose.yml exec postgres pg_dump -U fanout fanout`).
- Update: `docker compose -f deploy/compose.yml up -d --build` (Migrationen laufen beim Start).

## Plattform-Apps einrichten

Für jede Plattform braucht der Hub eine eigene Entwickler-App. Als Redirect-URI jeweils exakt eintragen:

| Plattform | Redirect-URI | ENV |
|---|---|---|
| YouTube | `{PUBLIC_BASE_URL}/oauth/youtube/callback` | `YOUTUBE_CLIENT_ID`, `YOUTUBE_CLIENT_SECRET` |
| TikTok | `{PUBLIC_BASE_URL}/oauth/tiktok/callback` | `TIKTOK_CLIENT_KEY`, `TIKTOK_CLIENT_SECRET` |
| Instagram | `{PUBLIC_BASE_URL}/oauth/instagram/callback` | `INSTAGRAM_APP_ID`, `INSTAGRAM_APP_SECRET` |

Plattformen ohne Credentials bleiben deaktiviert (der Hub warnt beim Start). Verbunden werden Kanäle in
der Admin-UI unter „Kanäle“.

### YouTube

1. In der Google Cloud Console ein Projekt anlegen und die **YouTube Data API v3** aktivieren.
2. **OAuth-Zustimmungsbildschirm** konfigurieren (Typ „Extern“), Scopes `youtube.upload`, `youtube` und
   `yt-analytics.readonly` eintragen; solange die App im Testmodus ist, die Google-Konten als Testnutzer hinzufügen.
3. OAuth-Client vom Typ **Webanwendung** anlegen, Redirect-URI eintragen, Client-ID/Secret übernehmen.
4. Wichtig: Ohne bestandenes **YouTube API Audit** (Compliance-Prüfung für API-Projekte) werden per API
   hochgeladene Videos zwangsweise **privat** gesetzt. Für öffentliche Uploads das Audit beantragen;
   ggf. auch eine höhere Kontingent-Quota (Standard 10.000 Einheiten/Tag, ein Upload kostet viel davon).

### TikTok

1. Auf [developers.tiktok.com](https://developers.tiktok.com) eine App anlegen, **Login Kit** und die
   **Content Posting API** (Direct Post) hinzufügen, Redirect-URI eintragen. Benötigte Scopes:
   `user.info.basic`, `user.info.profile`, `user.info.stats`, `video.publish`, `video.upload`, `video.list`.
2. Client Key/Secret übernehmen; die App muss den Review durchlaufen, um live zu gehen.
3. Ohne bestandenes **Audit** der Content Posting API können Posts nur mit Sichtbarkeit
   **`SELF_ONLY`** (privat) veröffentlicht werden, und nur auf privaten Konten. Erst nach dem Audit sind
   öffentliche Posts möglich.

### Instagram

1. Voraussetzung ist ein **Instagram-Business- oder Creator-Konto** (kein privates Konto).
2. Im Meta-Developer-Portal eine App anlegen und das Produkt **„Instagram API with Instagram Login“**
   hinzufügen; Redirect-URI eintragen; Instagram-App-ID und -Secret (nicht die Facebook-App-ID) übernehmen.
3. Für fremde Konten braucht die App den **App Review** für die Berechtigung zum Veröffentlichen von
   Inhalten (`instagram_business_content_publish`, dazu `instagram_business_basic` und
   `instagram_business_manage_insights`) sowie eine
   Unternehmensverifizierung. Im Entwicklungsmodus funktionieren nur Konten mit Rolle in der App.
4. Instagram holt die Videodatei selbst vom Hub ab – `PUBLIC_BASE_URL` muss also öffentlich per HTTPS
   mit gültigem Zertifikat erreichbar sein.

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
