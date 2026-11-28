import { Badge } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { PlatformDot, Segmented } from '@fanout/ui/components/misc';
import { EmptyState, ErrorState, LoadingState, Skeleton, Spinner } from '@fanout/ui/components/state';
import { Table, Td, Th } from '@fanout/ui/components/table';
import { useToast } from '@fanout/ui/components/toast';
import { cn } from '@fanout/ui/cn';
import { formatAbsolute, formatBytes, formatDay, formatNumber, formatShortDateTime, formatTime } from '@fanout/ui/format';
import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { ListChecks, RefreshCw, RotateCcw } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { api, type Job, type JobStatus, keys } from '../api';
import { Page } from '../components/AppShell';
import { PageHeader } from '../components/common';
import { JOB_STATUS, jobKindLabel } from '../labels';
import { Link } from '../router';
import { AuditText } from './AuditPage';

const REFRESH_MS = 10_000;

type Filter = JobStatus | 'all';

/** Filter labels are the badge labels. */
const FILTERS: { value: Filter; label: string }[] = [
  { value: 'all', label: 'Alle' },
  ...(['queued', 'running', 'done', 'failed'] as const).map((value) => ({ value, label: JOB_STATUS[value].label })),
];

function Kpi({ label, value, sub, valueClass }: { label: string; value: ReactNode; sub?: ReactNode; valueClass?: string }) {
  return (
    <div className="flex flex-col gap-1 rounded-md border border-line bg-surface p-3.5">
      <span className="text-xs text-muted">{label}</span>
      <span className={cn('text-2xl font-semibold tracking-[-0.01em]', valueClass)}>{value}</span>
      {sub && <span className="text-xs text-muted">{sub}</span>}
    </div>
  );
}

function KpiSkeleton({ label }: { label: string }) {
  return (
    <div className="flex flex-col gap-1 rounded-md border border-line bg-surface p-3.5" aria-busy="true">
      <span className="text-xs text-muted">{label}</span>
      <Skeleton className="my-1 h-6 w-20" />
      <Skeleton className="h-3 w-32" />
    </div>
  );
}

const KPI_LABELS = ['Wartende Jobs', 'Fehlgeschlagen (24 h)', 'Objektspeicher', 'Datenbank'];

export function SystemPage() {
  const [filter, setFilter] = useState<Filter>('all');
  const system = useQuery({ queryKey: keys.system, queryFn: api.system, refetchInterval: REFRESH_MS });
  const jobs = useQuery({
    queryKey: keys.jobs(filter),
    queryFn: () => api.jobs(filter === 'all' ? undefined : filter),
    refetchInterval: REFRESH_MS,
    // Keep the previous rows while another filter loads – no flash of an empty table.
    placeholderData: keepPreviousData,
  });
  const audit = useQuery({ queryKey: keys.audit(8), queryFn: () => api.audit({ limit: 8 }), refetchInterval: REFRESH_MS });

  const s = system.data;

  return (
    <Page>
      <PageHeader
        title="System & Jobs"
        actions={
          <span className="flex items-center gap-2 font-mono text-xs text-muted">
            {s && <>Hub v{s.version} · </>}
            <span className="inline-flex items-center gap-1">
              <RefreshCw aria-hidden="true" className={cn('size-3', (system.isFetching || jobs.isFetching) && 'animate-spin')} />
              aktualisiert alle 10 s
            </span>
          </span>
        }
      />

      {system.isError ? (
        <div className="rounded-md border border-line bg-surface">
          <ErrorState error={system.error} onRetry={() => void system.refetch()} />
        </div>
      ) : !s ? (
        <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3">
          {KPI_LABELS.map((label) => (
            <KpiSkeleton key={label} label={label} />
          ))}
        </div>
      ) : (
        <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3">
          <Kpi label="Wartende Jobs" value={formatNumber(s.jobs.queued)} sub={`${formatNumber(s.jobs.running)} laufen gerade`} />
          <Kpi
            label="Fehlgeschlagen (24 h)"
            value={formatNumber(s.jobs.failed_24h)}
            valueClass={s.jobs.failed_24h > 0 ? 'text-danger' : undefined}
            sub={s.jobs.failed_24h > 0 ? 'Details in der Warteschlange' : 'keine Fehler'}
          />
          <Kpi
            label="Objektspeicher"
            value={formatBytes(s.media_bytes + s.asset_bytes)}
            sub={`Videos ${formatBytes(s.media_bytes)} · Assets ${formatBytes(s.asset_bytes)}`}
          />
          <Kpi label="Datenbank" value={formatBytes(s.db_bytes)} sub="PostgreSQL" />
        </div>
      )}

      <div className="grid gap-4 xl:grid-cols-[minmax(0,1.65fr)_minmax(0,1fr)]">
        <section className="min-w-0 self-start overflow-hidden rounded-md border border-line bg-surface" aria-labelledby="jobs-title">
          <div className="flex flex-wrap items-center gap-2.5 px-3.5 py-3">
            <h2 id="jobs-title" className="text-title font-semibold">
              Job-Warteschlange
            </h2>
            {jobs.data && <span className="text-xs text-muted">{jobs.data.length}</span>}
            {jobs.isPlaceholderData && <Spinner className="text-muted" label="Filter wird geladen" />}
            <div className="ml-auto">
              <Segmented name="job-status" label="Jobs nach Status filtern" value={filter} onChange={setFilter} options={FILTERS} />
            </div>
          </div>
          <div className={cn('border-t border-line transition-opacity', jobs.isPlaceholderData && 'opacity-60')}>
            {jobs.isPending ? (
              <LoadingState label="Jobs werden geladen…" />
            ) : jobs.isError ? (
              <ErrorState error={jobs.error} onRetry={() => void jobs.refetch()} />
            ) : jobs.data.length === 0 ? (
              <EmptyState
                icon={<ListChecks />}
                title={filter === 'all' ? 'Keine Jobs' : 'Keine Jobs mit diesem Status'}
                description="Jobs entstehen, wenn Beiträge geplant werden oder Wartungsaufgaben anstehen."
              />
            ) : (
              <div className="overflow-x-auto">
                <Table>
                  <thead>
                    <tr>
                      <Th>Job</Th>
                      <Th>Post</Th>
                      <Th>Kanal</Th>
                      <Th>Fällig</Th>
                      <Th>Status</Th>
                      <Th className="text-right">Versuche</Th>
                      <Th>
                        <span className="sr-only">Aktionen</span>
                      </Th>
                    </tr>
                  </thead>
                  <tbody className="[&>tr:first-child>td]:border-t-0">
                    {jobs.data.map((job) => (
                      <JobRow key={job.id} job={job} />
                    ))}
                  </tbody>
                </Table>
              </div>
            )}
          </div>
        </section>

        <section className="min-w-0 self-start rounded-md border border-line bg-surface" aria-labelledby="audit-preview">
          <div className="flex items-center gap-2.5 px-3.5 py-3">
            <h2 id="audit-preview" className="text-title font-semibold">
              Audit-Log
            </h2>
            <Link to="/audit" className="ml-auto text-ui font-medium text-primary hover:underline">
              Alle anzeigen
            </Link>
          </div>
          {audit.isPending ? (
            <LoadingState className="border-t border-line py-6" />
          ) : audit.isError ? (
            <ErrorState className="border-t border-line" error={audit.error} onRetry={() => void audit.refetch()} />
          ) : audit.data.length === 0 ? (
            <p className="border-t border-line px-3.5 py-3 text-xs text-muted">Noch keine Einträge.</p>
          ) : (
            <ol>
              {audit.data.map((e) => (
                <li key={e.id} className="grid grid-cols-[52px_minmax(0,1fr)] gap-2.5 border-t border-line px-3.5 py-[9px] text-ui">
                  <time dateTime={e.at} className="font-mono text-xs text-muted" title={formatAbsolute(e.at)}>
                    {isToday(e.at) ? formatTime(e.at) : formatDay(e.at)}
                  </time>
                  <AuditText entry={e} />
                </li>
              ))}
            </ol>
          )}
        </section>
      </div>
    </Page>
  );
}

function isToday(iso: string) {
  const d = new Date(iso);
  const now = new Date();
  return d.toDateString() === now.toDateString();
}

function JobRow({ job }: { job: Job }) {
  const toast = useToast();
  const queryClient = useQueryClient();
  const status = JOB_STATUS[job.status];
  const retry = useMutation({
    mutationFn: () => api.retryJob(job.id),
    onSuccess: async () => {
      toast.success('Job wird erneut versucht.');
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: keys.jobsAll }),
        queryClient.invalidateQueries({ queryKey: keys.system }),
      ]);
    },
    onError: (e) => toast.error('Job konnte nicht neu gestartet werden', e),
  });

  return (
    <tr className="align-top">
      <Td>
        <span className="whitespace-nowrap" title={job.kind}>
          {jobKindLabel(job.kind)}
        </span>
      </Td>
      <Td className="max-w-[240px]">
        {job.post ? <span className="line-clamp-2">{job.post.title}</span> : <span className="text-muted">—</span>}
      </Td>
      <Td className="whitespace-nowrap">
        {job.channel ? <PlatformDot platform={job.channel.platform} label={job.channel.display_name} /> : <span className="text-muted">alle</span>}
      </Td>
      <Td className="whitespace-nowrap font-mono text-xs">
        <time dateTime={job.run_at} title={formatAbsolute(job.run_at)}>
          {formatShortDateTime(job.run_at)}
        </time>
      </Td>
      <Td>
        <div className="flex flex-col items-start gap-1">
          <Badge tone={status.tone}>{status.label}</Badge>
          {job.last_error && (
            <span className="line-clamp-2 max-w-[280px] text-xs text-danger" title={job.last_error}>
              {job.last_error}
            </span>
          )}
        </div>
      </Td>
      <Td className="text-right font-mono text-xs">{job.attempts}</Td>
      <Td className="text-right">
        {job.status === 'failed' && (
          <Button size="sm" disabled={retry.isPending} onClick={() => retry.mutate()} aria-label={`Job „${jobKindLabel(job.kind)}“ erneut versuchen`}>
            {retry.isPending ? <Spinner className="size-3.5" /> : <RotateCcw aria-hidden="true" className="size-3.5!" />}
            Wiederholen
          </Button>
        )}
      </Td>
    </tr>
  );
}
