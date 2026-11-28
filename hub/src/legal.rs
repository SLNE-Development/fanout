//! Public terms of service and privacy policy (`/terms`, `/privacy`), required by the platforms' app reviews.
//! German with an English version below; operator details come from LEGAL_* in the ENV.

use axum::extract::State;
use axum::http::{HeaderValue, header};
use axum::response::{Html, IntoResponse, Response};

use crate::config::Legal;
use crate::state::AppState;

const UPDATED: &str = "28.11.2026";
const UPDATED_EN: &str = "November 28, 2026";

fn esc(value: &str) -> String {
    value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

/// Operator block (name, address, contact) as HTML; missing values are marked instead of invented.
fn operator(legal: &Legal, missing: &str) -> String {
    let name = legal.operator.as_deref().map(esc).unwrap_or_else(|| format!("<em>{missing}</em>"));
    let address = legal
        .address
        .as_deref()
        .map(|a| a.split(['|', '\n']).map(|l| esc(l.trim())).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("<br>"))
        .unwrap_or_else(|| format!("<em>{missing}</em>"));
    let email = legal
        .contact_email
        .as_deref()
        .map(|e| format!("<a href=\"mailto:{0}\">{0}</a>", esc(e)))
        .unwrap_or_else(|| format!("<em>{missing}</em>"));
    format!("<p><strong>{name}</strong><br>{address}<br>{email}</p>")
}

fn contact(legal: &Legal) -> String {
    legal
        .contact_email
        .as_deref()
        .map(|e| format!("<a href=\"mailto:{0}\">{0}</a>", esc(e)))
        .unwrap_or_else(|| "the operator".to_owned())
}

fn page(title: &str, body: &str) -> Response {
    let html = format!(
        r##"<!doctype html>
<html lang="de">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} · Fanout</title>
<style>
  :root {{ color-scheme: dark; }}
  body {{ margin: 0; background: #0b0d10; color: #e6eaee; font: 15px/1.6 system-ui, -apple-system, "Segoe UI", sans-serif; }}
  main {{ max-width: 760px; margin: 0 auto; padding: 48px 20px 80px; }}
  header {{ display: flex; align-items: center; gap: 10px; margin-bottom: 32px; }}
  header span {{ font-weight: 700; font-size: 18px; }}
  h1 {{ font-size: 28px; margin: 0 0 4px; }}
  h2 {{ font-size: 18px; margin: 32px 0 8px; }}
  h3 {{ font-size: 15px; margin: 20px 0 4px; }}
  p, li {{ color: #c9d1d9; }}
  .meta {{ color: #98a4b0; font-size: 13px; }}
  a {{ color: #b8f03c; }}
  hr {{ border: 0; border-top: 1px solid #2b333c; margin: 48px 0; }}
  nav a {{ margin-right: 16px; font-size: 13px; }}
</style>
</head>
<body>
<main>
<header>
  <svg width="28" height="28" viewBox="0 0 64 64" aria-hidden="true"><rect width="64" height="64" rx="10" fill="#b8f03c"/><g stroke="#131a03" stroke-width="5" stroke-linecap="round" fill="none"><path d="M19 32 44 17"/><path d="M19 32h25"/><path d="M19 32l25 15"/></g><circle cx="18" cy="32" r="7" fill="#131a03"/><circle cx="46" cy="17" r="4.5" fill="#131a03"/><circle cx="46" cy="32" r="4.5" fill="#131a03"/><circle cx="46" cy="47" r="4.5" fill="#131a03"/></svg>
  <span>Fanout</span>
</header>
<nav><a href="/terms">Nutzungsbedingungen / Terms</a><a href="/privacy">Datenschutz / Privacy</a><a href="{anchor}">English version</a></nav>
{body}
</main>
</body>
</html>"##,
        anchor = "#en",
    );
    let mut response = Html(html).into_response();
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; img-src 'self' data:; base-uri 'none'; form-action 'none'"),
    );
    response
}

pub async fn terms(State(state): State<AppState>) -> Response {
    let legal = &state.cfg.legal;
    let op_de = operator(legal, "nicht angegeben");
    let op_en = operator(legal, "not specified");
    let contact_en = contact(legal);
    page(
        "Nutzungsbedingungen",
        &format!(
            r##"
<h1>Nutzungsbedingungen</h1>
<p class="meta">Stand: {UPDATED}</p>

<h2>1. Anbieter</h2>
{op_de}

<h2>2. Gegenstand</h2>
<p>Fanout ist ein Werkzeug, mit dem ein Team Videos einmal hochlädt und sie auf YouTube, TikTok und Instagram veröffentlicht oder zeitgesteuert plant sowie Kennzahlen dieser Beiträge auswertet. Fanout besteht aus dem Server („Hub“), seiner Verwaltungsoberfläche und der Desktop-App „Fanout Studio“.</p>

<h2>3. Zugang</h2>
<p>Fanout steht nur Personen zur Verfügung, denen der Anbieter ein Konto eingerichtet hat. Zugangsdaten sind vertraulich zu behandeln. Der Anbieter kann Konten jederzeit deaktivieren und Rechte ändern.</p>

<h2>4. Verbundene Plattformen</h2>
<p>Wer ein Konto bei YouTube, TikTok oder Instagram mit Fanout verbindet, ermächtigt Fanout, in diesem Umfang Beiträge in seinem Namen zu veröffentlichen und Kennzahlen abzurufen. Die Verbindung kann jederzeit in Fanout getrennt oder in den Einstellungen der jeweiligen Plattform widerrufen werden. Für die Nutzung gelten zusätzlich die Bedingungen der Plattformen, insbesondere die <a href="https://www.youtube.com/t/terms">Nutzungsbedingungen von YouTube</a>, die <a href="https://www.tiktok.com/legal/terms-of-service">Nutzungsbedingungen von TikTok</a> und die <a href="https://help.instagram.com/581066165581870">Nutzungsbedingungen von Instagram</a>.</p>

<h2>5. Inhalte</h2>
<p>Nutzer sind für die Inhalte verantwortlich, die sie über Fanout hochladen und veröffentlichen, und müssen über die erforderlichen Rechte daran verfügen (z. B. an Musik, Bildern und Videos). Inhalte, die gegen Gesetze oder die Richtlinien der Plattformen verstoßen, sind untersagt.</p>

<h2>6. Verfügbarkeit und Haftung</h2>
<p>Der Anbieter bemüht sich um einen zuverlässigen Betrieb, schuldet aber keine bestimmte Verfügbarkeit. Veröffentlichungen hängen von den Schnittstellen der Plattformen ab, die sich ändern oder ausfallen können. Der Anbieter haftet unbeschränkt bei Vorsatz und grober Fahrlässigkeit sowie bei Verletzung von Leben, Körper oder Gesundheit; im Übrigen nur bei Verletzung wesentlicher Pflichten und begrenzt auf den vorhersehbaren Schaden.</p>

<h2>7. Änderungen</h2>
<p>Der Anbieter kann diese Bedingungen ändern. Die jeweils aktuelle Fassung steht unter dieser Adresse. Es gilt deutsches Recht.</p>

<hr>
<section id="en" lang="en">
<h1>Terms of Service</h1>
<p class="meta">Last updated: {UPDATED_EN}</p>

<h2>1. Provider</h2>
{op_en}

<h2>2. The service</h2>
<p>Fanout lets a team upload a video once, publish or schedule it to YouTube, TikTok and Instagram, and review the performance of those posts. Fanout consists of the server ("Hub"), its admin interface and the desktop app "Fanout Studio".</p>

<h2>3. Access</h2>
<p>Fanout is only available to people for whom the provider has created an account. Keep your credentials confidential. The provider may deactivate accounts and change permissions at any time.</p>

<h2>4. Connected platforms</h2>
<p>By connecting a YouTube, TikTok or Instagram account you authorise Fanout to publish posts on that account's behalf and to read their metrics, within the permissions you grant. You can disconnect the account in Fanout or revoke access in the platform's settings at any time. The platforms' own terms apply as well, in particular the <a href="https://www.youtube.com/t/terms">YouTube Terms of Service</a>, the <a href="https://www.tiktok.com/legal/terms-of-service">TikTok Terms of Service</a> and the <a href="https://help.instagram.com/581066165581870">Instagram Terms of Use</a>.</p>

<h2>5. Content</h2>
<p>You are responsible for the content you upload and publish through Fanout and must hold the necessary rights (e.g. to music, images and video). Content that violates the law or the platforms' policies is prohibited.</p>

<h2>6. Availability and liability</h2>
<p>We aim for reliable operation but do not guarantee any particular availability. Publishing depends on the platforms' APIs, which may change or fail. Liability is unlimited for intent and gross negligence and for injury to life, body or health; otherwise it is limited to breaches of essential obligations and to foreseeable damage.</p>

<h2>7. Changes</h2>
<p>We may update these terms; the current version is always available at this address. German law applies. Questions: {contact_en}</p>
</section>
"##
        ),
    )
}

pub async fn privacy(State(state): State<AppState>) -> Response {
    let legal = &state.cfg.legal;
    let retention = state.cfg.media_retention_days;
    let op_de = operator(legal, "nicht angegeben");
    let op_en = operator(legal, "not specified");
    let contact_en = contact(legal);
    page(
        "Datenschutzerklärung",
        &format!(
            r##"
<h1>Datenschutzerklärung</h1>
<p class="meta">Stand: {UPDATED}</p>

<h2>1. Verantwortlicher</h2>
{op_de}

<h2>2. Welche Daten wir verarbeiten</h2>
<h3>Konten in Fanout</h3>
<p>Name, E-Mail-Adresse, ein Hash des Passworts (nie das Passwort selbst), Gruppen und Rechte, Zeitpunkt der letzten Anmeldung sowie ein Protokoll der Aktionen in Fanout (z. B. wer einen Beitrag geplant hat).</p>
<h3>Verbundene Plattform-Konten</h3>
<p>Wenn ein YouTube-, TikTok- oder Instagram-Konto verbunden wird, speichern wir dessen Kennung, den Anzeigenamen und die Zugriffstoken, die die Plattform uns ausstellt. Die Token werden verschlüsselt gespeichert und nur verwendet, um in diesem Konto Beiträge zu veröffentlichen und Kennzahlen abzurufen. Von TikTok erhalten wir dabei nur Daten aus den freigegebenen Berechtigungen: Kontokennung, Anzeige- und Benutzername, Follower-Zahl, die zulässigen Datenschutz-Optionen für Beiträge sowie Aufrufe, Likes, Kommentare und Shares der über Fanout veröffentlichten Videos.</p>
<h3>Inhalte</h3>
<p>Hochgeladene Videos, Bilder, Untertitel und Assets, Titel, Beschreibungen, Hashtags, Einstellungen und Veröffentlichungszeitpunkte.</p>
<h3>Kennzahlen</h3>
<p>Aufrufe, Likes, Kommentare, Shares, Speicherungen, Reichweite und Wiedergabezeit der über Fanout veröffentlichten Beiträge sowie Follower-Zahlen der verbundenen Konten.</p>

<h2>3. Zwecke und Rechtsgrundlagen</h2>
<p>Wir verarbeiten die Daten, um Beiträge im Auftrag der Nutzer zu veröffentlichen, zu planen und auszuwerten (Art. 6 Abs. 1 lit. b DSGVO) sowie um den Dienst sicher zu betreiben und Missbrauch zu verhindern (Art. 6 Abs. 1 lit. f DSGVO). Wir verkaufen keine Daten, nutzen sie nicht für Werbung und erstellen keine Profile.</p>

<h2>4. Empfänger</h2>
<p>Inhalte und Einstellungen eines Beitrags werden nur an die Plattformen übermittelt, auf denen er veröffentlicht werden soll: Google/YouTube (<a href="https://policies.google.com/privacy">Datenschutzerklärung von Google</a>), TikTok (<a href="https://www.tiktok.com/legal/privacy-policy">Datenschutzerklärung von TikTok</a>) und Meta/Instagram (<a href="https://privacycenter.instagram.com/policy">Datenschutzerklärung von Instagram</a>). Fanout nutzt die YouTube API Services. Fanout wird auf Servern des Anbieters betrieben; darüber hinaus geben wir keine Daten weiter, sofern wir nicht gesetzlich dazu verpflichtet sind.</p>

<h2>5. Speicherdauer</h2>
<ul>
<li>Videodateien von Beiträgen werden {retention} Tage nach der Veröffentlichung gelöscht, nicht verwendete Uploads nach zwei Tagen.</li>
<li>Zugriffstoken werden gelöscht, sobald ein Plattform-Konto in Fanout getrennt wird.</li>
<li>Beiträge, Kennzahlen und Assets bleiben gespeichert, bis sie gelöscht werden.</li>
<li>Konten werden nicht gelöscht, sondern deaktiviert, damit das Aktionsprotokoll nachvollziehbar bleibt; auf Anfrage löschen bzw. anonymisieren wir sie.</li>
</ul>

<h2>6. Zugriff widerrufen</h2>
<p>Die Verbindung zu einer Plattform kann jederzeit in Fanout unter „Kanäle“ getrennt werden. Zusätzlich lässt sich der Zugriff in den Einstellungen der Plattform widerrufen: bei Google unter <a href="https://myaccount.google.com/permissions">myaccount.google.com/permissions</a>, bei TikTok unter Einstellungen → Sicherheit → Apps und Dienste, bei Instagram unter Einstellungen → Apps und Websites.</p>

<h2>7. Deine Rechte</h2>
<p>Du hast das Recht auf Auskunft, Berichtigung, Löschung, Einschränkung der Verarbeitung, Datenübertragbarkeit und Widerspruch (Art. 15–21 DSGVO) sowie auf Beschwerde bei einer Datenschutz-Aufsichtsbehörde. Wende dich dafür an die oben genannte Kontaktadresse.</p>

<h2>8. Sicherheit</h2>
<p>Verbindungen sind per HTTPS verschlüsselt, Passwörter werden mit Argon2 gehasht und Plattform-Token mit AES-256-GCM verschlüsselt gespeichert. Der Zugriff innerhalb von Fanout ist über Rollen und Rechte beschränkt.</p>

<hr>
<section id="en" lang="en">
<h1>Privacy Policy</h1>
<p class="meta">Last updated: {UPDATED_EN}</p>

<h2>1. Controller</h2>
{op_en}

<h2>2. Data we process</h2>
<h3>Fanout accounts</h3>
<p>Name, email address, a hash of the password (never the password itself), groups and permissions, time of last sign-in, and a log of actions in Fanout (e.g. who scheduled a post).</p>
<h3>Connected platform accounts</h3>
<p>When a YouTube, TikTok or Instagram account is connected, we store its identifier, display name and the access tokens the platform issues to us. Tokens are stored encrypted and used only to publish posts to that account and to read their metrics. From TikTok we only receive data covered by the granted scopes: account identifier, display name and username, follower count, the privacy options allowed for posts, and the views, likes, comments and shares of videos published through Fanout.</p>
<h3>Content</h3>
<p>Uploaded videos, images, subtitles and assets, titles, descriptions, hashtags, settings and publishing times.</p>
<h3>Metrics</h3>
<p>Views, likes, comments, shares, saves, reach and watch time of posts published through Fanout, and follower counts of connected accounts.</p>

<h2>3. Purposes and legal bases</h2>
<p>We process the data to publish, schedule and analyse posts on behalf of our users (Art. 6(1)(b) GDPR) and to operate the service securely and prevent abuse (Art. 6(1)(f) GDPR). We do not sell data, use it for advertising or build profiles.</p>

<h2>4. Recipients</h2>
<p>A post's content and settings are sent only to the platforms it is published on: Google/YouTube (<a href="https://policies.google.com/privacy">Google Privacy Policy</a>), TikTok (<a href="https://www.tiktok.com/legal/privacy-policy">TikTok Privacy Policy</a>) and Meta/Instagram (<a href="https://privacycenter.instagram.com/policy">Instagram Privacy Policy</a>). Fanout uses YouTube API Services. Fanout runs on the provider's own servers; we do not share data with anyone else unless required by law.</p>

<h2>5. Retention</h2>
<ul>
<li>Video files of posts are deleted {retention} days after publishing; unused uploads after two days.</li>
<li>Access tokens are deleted as soon as a platform account is disconnected in Fanout.</li>
<li>Posts, metrics and assets are kept until they are deleted.</li>
<li>Accounts are deactivated rather than deleted so the action log stays traceable; on request we delete or anonymise them.</li>
</ul>

<h2>6. Revoking access</h2>
<p>A platform connection can be removed in Fanout under "Kanäle" at any time. Access can also be revoked in the platform's settings: Google at <a href="https://myaccount.google.com/permissions">myaccount.google.com/permissions</a>, TikTok under Settings → Security → Apps and services, Instagram under Settings → Apps and websites.</p>

<h2>7. Your rights</h2>
<p>You have the right to access, rectification, erasure, restriction of processing, data portability and objection (Art. 15–21 GDPR), and to lodge a complaint with a data protection authority. Contact: {contact_en}</p>

<h2>8. Security</h2>
<p>Connections are encrypted with HTTPS, passwords are hashed with Argon2 and platform tokens are stored encrypted with AES-256-GCM. Access within Fanout is restricted by roles and permissions.</p>
</section>
"##
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operator_values_are_escaped_and_split() {
        let legal = Legal {
            operator: Some("A & B <GmbH>".into()),
            address: Some("Straße 1 | 12345 Stadt".into()),
            contact_email: Some("x@y.de".into()),
        };
        let html = operator(&legal, "fehlt");
        assert!(html.contains("A &amp; B &lt;GmbH&gt;"));
        assert!(html.contains("Straße 1<br>12345 Stadt"));
        assert!(operator(&Legal::default(), "fehlt").contains("<em>fehlt</em>"));
    }
}
