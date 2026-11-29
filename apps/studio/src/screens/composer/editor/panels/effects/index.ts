/**
 * Effects package (E3): side panels "Effekte" (auto-reframe, zoom & jump cuts) and "B-Roll", the framing layer
 * over the live preview and the "Zoom" timeline lane. Imported once from editor/extensions.ts.
 */
import { createElement } from 'react';
import { Clapperboard, Wand2 } from 'lucide-react';
import { registerEditorPanel } from '../../panels';
import { registerPreviewLayer } from '../../previewLayers';
import { registerTimelineLane } from '../../timelineLanes';
import { BrollPanel } from './BrollPanel';
import { EffectsPanel } from './EffectsPanel';
import { FramingLayer } from './FramingLayer';
import { ZoomLane } from './ZoomLane';

const icon = (c: typeof Wand2) => createElement(c, { className: 'size-3.5', 'aria-hidden': true });

registerEditorPanel({ id: 'effects', label: 'Effekte', icon: icon(Wand2), order: 35, component: EffectsPanel });
registerEditorPanel({ id: 'broll', label: 'B-Roll', icon: icon(Clapperboard), order: 36, component: BrollPanel });
registerPreviewLayer({ id: 'framing', order: 10, component: FramingLayer });
registerTimelineLane({ id: 'zoom', label: 'Zoom', height: 34, order: 10, component: ZoomLane });
