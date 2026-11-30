/**
 * Is the local AI (Ollama, LM Studio, llama.cpp) reachable and is the configured model installed? Every AI
 * tool shows the same German hint with a way into the settings when not.
 */
import { Button } from '@fanout/ui/components/button';
import { Notice } from '@fanout/ui/components/notice';
import { useQuery } from '@tanstack/react-query';
import { Settings2 } from 'lucide-react';
import { HubError } from '../../../lib/hub';
import { localAi, LOCAL_AI_MISSING } from '../../../lib/engine';
import { useRouter } from '../../../lib/router';

export type AiState = { state: 'checking' } | { state: 'ready'; model: string } | { state: 'missing'; message: string; detail?: string };

export const aiStatusKey = ['engine', 'localai-health'] as const;

export function useLocalAiStatus(enabled = true): AiState & { recheck: () => void } {
  const health = useQuery({
    queryKey: aiStatusKey,
    queryFn: () => localAi.health(),
    enabled,
    staleTime: 30_000,
    retry: false,
  });
  const recheck = () => void health.refetch();
  if (health.isPending) return { state: 'checking', recheck };
  if (health.isError) {
    const err = health.error;
    return { state: 'missing', message: err instanceof HubError ? err.message : LOCAL_AI_MISSING, detail: err instanceof HubError ? err.detail : undefined, recheck };
  }
  if (!health.data.model_available) {
    return { state: 'missing', message: 'Das eingestellte KI-Modell ist nicht installiert. Bitte in Ollama laden oder in den Einstellungen ein anderes Modell wählen.', recheck };
  }
  return { state: 'ready', model: health.data.models[0] ?? '', recheck };
}

/** True for errors that mean "local AI not usable" (shown as the settings hint instead of a red error). */
export function isAiUnavailable(err: unknown): boolean {
  return err instanceof HubError && ['local_ai_not_running', 'local_ai_model_missing', 'local_ai_remote_not_allowed', 'invalid_url'].includes(err.code);
}

export function LocalAiHint({ message, detail, onRetry, compact }: { message?: string; detail?: string; onRetry?: () => void; compact?: boolean }) {
  const { navigate } = useRouter();
  return (
    <Notice
      tone="warning"
      title={compact ? undefined : 'Lokale KI nicht bereit'}
      action={
        <div className="flex gap-1.5">
          {onRetry && (
            <Button size="sm" onClick={onRetry}>
              Erneut prüfen
            </Button>
          )}
          <Button size="sm" onClick={() => void navigate({ name: 'settings', section: 'media' })}>
            <Settings2 aria-hidden="true" />
            Einstellungen
          </Button>
        </div>
      }
    >
      <span title={detail}>{message ?? LOCAL_AI_MISSING}</span>
      {!compact && <span className="mt-1 block text-xs text-muted">Alle KI-Vorschläge entstehen auf diesem Computer – es werden keine Inhalte an Online-Dienste geschickt.</span>}
    </Notice>
  );
}
