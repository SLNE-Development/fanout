import { Button } from '@fanout/ui/components/button';
import { Trash2 } from 'lucide-react';
import { useConfirm } from '@fanout/ui/components/confirm';
import { CueList } from './CueList';
import { OutputSection } from './OutputSection';
import { StyleSection } from './StyleSection';
import { TranscribeSection } from './TranscribeSection';
import { useSubtitles } from './useSubtitles';
import { cueSelection } from './state';

/** Side panel "Untertitel": create, edit, style and output the project's subtitles. */
export function SubtitlesPanel() {
  const { ed, cues } = useSubtitles();
  const confirm = useConfirm();
  const removeAll = async () => {
    if (!(await confirm({ title: 'Alle Untertitel entfernen?', description: 'Mit „Rückgängig“ kommst du zurück.', confirmLabel: 'Entfernen', danger: true }))) return;
    cueSelection.set(null);
    ed.update((p) => ({ ...p, subtitles: p.subtitles ? { ...p.subtitles, cues: [] } : p.subtitles }));
  };
  return (
    <>
      <TranscribeSection />
      <CueList />
      <StyleSection />
      <OutputSection />
      {cues.length > 0 && !ed.readOnly && (
        <div className="px-3.5 py-3">
          <Button size="sm" variant="danger" onClick={() => void removeAll()}>
            <Trash2 />
            Alle Untertitel entfernen
          </Button>
        </div>
      )}
    </>
  );
}
