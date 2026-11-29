import { formatNumber } from '@fanout/ui/format';
import { ToggleChip } from '@fanout/ui/components/chip';
import { Button } from '@fanout/ui/components/button';
import { Card, CardBody, CardHeader } from '@fanout/ui/components/card';
import { Dialog } from '@fanout/ui/components/dialog';
import { Combobox } from '@fanout/ui/components/combobox';
import { Field, Input, Textarea } from '@fanout/ui/components/input';
import { cn } from '@fanout/ui/cn';
import { useMutation, useQuery } from '@tanstack/react-query';
import { ChevronDown, FileText, Plus } from 'lucide-react';
import { useId, useRef, useState } from 'react';
import { ActionMenu } from '@fanout/ui/components/action-menu';
import { FieldHead, PlatformIcon, SwitchField } from '../../components/ui';
import { INSTAGRAM_MAX_HASHTAGS, TEXT_LIMIT, TITLE_LIMIT } from '../../lib/constants';
import { hub, PLATFORMS, type Platform } from '../../lib/hub';
import { keys, queryClient } from '../../lib/query';
import { useToast } from '@fanout/ui/components/toast';
import type { Project } from '../../lib/project';
import { CaptionAssistantButton } from './ai/CaptionAssistant';
import { HashtagPicker } from './ai/HashtagPicker';
import { countHashtags, enabledTargets, type Draft } from './draft';

const HASHTAG_RE = /(^|\s)(#[\p{L}\p{N}_]+)/gu;

function hashtagsOf(text: string): string[] {
  return [...text.matchAll(HASHTAG_RE)].map((m) => m[2]!.toLowerCase());
}

function setHasAll(description: string, body: string): boolean {
  const present = new Set(hashtagsOf(description));
  const wanted = hashtagsOf(body);
  return wanted.length > 0 && wanted.every((t) => present.has(t));
}

function addSet(description: string, body: string): string {
  const present = new Set(hashtagsOf(description));
  const missing = body
    .split(/\s+/)
    .filter((t) => t.startsWith('#') && !present.has(t.toLowerCase()))
    .join(' ');
  if (!missing) return description;
  const trimmed = description.replace(/\s+$/, '');
  if (!trimmed) return missing;
  // Append to an existing trailing hashtag line, otherwise start a new paragraph.
  const lastLine = trimmed.split('\n').pop() ?? '';
  return /^(#[\p{L}\p{N}_]+\s*)+$/u.test(lastLine.trim()) ? `${trimmed} ${missing}` : `${trimmed}\n\n${missing}`;
}

function removeSet(description: string, body: string): string {
  const remove = new Set(hashtagsOf(body));
  return description
    .split('\n')
    .map((line) =>
      line
        .split(/(\s+)/)
        .filter((part) => !remove.has(part.toLowerCase()))
        .join('')
        .replace(/[ \t]{2,}/g, ' ')
        .trimEnd(),
    )
    .join('\n')
    .replace(/\n{3,}/g, '\n\n')
    .trimEnd();
}

export function Counter({ platform, length, hashtags }: { platform: Platform; length: number; hashtags?: number }) {
  const over = length > TEXT_LIMIT[platform] || (hashtags ?? 0) > INSTAGRAM_MAX_HASHTAGS;
  return (
    <span className={cn('inline-flex items-center gap-1.5 text-xs', over && 'text-danger')}>
      <PlatformIcon platform={platform} label />
      <span className={cn('font-mono', over && 'font-semibold')}>
        {formatNumber(length)} / {formatNumber(TEXT_LIMIT[platform])}
        {hashtags !== undefined && ` · ${hashtags} / ${INSTAGRAM_MAX_HASHTAGS} Hashtags`}
      </span>
    </span>
  );
}

export function TextSection({
  draft,
  update,
  readOnly,
  campaigns,
  canWriteTemplates,
  project = null,
}: {
  draft: Draft;
  update: (fn: (d: Draft) => Draft) => void;
  readOnly: boolean;
  campaigns: string[];
  canWriteTemplates: boolean;
  /** Editor project (its subtitles feed the AI suggestions). */
  project?: Project | null;
}) {
  const ids = { title: useId(), desc: useId(), campaign: useId(), setName: useId(), setBody: useId() };
  // Last caret position in the description, so "Vorlage einfügen" (which takes focus) inserts there.
  const caret = useRef<{ start: number; end: number } | null>(null);
  const { toast, fail } = useToast();
  const templates = useQuery({ queryKey: keys.templates, queryFn: hub.templates });
  const [newSet, setNewSet] = useState<{ name: string; body: string } | null>(null);

  const createSet = useMutation({
    mutationFn: (input: { name: string; body: string }) => hub.createTemplate({ kind: 'hashtags', ...input }),
    onSuccess: (tpl) => {
      void queryClient.invalidateQueries({ queryKey: keys.templates });
      update((d) => ({ ...d, description: addSet(d.description, tpl.body) }));
      setNewSet(null);
      toast({ tone: 'success', title: 'Hashtag-Set angelegt', description: tpl.name });
    },
    onError: (err) => fail('Hashtag-Set konnte nicht angelegt werden', err),
  });

  const textTemplates = templates.data?.filter((t) => t.kind === 'text') ?? [];
  const hashtagSets = templates.data?.filter((t) => t.kind === 'hashtags') ?? [];
  const activePlatforms = [...new Set(enabledTargets(draft).map((t) => t.channel.platform))];
  const counterPlatforms = activePlatforms.length > 0 ? PLATFORMS.filter((p) => activePlatforms.includes(p)) : PLATFORMS;
  const length = draft.description.length;

  const insertTemplate = (id: string) => {
    const tpl = textTemplates.find((t) => t.id === id);
    if (!tpl) return;
    const at = caret.current;
    update((d) => {
      if (!d.description.trim()) return { ...d, description: tpl.body };
      if (at && at.end <= d.description.length) {
        return { ...d, description: d.description.slice(0, at.start) + tpl.body + d.description.slice(at.end) };
      }
      return { ...d, description: `${d.description.replace(/\s+$/, '')}\n\n${tpl.body}` };
    });
    caret.current = null;
  };

  return (
    <Card id="sec-text" aria-labelledby="sec-text-title">
      <CardHeader
        title={<span id="sec-text-title">Texte</span>}
        actions={
          !readOnly && (
            <div className="flex items-center gap-1.5">
              <CaptionAssistantButton draft={draft} update={update} project={project} />
              {textTemplates.length > 0 && (
                <ActionMenu
                  label="Text-Vorlage einfügen"
                  triggerClassName="inline-flex h-7 w-auto gap-1.5 border-line bg-surface-raised px-2.5 text-ui font-medium hover:border-line-strong [&_svg]:size-3.5"
                  trigger={
                    <>
                      <FileText aria-hidden="true" />
                      Vorlage einfügen
                      <ChevronDown aria-hidden="true" />
                    </>
                  }
                  items={textTemplates.map((t) => ({ label: t.name, onSelect: () => insertTemplate(t.id) }))}
                />
              )}
            </div>
          )
        }
      />
      <CardBody className="flex flex-col gap-4">
        <div className="grid grid-cols-[minmax(0,2fr)_minmax(0,1fr)] gap-4">
          <div className="flex flex-col gap-1.5">
            <FieldHead
              label="Titel"
              htmlFor={ids.title}
              note="nur YouTube"
              hint="YouTube: snippet.title"
              counter={`${draft.title.length} / ${TITLE_LIMIT}`}
              over={draft.title.length > TITLE_LIMIT}
            />
            <Input
              id={ids.title}
              value={draft.title}
              readOnly={readOnly}
              aria-invalid={draft.title.length > TITLE_LIMIT || undefined}
              onChange={(e) => update((d) => ({ ...d, title: e.target.value }))}
            />
          </div>
          <Field label="Kampagne" htmlFor={ids.campaign}>
            <Combobox
              id={ids.campaign}
              value={draft.campaign}
              suggestions={campaigns}
              readOnly={readOnly}
              placeholder="ohne Kampagne"
              emptyText="Neue Kampagne – wird beim Speichern angelegt"
              onChange={(campaign) => update((d) => ({ ...d, campaign }))}
            />
          </Field>
        </div>
        <div className="flex flex-col gap-1.5">
          <FieldHead label="Beschreibung / Caption" htmlFor={ids.desc} hint="YouTube: snippet.description · TikTok: post_info.title · Instagram: caption" />
          <Textarea
            id={ids.desc}
            rows={7}
            value={draft.description}
            readOnly={readOnly}
            onChange={(e) => update((d) => ({ ...d, description: e.target.value }))}
            onSelect={(e) => (caret.current = { start: e.currentTarget.selectionStart, end: e.currentTarget.selectionEnd })}
          />
          <div className="flex flex-wrap gap-4" aria-label="Zeichen pro Plattform">
            {counterPlatforms.map((p) => (
              <Counter key={p} platform={p} length={length} hashtags={p === 'instagram' ? countHashtags(draft.description) : undefined} />
            ))}
          </div>
        </div>
        {(hashtagSets.length > 0 || (canWriteTemplates && !readOnly)) && (
          <div className="flex flex-col gap-1.5">
            <span className="text-ui font-semibold">Hashtag-Sets</span>
            <div className="flex flex-wrap gap-1.5" role="group" aria-label="Hashtag-Sets">
              {hashtagSets.map((set) => {
                const on = setHasAll(draft.description, set.body);
                return (
                  <ToggleChip
                    key={set.id}
                    pressed={on}
                    disabled={readOnly}
                    title={set.body}
                    onClick={() => update((d) => ({ ...d, description: on ? removeSet(d.description, set.body) : addSet(d.description, set.body) }))}
                  >
                    {set.name}
                  </ToggleChip>
                );
              })}
              {canWriteTemplates && !readOnly && (
                <Button size="sm" className="rounded-full font-normal" onClick={() => setNewSet({ name: '', body: hashtagsOf(draft.description).join(' ') })}>
                  <Plus aria-hidden="true" />
                  Set anlegen
                </Button>
              )}
            </div>
          </div>
        )}
        <HashtagPicker draft={draft} update={update} readOnly={readOnly} project={project} />
        <SwitchField
          label="Text pro Plattform anpassen"
          checked={draft.perPlatformText}
          disabled={readOnly}
          help={draft.perPlatformText ? 'an: Text je Kanal unter Plattform-Einstellungen' : 'aus: alle Kanäle bekommen denselben Text'}
          onChange={(on) =>
            update((d) => {
              if (!on) return { ...d, perPlatformText: false };
              const targets = Object.fromEntries(
                Object.entries(d.targets).map(([id, t]) => {
                  const o = t.options as { description?: string };
                  return [id, { ...t, options: { ...t.options, description: typeof o.description === 'string' ? o.description : d.description } }];
                }),
              );
              return { ...d, perPlatformText: true, targets };
            })
          }
        />
      </CardBody>

      <Dialog
        open={newSet !== null}
        onOpenChange={(o) => !o && setNewSet(null)}
        title="Hashtag-Set anlegen"
        footer={
          <>
            <Button onClick={() => setNewSet(null)}>Abbrechen</Button>
            <Button
              variant="primary"
              disabled={!newSet?.name.trim() || !newSet.body.trim() || createSet.isPending}
              onClick={() => newSet && createSet.mutate({ name: newSet.name.trim(), body: newSet.body.trim() })}
            >
              Anlegen
            </Button>
          </>
        }
      >
        <div className="flex flex-col gap-3">
          <Field label="Name" htmlFor={ids.setName}>
            <Input id={ids.setName} autoFocus value={newSet?.name ?? ''} onChange={(e) => setNewSet((s) => s && { ...s, name: e.target.value })} />
          </Field>
          <Field label="Hashtags" htmlFor={ids.setBody} help="Durch Leerzeichen getrennt, z. B. #winterdrop #behindthescenes">
            <Textarea id={ids.setBody} rows={3} value={newSet?.body ?? ''} onChange={(e) => setNewSet((s) => s && { ...s, body: e.target.value })} />
          </Field>
        </div>
      </Dialog>
    </Card>
  );
}
