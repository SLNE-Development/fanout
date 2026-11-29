/** Creating drafts from planning data: a missing series slot (prefilled from the template) or an idea. */
import { useToast } from '@fanout/ui/components/toast';
import { useCallback } from 'react';
import { defaultOptions } from './constants';
import { hub, type PostInput } from './hub';
import type { Series, Slot } from './hub/planning';
import type { Idea } from './hub/community';
import { invalidatePosts } from './query';
import { useRouter } from './router';

/** Next episode number after the ones already planned. */
function nextEpisode(slots: Slot[] | undefined): number | null {
  const numbers = (slots ?? []).map((s) => s.post?.episode).filter((n): n is number => typeof n === 'number');
  return numbers.length > 0 ? Math.max(...numbers) + 1 : null;
}

export function useCreatePlannedPost() {
  const { navigate } = useRouter();
  const { fail, toast } = useToast();

  const create = useCallback(
    async (input: PostInput, success: string) => {
      try {
        const post = await hub.createPost(input);
        invalidatePosts();
        toast({ tone: 'success', title: success, description: post.title || undefined });
        await navigate({ name: 'composer', postId: post.id });
        return post;
      } catch (err) {
        fail('Entwurf konnte nicht angelegt werden', err);
        return null;
      }
    },
    [navigate, toast, fail],
  );

  const fromSlot = useCallback(
    async (series: Series, slot: Slot, allSlots?: Slot[]) => {
      const templates = await hub.templates().catch(() => []);
      const template = series.template_id ? templates.find((t) => t.id === series.template_id) : undefined;
      const episode = nextEpisode(allSlots);
      const future = new Date(slot.at).getTime() > Date.now();
      return create(
        {
          title: `${series.name}${episode ? ` – Folge ${episode}` : ''}`.slice(0, 100),
          description: template?.body ?? '',
          scheduled_at: future ? slot.at : null,
          series_id: series.id,
          episode,
          targets: series.channels.map((c) => ({ channel_id: c.id, options: defaultOptions(c.platform) })),
        },
        'Folge angelegt',
      );
    },
    [create],
  );

  const fromIdea = useCallback(
    (idea: Idea) =>
      create(
        {
          title: idea.title.slice(0, 100),
          description: [idea.note, idea.source_link ? `Quelle: ${idea.source_link}` : ''].filter(Boolean).join('\n\n'),
          targets: [],
        },
        'Entwurf aus der Idee angelegt',
      ),
    [create],
  );

  return { fromSlot, fromIdea };
}
