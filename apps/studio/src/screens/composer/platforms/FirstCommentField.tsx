/** "Erster Kommentar" per target (YouTube, Instagram) and its result after publishing. */
import { formatRelative } from '@fanout/ui/format';
import { Badge } from '@fanout/ui/components/badge';
import { Textarea } from '@fanout/ui/components/input';
import { useId } from 'react';
import { FieldHead } from '../../../components/ui';
import type { PostKind, Target } from '../../../lib/hub';
import type { Draft, TargetDraft } from '../draft';
import { FIRST_COMMENT_MAX } from '../formats/rules';

export function FirstCommentField({
  target,
  kind,
  update,
  readOnly,
}: {
  target: TargetDraft;
  kind: PostKind;
  update: (fn: (d: Draft) => Draft) => void;
  readOnly: boolean;
}) {
  const id = useId();
  const platform = target.channel.platform;
  if (kind === 'youtube_community') return null;
  if (platform === 'tiktok')
    return (
      <div className="flex flex-col gap-1">
        <FieldHead label="Erster Kommentar" />
        <p className="text-xs text-muted">Bei TikTok nicht möglich – TikTok lässt keine Kommentare über Fanout zu. Den Kommentar bitte in der App selbst schreiben.</p>
      </div>
    );
  const max = FIRST_COMMENT_MAX[platform] ?? 2200;
  const value = (target.options as { first_comment?: string | null }).first_comment ?? '';
  const set = (text: string) =>
    update((d) => {
      const t = d.targets[target.channel.id];
      if (!t) return d;
      return { ...d, targets: { ...d.targets, [target.channel.id]: { ...t, options: { ...t.options, first_comment: text } as TargetDraft['options'] } } };
    });
  return (
    <div className="flex flex-col gap-1.5">
      <FieldHead label="Erster Kommentar (optional)" htmlFor={id} hint={platform === 'youtube' ? 'comments.insert' : 'POST /{media-id}/comments'} />
      <Textarea
        id={id}
        rows={2}
        value={value}
        readOnly={readOnly}
        placeholder="Wird direkt nach dem Veröffentlichen als Kanal gepostet – z. B. ein Link oder eine Frage an die Community."
        onChange={(e) => set(e.target.value)}
      />
      <span className={value.length > max ? 'text-xs text-danger' : 'text-xs text-muted'}>
        {value.length.toLocaleString('de-DE')} / {max.toLocaleString('de-DE')} Zeichen
        {platform === 'instagram' && ' · braucht die Kommentar-Berechtigung des Kanals'}
      </span>
    </div>
  );
}

/** One line in the publish overview: what happened with the first comment. */
export function FirstCommentStatus({ target }: { target: Target }) {
  const fc = target.first_comment;
  if (!fc) return null;
  return (
    <p className="flex items-center gap-2 text-xs">
      <span className="text-muted">Erster Kommentar:</span>
      {fc.status === 'pending' && <Badge tone="accent">wird gepostet</Badge>}
      {fc.status === 'done' && (
        <>
          <Badge tone="success">gepostet</Badge>
          {fc.at && <span className="text-muted">{formatRelative(fc.at)}</span>}
        </>
      )}
      {fc.status === 'failed' && (
        <>
          <Badge tone="danger">fehlgeschlagen</Badge>
          {fc.error && <span className="text-danger">{fc.error}</span>}
        </>
      )}
    </p>
  );
}
