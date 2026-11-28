/**
 * Music package (A2): "Musik erzeugen", "Schnitt im Takt" and "Soundeffekte". Imported once from extensions.ts.
 * The implementation lives in `editor/music/` (pure helpers in beatSync.ts, shared with makeVideo.ts).
 */
import { createElement } from 'react';
import { AudioWaveform, Sparkles, Wand2 } from 'lucide-react';
import { BeatCutPanel } from '../../music/BeatCutPanel';
import { SfxPanel } from '../../music/SfxPanel';
import { SynthPanel } from '../../music/SynthPanel';
import { registerEditorPanel } from '../../panels';

const icon = (c: typeof Wand2) => createElement(c, { className: 'size-3.5', 'aria-hidden': true });

registerEditorPanel({ id: 'synth', label: 'Musik erzeugen', icon: icon(Wand2), order: 41, component: SynthPanel });
registerEditorPanel({ id: 'beat-cut', label: 'Schnitt im Takt', icon: icon(AudioWaveform), order: 42, component: BeatCutPanel });
registerEditorPanel({ id: 'sfx', label: 'Soundeffekte', icon: icon(Sparkles), order: 43, component: SfxPanel });
