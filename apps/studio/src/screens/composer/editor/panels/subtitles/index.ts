/**
 * Subtitle package (E2): "Untertitel" (automatic subtitles, cue editor, brand styles, output) and "Pausen"
 * (pause and filler-word cuts). The timeline track and the preview overlay are mounted by Timeline.tsx and
 * PreviewPlayer.tsx; burn-in and captions hook into rendering via ../../subtitles.ts and captions.ts.
 */
import { createElement } from 'react';
import { Captions, ScissorsLineDashed } from 'lucide-react';
import { registerEditorPanel } from '../../panels';
import { CutsPanel } from './CutsPanel';
import { SubtitlesPanel } from './SubtitlesPanel';

const icon = (c: typeof Captions) => createElement(c, { className: 'size-3.5', 'aria-hidden': true });

registerEditorPanel({ id: 'subtitles', label: 'Untertitel', icon: icon(Captions), order: 30, component: SubtitlesPanel });
registerEditorPanel({ id: 'cuts', label: 'Pausen', icon: icon(ScissorsLineDashed), order: 35, component: CutsPanel });
