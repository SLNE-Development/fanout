import { Button } from '@fanout/ui/components/button';
import { Card, CardHeader } from '@fanout/ui/components/card';
import { Input, NativeSelect, Textarea } from '@fanout/ui/components/input';
import { PlatformDot, Segmented } from '@fanout/ui/components/misc';
import { cn } from '@fanout/ui/cn';
import { useQuery } from '@tanstack/react-query';
import { open } from '@tauri-apps/plugin-dialog';
import { Captions, ChevronDown, Ellipsis, LoaderCircle, MapPin, Plus, RotateCcw, X } from 'lucide-react';
import { useId, useState, type ReactNode } from 'react';
import { ActionMenu } from '../../components/ActionMenu';
import { TagInput } from '../../components/TagInput';
import { FieldHead, Note, SwitchField } from '../../components/ui';
import {
  API_KEYS,
  CAPTION_EXTENSIONS,
  CAPTION_MAX_BYTES,
  INSTAGRAM_MAX_COLLABORATORS,
  LANGUAGES,
  TIKTOK_PRIVACY_LABELS,
  TITLE_LIMIT,
  YOUTUBE_CATEGORIES,
  YOUTUBE_PRIVACY,
  YOUTUBE_TAGS_LIMIT,
  defaultOptions,
} from '../../lib/constants';
import { formatDuration } from '../../lib/format';
import { errorMessage, files, hub, type Cover, type InstagramOptions, type Media, type TikTokCreatorInfo, type TikTokOptions, type YouTubeOptions } from '../../lib/hub';
import { fileName } from '../../lib/media';
import { keys } from '../../lib/query';
import { useToast } from '../../lib/toast';
import { useUploads } from '../../lib/uploads';
import { Counter } from './TextSection';
import { countHashtags, enabledTargets, youtubeTagsLength, type Draft, type TargetDraft } from './draft';

type FormProps<O> = {
  target: TargetDraft;
  options: O;
  set: (patch: Partial<O>) => void;
  draft: Draft;
  readOnly: boolean;
};

export function PlatformSection({
  draft,
  update,
  readOnly,
  creatorInfo,
}: {
  draft: Draft;
  update: (fn: (d: Draft) => Draft) => void;
  readOnly: boolean;
  creatorInfo: Record<string, { data?: TikTokCreatorInfo; error: unknown; loading: boolean; refetch: () => void }>;
}) {
  const targets = enabledTargets(draft);
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());

  const setOptions = (channelId: string, patch: object) =>
    update((d) => {
      const t = d.targets[channelId];
      if (!t) return d;
      return { ...d, targets: { ...d.targets, [channelId]: { ...t, options: { ...t.options, ...patch } as TargetDraft['options'] } } };
    });

  const reset = (t: TargetDraft) =>
    update((d) => {
      const desc = (t.options as { description?: string }).description;
      const options = { ...defaultOptions(t.channel.platform), ...(d.perPlatformText && desc !== undefined ? { description: desc } : {}) };
      return { ...d, targets: { ...d.targets, [t.channel.id]: { ...t, options } } };
    });

  return (
    <Card id="sec-platforms" aria-labelledby="sec-platforms-title">
      <CardHeader title={<span id="sec-platforms-title">Plattform-Einstellungen</span>} meta="nur was die jeweilige API kann" />
      {targets.length === 0 && <p className="border-t border-line px-3.5 py-4 text-xs text-muted">Wähle oben mindestens einen Kanal.</p>}
      {targets.map((t) => {
        const open = !collapsed.has(t.channel.id);
        const bodyId = `acc-${t.channel.id}`;
        const props = { target: t, draft, readOnly };
        return (
          <div key={t.channel.id} id={`sec-platform-${t.channel.id}`}>
            <div className="flex items-center gap-2.5 border-t border-line px-3.5 py-1.5">
              <button
                type="button"
                aria-expanded={open}
                aria-controls={bodyId}
                onClick={() =>
                  setCollapsed((s) => {
                    const n = new Set(s);
                    if (open) n.add(t.channel.id);
                    else n.delete(t.channel.id);
                    return n;
                  })
                }
                className="flex h-8 min-w-0 flex-1 cursor-pointer items-center gap-2.5 border-0 bg-transparent p-0 text-left text-text"
              >
                <ChevronDown aria-hidden="true" className={cn('size-4 shrink-0 transition-transform', !open && '-rotate-90')} />
                <PlatformDot platform={t.channel.platform} className="text-[13px] font-semibold" />
                <span className="truncate text-muted">{t.channel.display_name}</span>
              </button>
              <span className="font-mono text-[11px] text-muted">{API_KEYS[t.channel.platform]}</span>
              {!readOnly && (
                <ActionMenu
                  label={`Optionen für ${t.channel.display_name}`}
                  trigger={<Ellipsis />}
                  items={[{ label: 'Standardwerte wiederherstellen', icon: <RotateCcw />, onSelect: () => reset(t) }]}
                />
              )}
            </div>
            {open && (
              <div id={bodyId} className="flex flex-col gap-3.5 pt-1 pr-3.5 pb-4 pl-10">
                {t.channel.platform === 'youtube' && (
                  <YouTubeForm {...props} options={t.options as YouTubeOptions} set={(p) => setOptions(t.channel.id, p)} />
                )}
                {t.channel.platform === 'tiktok' && (
                  <TikTokForm
                    {...props}
                    options={t.options as TikTokOptions}
                    set={(p) => setOptions(t.channel.id, p)}
                    info={creatorInfo[t.channel.id]}
                  />
                )}
                {t.channel.platform === 'instagram' && (
                  <InstagramForm {...props} options={t.options as InstagramOptions} set={(p) => setOptions(t.channel.id, p)} />
                )}
              </div>
            )}
          </div>
        );
      })}
    </Card>
  );
}

function Grid({ cols = 2, className, children }: { cols?: 2 | 3; className?: string; children: ReactNode }) {
  return <div className={cn('grid gap-x-4 gap-y-3.5', cols === 2 ? 'grid-cols-2' : 'grid-cols-3', className)}>{children}</div>;
}

function SelectField({
  label,
  hint,
  value,
  onChange,
  disabled,
  children,
  help,
}: {
  label: string;
  hint?: string;
  value: string;
  onChange: (v: string) => void;
  disabled?: boolean;
  children: ReactNode;
  help?: ReactNode;
}) {
  const id = useId();
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <FieldHead label={label} htmlFor={id} hint={hint} />
      <NativeSelect id={id} value={value} disabled={disabled} onChange={(e) => onChange(e.target.value)}>
        {children}
      </NativeSelect>
      {help && <span className="text-xs text-muted">{help}</span>}
    </div>
  );
}

function TextOverride({ draft, target, options, set, readOnly }: FormProps<{ description?: string }>) {
  const id = useId();
  if (!draft.perPlatformText) return null;
  const text = options.description ?? draft.description;
  const platform = target.channel.platform;
  return (
    <div className="flex flex-col gap-1.5">
      <FieldHead label={`Text für ${target.channel.display_name}`} htmlFor={id} hint="description" />
      <Textarea id={id} rows={5} value={text} readOnly={readOnly} onChange={(e) => set({ description: e.target.value })} />
      <Counter platform={platform} length={text.length} hashtags={platform === 'instagram' ? countHashtags(text) : undefined} />
    </div>
  );
}

// ---------------------------------------------------------------------------------------------------------
// YouTube
// ---------------------------------------------------------------------------------------------------------

function YouTubeForm(props: FormProps<YouTubeOptions>) {
  const { target, options, set, readOnly, draft } = props;
  const ids = { title: useId(), tags: useId() };
  const playlists = useQuery({
    queryKey: keys.playlists(target.channel.id),
    queryFn: () => hub.youtubePlaylists(target.channel.id),
    staleTime: 5 * 60_000,
  });
  const tagsLength = youtubeTagsLength(options.tags);

  return (
    <>
      <Grid>
        <SelectField label="Sichtbarkeit nach Freischaltung" hint="status.privacyStatus" value={options.privacy} disabled={readOnly} onChange={(v) => set({ privacy: v as YouTubeOptions['privacy'] })}>
          {YOUTUBE_PRIVACY.map((p) => (
            <option key={p.value} value={p.value}>
              {p.label}
            </option>
          ))}
        </SelectField>
        <SelectField label="Kategorie" hint="snippet.categoryId" value={options.category_id} disabled={readOnly} onChange={(v) => set({ category_id: v })}>
          {!YOUTUBE_CATEGORIES.some((c) => c.id === options.category_id) && <option value={options.category_id}>Kategorie {options.category_id}</option>}
          {YOUTUBE_CATEGORIES.map((c) => (
            <option key={c.id} value={c.id}>
              {c.label}
            </option>
          ))}
        </SelectField>
        <SelectField
          label="Playlist"
          hint="playlistItems"
          value={options.playlist_id ?? ''}
          disabled={readOnly || playlists.isPending}
          onChange={(v) => set({ playlist_id: v || null })}
          help={
            playlists.isPending ? (
              'Playlists werden von YouTube geladen…'
            ) : playlists.isError ? (
              <span className="text-danger">
                {errorMessage(playlists.error)}{' '}
                <button type="button" className="cursor-pointer border-0 bg-transparent p-0 text-primary underline" onClick={() => void playlists.refetch()}>
                  Erneut laden
                </button>
              </span>
            ) : undefined
          }
        >
          <option value="">Keine Playlist</option>
          {options.playlist_id && !playlists.data?.some((p) => p.id === options.playlist_id) && <option value={options.playlist_id}>Playlist {options.playlist_id}</option>}
          {playlists.data?.map((p) => (
            <option key={p.id} value={p.id}>
              {p.title}
            </option>
          ))}
        </SelectField>
        <SelectField label="Videosprache" hint="snippet.defaultLanguage" value={options.language ?? ''} disabled={readOnly} onChange={(v) => set({ language: v || null })}>
          <option value="">Keine Angabe</option>
          {LANGUAGES.map((l) => (
            <option key={l.code} value={l.code}>
              {l.label}
            </option>
          ))}
        </SelectField>
      </Grid>
      {draft.perPlatformText && (
        <div className="flex flex-col gap-1.5">
          <FieldHead
            label="Abweichender Titel"
            htmlFor={ids.title}
            hint="snippet.title"
            counter={`${(options.title ?? '').length} / ${TITLE_LIMIT}`}
            over={(options.title ?? '').length > TITLE_LIMIT}
          />
          <Input id={ids.title} value={options.title ?? ''} placeholder={draft.title} readOnly={readOnly} onChange={(e) => set({ title: e.target.value })} />
        </div>
      )}
      <TextOverride {...(props as unknown as FormProps<{ description?: string }>)} />
      <div className="flex flex-col gap-1.5">
        <FieldHead label="Tags" htmlFor={ids.tags} hint="snippet.tags" counter={`${tagsLength} / ${YOUTUBE_TAGS_LIMIT}`} over={tagsLength > YOUTUBE_TAGS_LIMIT} />
        <TagInput id={ids.tags} value={options.tags} onChange={(tags) => set({ tags })} disabled={readOnly} placeholder="Tag hinzufügen…" invalid={tagsLength > YOUTUBE_TAGS_LIMIT} />
      </div>
      <fieldset className="m-0 flex flex-col gap-1.5 border-0 p-0">
        <legend className="mb-1.5 flex items-baseline gap-2 p-0">
          <span className="text-[12.5px] font-semibold">Zielgruppe</span>
          <span className="font-mono text-[11px] text-muted">status.selfDeclaredMadeForKids</span>
        </legend>
        <div className="flex gap-5 text-xs">
          {[
            { value: true, label: 'Ja, speziell für Kinder' },
            { value: false, label: 'Nein, nicht speziell für Kinder' },
          ].map((o) => (
            <label key={String(o.value)} className="flex cursor-pointer items-center gap-2">
              <input
                type="radio"
                name={`kids-${target.channel.id}`}
                checked={options.made_for_kids === o.value}
                disabled={readOnly}
                onChange={() => set({ made_for_kids: o.value })}
                className="size-4 accent-[var(--accent)]"
              />
              {o.label}
            </label>
          ))}
        </div>
      </fieldset>
      <Grid className="gap-x-6 gap-y-2.5">
        <SwitchField label="Abonnenten benachrichtigen" hint="notifySubscribers" checked={options.notify_subscribers} disabled={readOnly} onChange={(v) => set({ notify_subscribers: v })} />
        <SwitchField label="Einbetten erlauben" hint="status.embeddable" checked={options.embeddable} disabled={readOnly} onChange={(v) => set({ embeddable: v })} />
        <SwitchField label="Likes öffentlich zeigen" hint="publicStatsViewable" checked={options.public_stats_viewable} disabled={readOnly} onChange={(v) => set({ public_stats_viewable: v })} />
        <SwitchField label="Bezahlte Produktplatzierung" hint="paidProductPlacement" checked={options.paid_product_placement} disabled={readOnly} onChange={(v) => set({ paid_product_placement: v })} />
        <SwitchField label="Veränderte / synthetische Inhalte" hint="containsSyntheticMedia" checked={options.contains_synthetic_media} disabled={readOnly} onChange={(v) => set({ contains_synthetic_media: v })} />
        <SwitchField
          label="Creative Commons statt Standardlizenz"
          hint="status.license"
          checked={options.license === 'creativeCommon'}
          disabled={readOnly}
          onChange={(v) => set({ license: v ? 'creativeCommon' : 'youtube' })}
        />
      </Grid>
      <CaptionsField options={options} set={set} readOnly={readOnly} />
    </>
  );
}

function guessLanguage(path: string, fallback: string): string {
  const name = fileName(path).toLowerCase();
  const match = name.match(/(?:^|[._-])([a-z]{2})(?:[._-]|\.(?:vtt|srt)$)/);
  const code = match?.[1];
  return code && LANGUAGES.some((l) => l.code === code) ? code : fallback;
}

function CaptionsField({ options, set, readOnly }: { options: YouTubeOptions; set: (p: Partial<YouTubeOptions>) => void; readOnly: boolean }) {
  const uploads = useUploads();
  const { fail } = useToast();
  const [busy, setBusy] = useState(false);

  const add = async () => {
    const picked = await open({ multiple: false, filters: [{ name: 'Untertitel', extensions: CAPTION_EXTENSIONS }] });
    if (typeof picked !== 'string') return;
    setBusy(true);
    try {
      if ((await files.size(picked)) > CAPTION_MAX_BYTES) {
        fail('Untertitel zu groß', new Error('YouTube akzeptiert Untertitel-Dateien bis 1 MB.'));
        return;
      }
      const media = await uploads.start<Media>({ kind: 'media', path: picked, query: { filename: fileName(picked) }, note: 'Untertitel' });
      const language = guessLanguage(picked, options.language || 'de');
      const label = LANGUAGES.find((l) => l.code === language)?.label ?? language;
      set({ captions: [...options.captions, { media_id: media.id, language, name: label }] });
    } catch (err) {
      fail('Untertitel konnten nicht hochgeladen werden', err);
    } finally {
      setBusy(false);
    }
  };

  const change = (index: number, patch: Partial<YouTubeOptions['captions'][number]>) =>
    set({ captions: options.captions.map((c, i) => (i === index ? { ...c, ...patch } : c)) });

  return (
    <div className="flex flex-col gap-1.5">
      <FieldHead label="Untertitel" hint="captions.insert" />
      {options.captions.map((c, i) => (
        <div key={c.media_id} className="flex items-center gap-2">
          <Captions aria-hidden="true" className="size-4 shrink-0 text-muted" />
          <NativeSelect aria-label="Sprache der Untertitel" className="w-40" value={c.language} disabled={readOnly} onChange={(e) => change(i, { language: e.target.value })}>
            {!LANGUAGES.some((l) => l.code === c.language) && <option value={c.language}>{c.language}</option>}
            {LANGUAGES.map((l) => (
              <option key={l.code} value={l.code}>
                {l.label}
              </option>
            ))}
          </NativeSelect>
          <Input aria-label="Name der Untertitelspur" className="max-w-60" value={c.name} readOnly={readOnly} onChange={(e) => change(i, { name: e.target.value })} />
          {!readOnly && (
            <Button variant="ghost" size="icon" aria-label={`Untertitel ${c.name} entfernen`} onClick={() => set({ captions: options.captions.filter((_, j) => j !== i) })}>
              <X />
            </Button>
          )}
        </div>
      ))}
      {!readOnly && (
        <div>
          <Button variant="ghost" onClick={() => void add()} disabled={busy}>
            {busy ? <LoaderCircle className="animate-spin" /> : <Plus />}
            {options.captions.length === 0 ? 'Untertitel hinzufügen (.vtt, .srt)' : 'Sprache hinzufügen'}
          </Button>
        </div>
      )}
      {readOnly && options.captions.length === 0 && <span className="text-xs text-muted">Keine Untertitel</span>}
    </div>
  );
}

// ---------------------------------------------------------------------------------------------------------
// TikTok
// ---------------------------------------------------------------------------------------------------------

function coverTimestamp(cover: Cover): string {
  if (cover?.kind === 'frame') return `${cover.time_ms} ms · aus Cover`;
  if (cover?.kind === 'image') return 'eigenes Bild – TikTok nutzt den ersten Frame';
  return 'Standard (erster Frame)';
}

function TikTokForm(props: FormProps<TikTokOptions> & { info?: { data?: TikTokCreatorInfo; error: unknown; loading: boolean; refetch: () => void } }) {
  const { options, set, readOnly, draft, info } = props;
  const data = info?.data;
  const coverId = useId();

  return (
    <>
      {info?.loading && <Note>Kontoeinstellungen werden live von TikTok geladen…</Note>}
      {info && !info.loading && !!info.error && (
        <Note tone="danger">
          <b>TikTok-Konto nicht abrufbar.</b> {errorMessage(info.error)}{' '}
          <button type="button" className="cursor-pointer border-0 bg-transparent p-0 text-primary underline" onClick={info.refetch}>
            Erneut laden
          </button>
        </Note>
      )}
      {data && (
        <Note>
          Konto <b>@{data.creator_username}</b> · Videos bis <b>{formatDuration(data.max_video_post_duration_sec * 1000)}</b>
          {(data.comment_disabled || data.duet_disabled || data.stitch_disabled) && ' · einige Interaktionen sind im Konto deaktiviert'}
        </Note>
      )}
      <Grid>
        <SelectField
          label="Wer darf es sehen?"
          hint="privacy_level"
          value={options.privacy_level}
          disabled={readOnly || !data}
          onChange={(v) => set({ privacy_level: v })}
          help="Optionen kommen live aus creator_info des Kontos."
        >
          <option value="">Bitte wählen…</option>
          {options.privacy_level && !data?.privacy_level_options.includes(options.privacy_level) && (
            <option value={options.privacy_level}>{TIKTOK_PRIVACY_LABELS[options.privacy_level] ?? options.privacy_level}</option>
          )}
          {data?.privacy_level_options.map((p) => (
            <option key={p} value={p}>
              {TIKTOK_PRIVACY_LABELS[p] ?? p}
            </option>
          ))}
        </SelectField>
        <div className="flex min-w-0 flex-col gap-1.5">
          <FieldHead label="Cover-Zeitpunkt" htmlFor={coverId} hint="video_cover_timestamp_ms" />
          <Input id={coverId} readOnly value={coverTimestamp(draft.cover)} className="font-mono text-muted" />
        </div>
      </Grid>
      <TextOverride {...(props as unknown as FormProps<{ description?: string }>)} />
      <Grid cols={3} className="gap-x-6 gap-y-2.5">
        <SwitchField
          label="Kommentare"
          hint="disable_comment"
          checked={!options.disable_comment && !data?.comment_disabled}
          disabled={readOnly || !!data?.comment_disabled}
          onChange={(v) => set({ disable_comment: !v })}
        />
        <SwitchField
          label="Duett"
          hint="disable_duet"
          checked={!options.disable_duet && !data?.duet_disabled}
          disabled={readOnly || !!data?.duet_disabled}
          onChange={(v) => set({ disable_duet: !v })}
        />
        <SwitchField
          label="Stitch"
          hint="disable_stitch"
          checked={!options.disable_stitch && !data?.stitch_disabled}
          disabled={readOnly || !!data?.stitch_disabled}
          onChange={(v) => set({ disable_stitch: !v })}
        />
      </Grid>
      <div className="flex flex-col gap-1.5">
        <span className="text-[12.5px] font-semibold">Kennzeichnung</span>
        <Grid cols={3} className="gap-x-6 gap-y-2.5">
          <SwitchField label="Eigene Marke" hint="brand_organic_toggle" checked={options.brand_organic_toggle} disabled={readOnly} onChange={(v) => set({ brand_organic_toggle: v })} />
          <SwitchField label="Branded Content" hint="brand_content_toggle" checked={options.brand_content_toggle} disabled={readOnly} onChange={(v) => set({ brand_content_toggle: v })} />
          <SwitchField label="KI-generiert" hint="is_aigc" checked={options.is_aigc} disabled={readOnly} onChange={(v) => set({ is_aigc: v })} />
        </Grid>
        {(options.brand_content_toggle || options.brand_organic_toggle) && (
          <span className="text-xs text-muted">
            TikTok zeigt den Hinweis „{options.brand_content_toggle ? 'Bezahlte Partnerschaft' : 'Werbeinhalt'}“ am Video.
          </span>
        )}
      </div>
    </>
  );
}

// ---------------------------------------------------------------------------------------------------------
// Instagram
// ---------------------------------------------------------------------------------------------------------

function stripAt(raw: string): string {
  return raw.trim().replace(/^@+/, '');
}

function InstagramForm(props: FormProps<InstagramOptions>) {
  const { options, set, readOnly } = props;
  const ids = { location: useId(), collab: useId(), tags: useId(), audio: useId() };
  const story = options.media_type === 'STORIES';
  return (
    <>
      <Grid>
        <div className="flex min-w-0 flex-col gap-1.5">
          <FieldHead label="Format" hint="media_type" />
          <Segmented
            name={`ig-type-${props.target.channel.id}`}
            label="Format"
            className={cn('self-start', readOnly && 'pointer-events-none opacity-60')}
            value={options.media_type}
            onChange={(v) => !readOnly && set({ media_type: v })}
            options={[
              { value: 'REELS', label: 'Reel' },
              { value: 'STORIES', label: 'Story' },
            ]}
          />
        </div>
        <div className="flex min-w-0 flex-col gap-1.5">
          <FieldHead label="Ort" htmlFor={ids.location} hint="location_id" />
          <div className="relative">
            <MapPin aria-hidden="true" className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-muted" />
            <Input
              id={ids.location}
              className="pl-7"
              value={options.location_id ?? ''}
              readOnly={readOnly}
              disabled={story}
              placeholder="Facebook-Orts-ID"
              onChange={(e) => set({ location_id: e.target.value.replace(/\D/g, '') || null })}
            />
          </div>
        </div>
        <div className="flex min-w-0 flex-col gap-1.5">
          <FieldHead label="Collaborators" htmlFor={ids.collab} hint={`collaborators · max. ${INSTAGRAM_MAX_COLLABORATORS}`} />
          <TagInput
            id={ids.collab}
            value={options.collaborators}
            onChange={(collaborators) => set({ collaborators })}
            max={INSTAGRAM_MAX_COLLABORATORS}
            normalize={stripAt}
            disabled={readOnly || story}
            placeholder="@benutzername"
          />
        </div>
        <div className="flex min-w-0 flex-col gap-1.5">
          <FieldHead label="Personen markieren" htmlFor={ids.tags} hint="user_tags" />
          <TagInput id={ids.tags} value={options.user_tags} onChange={(user_tags) => set({ user_tags })} normalize={stripAt} disabled={readOnly} placeholder="@benutzername" />
        </div>
        <div className="flex min-w-0 flex-col gap-1.5">
          <FieldHead label="Audio-Name" htmlFor={ids.audio} hint="audio_name" />
          <Input
            id={ids.audio}
            value={options.audio_name ?? ''}
            readOnly={readOnly}
            disabled={story}
            placeholder="Originalton"
            onChange={(e) => set({ audio_name: e.target.value || null })}
          />
        </div>
      </Grid>
      {!story && <TextOverride {...(props as unknown as FormProps<{ description?: string }>)} />}
      <Grid className="gap-x-6 gap-y-2.5">
        <SwitchField label="Auch im Feed teilen" hint="share_to_feed" checked={options.share_to_feed && !story} disabled={readOnly || story} onChange={(v) => set({ share_to_feed: v })} />
        <SwitchField
          label="Testreel – erst Nicht-Followern zeigen"
          hint="trial_params"
          checked={options.trial_reel && !story}
          disabled={readOnly || story}
          onChange={(v) => set({ trial_reel: v })}
        />
        <SwitchField label="KI-generiert" hint="is_ai_generated" checked={options.is_ai_generated} disabled={readOnly} onChange={(v) => set({ is_ai_generated: v })} />
      </Grid>
      {options.trial_reel && !story && (
        <Grid>
          <SelectField
            label="Nach dem Test"
            hint="trial_params.graduation_strategy"
            value={options.trial_graduation}
            disabled={readOnly}
            onChange={(v) => set({ trial_graduation: v as InstagramOptions['trial_graduation'] })}
          >
            <option value="MANUAL">Manuell übernehmen</option>
            <option value="SS_PERFORMANCE">Automatisch nach Performance</option>
          </SelectField>
        </Grid>
      )}
      {story && <span className="text-xs text-muted">Stories haben keine Caption, keinen Ort und keine Collaborators.</span>}
    </>
  );
}

