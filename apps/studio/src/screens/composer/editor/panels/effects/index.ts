/**
 * Effects package (E3): side panel "Effekte" (auto-reframe, zoom & jump cuts), the framing layer
 * over the live preview and the "Zoom" timeline lane. Imported once from editor/extensions.ts.
 */
import { createElement } from 'react';
import { Wand2 } from 'lucide-react';
import { registerEditorPanel } from '../../panels';
import { registerPreviewLayer } from '../../previewLayers';
import { registerTimelineLane } from '../../timelineLanes';
import { EffectsPanel } from './EffectsPanel';
import { FramingLayer } from './FramingLayer';
import { ZoomLane } from './ZoomLane';

const icon = (c: typeof Wand2) => createElement(c, { className: 'size-3.5', 'aria-hidden': true });

registerEditorPanel({ id: 'effects', label: 'Effekte', icon: icon(Wand2), order: 35, component: EffectsPanel });
registerPreviewLayer({ id: 'framing', order: 10, component: FramingLayer });
registerTimelineLane({ id: 'zoom', label: 'Zoom', height: 34, order: 10, component: ZoomLane });
