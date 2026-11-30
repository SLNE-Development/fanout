import { Badge } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { EmptyState, ErrorState, InlineError, LoadingState, Spinner } from '@fanout/ui/components/state';
import { RelativeTime } from '@fanout/ui/components/time';
import { Table, Td, Th } from '@fanout/ui/components/table';
import { useInfiniteQuery } from '@tanstack/react-query';
import { BookText } from 'lucide-react';
import { useMemo, useState } from 'react';
import { api, type AuditEntry, keys } from '../api';
import { Page } from '../components/AppShell';
import { formatAbsolute, formatDateTime, formatNumber } from '@fanout/ui/format';
import { PageHeader, SearchInput } from '../components/common';
import { auditActionLabel } from '../labels';

const PAGE_SIZE = 100;

/** Marks entries made by an agent (agent token, MCP) or through a personal access token. */
export function ActorKindBadge({ entry }: { entry: AuditEntry }) {
  if (entry.actor_kind === 'agent')
    return (
      <Badge tone="accent" title="Über einen Assistenten (Agent-Token oder MCP-Verbindung) ausgeführt">
        Assistent
      </Badge>
    );
  if (entry.actor_kind === 'human')
    return (
      <Badge tone="muted" title="Mit einem persönlichen Zugangstoken (Skript oder CLI) ausgeführt">
        Token
      </Badge>
    );
  return null;
}

/** "Lena Hoffmann hat einen Post geplant · Winter-Drop Teaser" – used here and in the System preview. */
export function AuditText({ entry }: { entry: AuditEntry }) {
  return (
    <span className="min-w-0">
      <b className="font-semibold">{entry.actor ? entry.actor.name : 'System'}</b>{' '}
      {entry.actor_kind === 'agent' || entry.actor_kind === 'human' ? (
        <>
          <ActorKindBadge entry={entry} />{' '}
        </>
      ) : null}
      <span className="text-muted" title={entry.action}>
        {auditActionLabel(entry.action)}
      </span>
      {entry.target && <span className="break-words"> · {entry.target}</span>}
    </span>
  );
}

function hasDetail(detail: unknown) {
  if (detail === null || detail === undefined) return false;
  if (typeof detail === 'object' && Object.keys(detail as object).length === 0) return false;
  return true;
}

export function AuditPage() {
  const [query, setQuery] = useState('');
  const audit = useInfiniteQuery({
    queryKey: keys.auditList,
    queryFn: ({ pageParam }) => api.audit({ before_id: pageParam, limit: PAGE_SIZE }),
    initialPageParam: undefined as number | undefined,
    getNextPageParam: (last) => (last.length < PAGE_SIZE ? undefined : last[last.length - 1]?.id),
  });

  const entries = useMemo(() => audit.data?.pages.flat() ?? [], [audit.data]);
  const q = query.trim().toLowerCase();
  const visible = q
    ? entries.filter((e) =>
        [e.actor?.name, e.actor?.email, e.action, auditActionLabel(e.action), e.target, JSON.stringify(e.detail)].some((v) => v?.toLowerCase().includes(q)),
      )
    : entries;

  return (
    <Page>
      <PageHeader
        title="Audit-Log"
        count={audit.data ? entries.length : undefined}
        description="Wer hat wann was geändert – neueste Einträge zuerst."
      />

      <SearchInput value={query} onChange={setQuery} placeholder="Geladene Einträge durchsuchen…" label="Audit-Log durchsuchen" />

      <div className="overflow-hidden rounded-md border border-line bg-surface">
        {audit.isPending ? (
          <LoadingState label="Audit-Log wird geladen…" />
        ) : !audit.data ? (
          <ErrorState error={audit.error} onRetry={() => void audit.refetch()} />
        ) : visible.length === 0 ? (
          <EmptyState
            icon={<BookText />}
            title={entries.length === 0 ? 'Noch keine Einträge' : 'Keine Treffer'}
            description={entries.length === 0 ? 'Sobald jemand im Hub etwas ändert, erscheint es hier.' : 'Die Suche betrifft nur bereits geladene Einträge.'}
          />
        ) : (
          <div className="overflow-x-auto">
            <Table>
              <thead>
                <tr>
                  <Th>Zeit</Th>
                  <Th>Akteur</Th>
                  <Th>Aktion</Th>
                  <Th>Ziel</Th>
                  <Th>Details</Th>
                </tr>
              </thead>
              <tbody className="[&>tr:first-child>td]:border-t-0">
                {visible.map((e) => (
                  <tr key={e.id} className="align-top">
                    <Td className="whitespace-nowrap text-xs text-muted">
                      <time dateTime={e.at} title={formatAbsolute(e.at)} className="font-mono">
                        {formatDateTime(e.at)}
                      </time>
                      <div>
                        <RelativeTime value={e.at} />
                      </div>
                    </Td>
                    <Td>
                      {e.actor ? (
                        <div className="min-w-0">
                          <div className="flex items-center gap-1.5 font-semibold">
                            {e.actor.name}
                            <ActorKindBadge entry={e} />
                          </div>
                          <div className="text-xs text-muted">{e.actor.email}</div>
                        </div>
                      ) : (
                        <span className="font-semibold text-muted">System</span>
                      )}
                    </Td>
                    <Td className="whitespace-nowrap" title={e.action}>
                      {auditActionLabel(e.action)}
                    </Td>
                    <Td className="max-w-[260px] break-words">{e.target ?? <span className="text-muted">—</span>}</Td>
                    <Td className="max-w-[360px]">
                      {hasDetail(e.detail) ? (
                        <details>
                          <summary className="cursor-pointer text-xs text-primary">anzeigen</summary>
                          <pre className="mt-1.5 max-h-60 overflow-auto rounded-[5px] border border-line bg-surface-sunken p-2 font-mono text-micro whitespace-pre-wrap">
                            {JSON.stringify(e.detail, null, 2)}
                          </pre>
                        </details>
                      ) : (
                        <span className="text-muted">—</span>
                      )}
                    </Td>
                  </tr>
                ))}
              </tbody>
            </Table>
          </div>
        )}
      </div>

      {audit.data && (
        <div className="flex flex-col items-center gap-2">
          {audit.hasNextPage ? (
            <Button onClick={() => void audit.fetchNextPage()} disabled={audit.isFetchingNextPage}>
              {audit.isFetchingNextPage && <Spinner />}
              Mehr laden
            </Button>
          ) : (
            entries.length > 0 && <p className="text-xs text-muted">Alle {formatNumber(entries.length)} Einträge geladen.</p>
          )}
          <InlineError error={audit.isFetchNextPageError ? audit.error : null} />
        </div>
      )}
    </Page>
  );
}
