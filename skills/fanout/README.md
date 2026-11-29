# Claude-Skill „Fanout“

Dieser Ordner bringt Claude bei, wie Fanout funktioniert: Posts, Kanäle, Status, Freigaben, typische Abläufe
(Wochenplanung, Video aus Clips, Untertitel und Shorts, Wochenreport) und welche Werkzeuge dafür da sind.

**Vorher anpassen:** In `references/brand-voice.md` die Platzhalter `<…>` mit eurer Tonalität und euren
Freigaberegeln füllen.

## Voraussetzung: Claude mit Fanout verbinden

- **claude.ai oder Claude Desktop (Hub):** Einstellungen → Konnektoren → Eigenen Konnektor hinzufügen →
  Adresse `https://<euer-hub>/mcp` → im Browser bei Fanout anmelden und erlauben.
- **Lokal mit Medien-Werkzeugen (Claude Desktop / Claude Code):** Fanout-CLI installieren, dann
  `fanout login https://<euer-hub>` und `fanout mcp install-claude-desktop` (bzw. für Claude Code
  `claude mcp add fanout -- fanout mcp`). Ordner mit Videos freigeben: `fanout config allow-folder <ordner>`.
  In Fanout Studio geht das auch unter Einstellungen → Claude verbinden.

## Skill installieren

- **claude.ai / Claude Desktop:** Ordner `fanout` als ZIP packen (der Ordner selbst muss im ZIP liegen) und unter
  Einstellungen → Fähigkeiten (Skills) → Skill hochladen auswählen. Danach den Skill einschalten.
- **Claude Code:** Ordner nach `~/.claude/skills/fanout/` kopieren (für alle Projekte) oder nach
  `.claude/skills/fanout/` im Projekt (für das Team, mit einchecken).

Claude nutzt den Skill automatisch, sobald es um Fanout, Posts, Planung oder Videos geht – z. B.
„Plane diese Clips für nächste Woche“ oder „Mach mir einen Wochenreport“.

## Inhalt

| Datei | Wofür |
|---|---|
| `SKILL.md` | Überblick, Werkzeuge, Abläufe, Regeln |
| `references/concepts.md` | Posts, Status, Plattform-Optionen, Freigaben im Detail |
| `references/workflows.md` | Schritt-für-Schritt-Abläufe |
| `references/platforms.md` | Formate, Textlängen, Zeiten je Plattform |
| `references/project-format.md` | Schnittprojekt-Format für `render_project` |
| `references/brand-voice.md` | **Vom Team auszufüllen:** Tonalität und Freigaberegeln |
