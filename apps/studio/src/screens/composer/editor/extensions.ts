/**
 * The list of editor panels. Built-ins are registered here; feature packages (Untertitel, Effekte, KI, Musik)
 * add one `import './panels/…'` line whose module calls `registerEditorPanel` (see panels.ts).
 */
import { createElement } from 'react';
import { AudioLines, Download, Flag, Music, Scissors, Stamp } from 'lucide-react';
import { registerEditorPanel } from './panels';
import { AudioPanel } from './panels/AudioPanel';
import { BrandingPanel } from './panels/BrandingPanel';
import { ClipPanel } from './panels/ClipPanel';
import { MarkersPanel } from './panels/MarkersPanel';
import { MusicPanel } from './panels/MusicPanel';
import { OutputPanel } from './panels/OutputPanel';

const icon = (c: typeof Scissors) => createElement(c, { className: 'size-3.5', 'aria-hidden': true });

registerEditorPanel({ id: 'clip', label: 'Schnitt', icon: icon(Scissors), order: 10, component: ClipPanel });
registerEditorPanel({ id: 'branding', label: 'Intro & Logo', icon: icon(Stamp), order: 20, component: BrandingPanel });
registerEditorPanel({ id: 'music', label: 'Musik', icon: icon(Music), order: 40, component: MusicPanel });
registerEditorPanel({ id: 'audio', label: 'Ton', icon: icon(AudioLines), order: 50, component: AudioPanel });
registerEditorPanel({ id: 'markers', label: 'Marker', icon: icon(Flag), order: 60, component: MarkersPanel });
registerEditorPanel({ id: 'output', label: 'Ausgabe', icon: icon(Download), order: 90, component: OutputPanel });

// Feature packages: import './panels/SubtitlesPanel'; import './panels/EffectsPanel'; …
import './panels/music';
import './panels/effects';
import './panels/ai/AiPanel';
import './panels/subtitles';
