import { Badge } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { Card, CardBody, CardHeader } from '@fanout/ui/components/card';
import { CopyButton } from '@fanout/ui/components/copy';
import { Dialog } from '@fanout/ui/components/dialog';
import { Notice } from '@fanout/ui/components/notice';
import { ErrorState, LoadingState, Spinner } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { useMutation, useQuery } from '@tanstack/react-query';
import { openUrl } from '@tauri-apps/plugin-opener';
import { BookOpen, ExternalLink, KeyRound, MonitorCog, RefreshCw } from 'lucide-react';
import { useState, type ReactNode } from 'react';
import { agentKeys, agents, type InstallReport } from '../../lib/agents';
import { queryClient } from '../../lib/query';
import { useRouter } from '../../lib/router';
import { useSession } from '../../lib/session';

const SKILL_URL = 'https://github.com/SLNE-Development/fanout/tree/main/skills/fanout';

/** How to start the CLI in a terminal: the shipped copy is not on PATH, so the full path (quoted when needed). */
function cliCommand(path: string | null | undefined, bundled: boolean): string {
  if (!path || !bundled) return 'fanout';
  if (!/\s/.test(path)) return path;
  // PowerShell (the Windows default) needs the call operator for a quoted program path.
  return path.includes('\\') ? `& "${path}"` : `"${path}"`;
}

function CodeLine({ value, label }: { value: string; label: string }) {
  return (
    <div className="flex min-w-0 items-center gap-1 rounded-sm border border-line bg-surface-sunken py-1 pr-1 pl-2.5">
      <code className="min-w-0 flex-1 truncate font-mono text-xs" title={value}>
        {value}
      </code>
      <CopyButton value={value} label={label} />
    </div>
  );
}

function Steps({ children }: { children: ReactNode }) {
  return <ol className="m-0 flex list-decimal flex-col gap-1 pl-5 text-ui">{children}</ol>;
}

/** Settings → "Claude verbinden": Hub connector, local MCP server through the CLI, skill. */
export function ClaudeSection() {
  const { hubUrl } = useSession();
  const { navigate } = useRouter();
  const mcpUrl = `${hubUrl}/mcp`;

  return (
    <>
      <p className="m-0 text-ui text-muted">
        Claude kann Posts planen, Entwürfe anlegen und Videos vorbereiten. Alles, was veröffentlicht, plant, freigibt oder löscht, landet als
        Vorschlag bei euch – erst eure Freigabe führt es aus.
      </p>

      <Card>
        <CardHeader title="Über den Hub verbinden" meta="claude.ai, Claude Desktop, Claude im Browser" />
        <CardBody className="flex flex-col gap-3">
          <CodeLine value={mcpUrl} label="Adresse kopieren" />
          <Steps>
            <li>In Claude: Einstellungen → Konnektoren → „Eigenen Konnektor hinzufügen“.</li>
            <li>Name „Fanout“, Adresse oben einfügen, hinzufügen.</li>
            <li>Im Browser mit deinem Fanout-Konto anmelden und den Zugriff erlauben.</li>
          </Steps>
          <p className="m-0 text-xs text-muted">
            Die Verbindung erscheint danach unter{' '}
            <button type="button" className="cursor-pointer text-primary underline" onClick={() => void navigate({ name: 'settings', section: 'tokens' })}>
              Zugänge
            </button>{' '}
            und lässt sich dort jederzeit trennen.
          </p>
        </CardBody>
      </Card>

      <LocalCard />

      <Card>
        <CardHeader title="Fanout-Skill für Claude" meta="erklärt Claude Abläufe, Regeln und eure Markenstimme" />
        <CardBody className="flex flex-col gap-3">
          <p className="m-0 text-ui">
            Der Skill bringt Claude bei, wie ihr mit Fanout arbeitet: Wochenplanung, Video aus Clips, Untertitel und Shorts, Wochenreport. Vorher in{' '}
            <code className="font-mono text-xs">references/brand-voice.md</code> eure Tonalität eintragen.
          </p>
          <Steps>
            <li>claude.ai / Claude Desktop: Ordner „fanout“ als ZIP unter Einstellungen → Fähigkeiten hochladen.</li>
            <li>Claude Code: Ordner nach ~/.claude/skills/fanout kopieren.</li>
          </Steps>
          <div>
            <Button onClick={() => void openUrl(SKILL_URL)}>
              <BookOpen />
              Skill-Paket öffnen
              <ExternalLink />
            </Button>
          </div>
        </CardBody>
      </Card>
    </>
  );
}

function LocalCard() {
  const { hubUrl } = useSession();
  const { toast, fail } = useToast();
  const setup = useQuery({ queryKey: agentKeys.claudeSetup, queryFn: agents.claudeSetup, staleTime: 0 });
  const [preview, setPreview] = useState<InstallReport | null>(null);

  const plan = useMutation({
    mutationFn: () => agents.installClaudeDesktop(true),
    onSuccess: (r) => {
      if (!r.changed) toast({ tone: 'success', title: 'Schon eingerichtet', description: 'Claude Desktop kennt Fanout bereits.' });
      else setPreview(r);
    },
    onError: (err) => fail('Einrichtung nicht möglich', err),
  });
  const install = useMutation({
    mutationFn: () => agents.installClaudeDesktop(false),
    onSuccess: (r) => {
      setPreview(null);
      void queryClient.invalidateQueries({ queryKey: agentKeys.claudeSetup });
      toast({
        tone: 'success',
        title: 'Für Claude Desktop eingerichtet',
        description: `Claude Desktop jetzt neu starten.${r.backup_path ? ' Die alte Konfiguration wurde gesichert.' : ''}`,
        duration: 8000,
      });
    },
    onError: (err) => fail('Konfiguration nicht geschrieben', err),
  });

  return (
    <Card>
      <CardHeader
        title="Lokal mit Medien-Werkzeugen"
        meta="Claude Desktop und Claude Code auf diesem Computer"
        actions={
          setup.data &&
          (setup.data.desktop_up_to_date ? <Badge tone="success">Eingerichtet</Badge> : setup.data.cli_path ? <Badge>Nicht eingerichtet</Badge> : <Badge tone="warning">CLI fehlt</Badge>)
        }
      />
      <CardBody className="flex flex-col gap-3">
        <p className="m-0 text-ui">
          Über die Fanout-CLI kann Claude zusätzlich lokal arbeiten: Videos prüfen und schneiden, Untertitel erstellen, Musik erzeugen und Dateien
          hochladen – nur in Ordnern, die du freigibst.
        </p>
        {setup.isPending ? (
          <LoadingState />
        ) : setup.isError ? (
          <ErrorState error={setup.error} onRetry={() => void setup.refetch()} />
        ) : !setup.data.cli_path ? (
          <Notice tone="warning" title="Fanout-CLI nicht gefunden">
            Sie wird mit Fanout Studio installiert. Installiere Fanout Studio neu oder lege das Programm <code className="font-mono">fanout</code> in den PATH
            und prüfe dann erneut.
          </Notice>
        ) : (
          <>
            <span className="truncate text-micro text-muted" title={setup.data.cli_path}>
              {setup.data.cli_bundled ? 'Mitgeliefert mit Fanout Studio' : 'Gefunden'}: {setup.data.cli_path}
            </span>
            <Steps>
              <li>
                Im Terminal anmelden (öffnet den Browser):{' '}
                <CodeLine value={`${cliCommand(setup.data.cli_path, setup.data.cli_bundled)} login ${hubUrl}`} label="Befehl kopieren" />
              </li>
              <li>
                Ordner mit deinen Videos freigeben:{' '}
                <CodeLine value={`${cliCommand(setup.data.cli_path, setup.data.cli_bundled)} config allow-folder <ordner>`} label="Befehl kopieren" />
              </li>
              <li>Claude Desktop einrichten (Knopf unten) – oder für Claude Code:</li>
            </Steps>
            <CodeLine value={setup.data.claude_code_command} label="Befehl für Claude Code kopieren" />
          </>
        )}
        <div className="flex flex-wrap gap-2">
          <Button variant="primary" disabled={!setup.data?.cli_path || plan.isPending} onClick={() => plan.mutate()}>
            {plan.isPending ? <Spinner /> : <MonitorCog />}
            Für Claude Desktop einrichten
          </Button>
          <Button onClick={() => void setup.refetch()} disabled={setup.isFetching}>
            <RefreshCw />
            Erneut prüfen
          </Button>
        </div>
        {setup.data?.desktop_config_path && (
          <span className="truncate text-micro text-muted" title={setup.data.desktop_config_path}>
            Konfiguration: {setup.data.desktop_config_path}
          </span>
        )}
      </CardBody>
      {preview && (
        <Dialog
          open
          onOpenChange={(o) => !o && setPreview(null)}
          title="Claude Desktop einrichten?"
          description="Fanout wird in die Konfiguration von Claude Desktop eingetragen. Andere Einträge bleiben erhalten, die alte Datei wird gesichert."
          className="w-[640px]"
          footer={
            <>
              <Button onClick={() => setPreview(null)}>Abbrechen</Button>
              <Button variant="primary" disabled={install.isPending} onClick={() => install.mutate()}>
                {install.isPending ? <Spinner /> : <KeyRound />}
                Eintragen
              </Button>
            </>
          }
        >
          <div className="flex flex-col gap-2">
            <span className="truncate text-xs text-muted" title={preview.config_path}>
              {preview.config_path}
            </span>
            <pre className="m-0 max-h-[50vh] overflow-auto rounded-sm bg-surface-sunken p-2.5 font-mono text-micro">
              {preview.diff.split('\n').map((line, i) => (
                <div key={i} className={line.startsWith('+') ? 'text-success' : line.startsWith('-') ? 'text-danger' : undefined}>
                  {line || ' '}
                </div>
              ))}
            </pre>
          </div>
        </Dialog>
      )}
    </Card>
  );
}
