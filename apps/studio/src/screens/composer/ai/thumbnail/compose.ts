/**
 * Thumbnail document and its canvas renderer. A thumbnail is 1280×720: a background (the frame, the frame
 * blurred, or a colour), optionally the person cut out of the frame with an outline/glow, then shapes and
 * texts. Positions are normalised (0..1) so templates work at any size; sizes are in px at 720 p height.
 */

export const THUMB_W = 1280;
export const THUMB_H = 720;
/** YouTube accepts custom thumbnails up to 2 MB. */
export const THUMB_MAX_BYTES = 2 * 1024 * 1024;

export type Background = {
  mode: 'frame' | 'blur' | 'color';
  color: string;
  /** Second colour for a gradient (mode `color`); empty = solid. */
  color2: string;
  /** Blur radius in px (mode `blur`). */
  blur: number;
  /** 0..0.8 darkening over the background (helps text and the cut-out stand out). */
  dim: number;
};

export type FramePlacement = { zoom: number; x: number; y: number };

export type Cutout = {
  enabled: boolean;
  outline: number;
  outlineColor: string;
  glow: number;
  glowColor: string;
  /** Extra scale and offset of the person (normalised), e.g. to put them on one side. */
  scale: number;
  dx: number;
  dy: number;
};

export type TextLayer = {
  id: string;
  kind: 'text';
  text: string;
  x: number;
  y: number;
  size: number;
  font: string;
  weight: 400 | 700 | 900;
  color: string;
  outline: number;
  outlineColor: string;
  shadow: number;
  rotate: number;
  uppercase: boolean;
  align: 'left' | 'center' | 'right';
  /** Colour box behind the text; empty = none. */
  box: string;
};

export type ShapeLayer = {
  id: string;
  kind: 'arrow' | 'circle' | 'rect';
  x: number;
  y: number;
  w: number;
  h: number;
  rotate: number;
  color: string;
  thickness: number;
  fill: boolean;
};

export type Layer = TextLayer | ShapeLayer;

export type ThumbDoc = {
  background: Background;
  frame: FramePlacement;
  cutout: Cutout;
  layers: Layer[];
};

export type ThumbAssets = {
  frame: CanvasImageSource | null;
  frameW: number;
  frameH: number;
  /** Person mask at frame size (white with alpha), when segmentation ran. */
  mask: HTMLCanvasElement | null;
};

/** `partial` without keys whose value is undefined (so they do not override defaults). */
function defined<T extends object>(partial: Partial<T>): Partial<T> {
  return Object.fromEntries(Object.entries(partial).filter(([, v]) => v !== undefined)) as Partial<T>;
}

export function newLayerId(): string {
  return Math.random().toString(36).slice(2, 10);
}

export const DEFAULT_DOC: ThumbDoc = {
  background: { mode: 'frame', color: '#101418', color2: '', blur: 18, dim: 0 },
  frame: { zoom: 1, x: 0.5, y: 0.5 },
  cutout: { enabled: false, outline: 10, outlineColor: '#FFFFFF', glow: 0, glowColor: '#FFD400', scale: 1, dx: 0, dy: 0 },
  layers: [],
};

export function textLayer(partial: Partial<TextLayer> = {}): TextLayer {
  return {
    id: newLayerId(),
    kind: 'text',
    text: 'DEIN TEXT',
    x: 0.5,
    y: 0.5,
    size: 110,
    font: 'Impact, "Arial Black", system-ui, sans-serif',
    weight: 900,
    color: '#FFFFFF',
    outline: 10,
    outlineColor: '#000000',
    shadow: 12,
    rotate: 0,
    uppercase: true,
    align: 'center',
    box: '',
    ...defined(partial),
  };
}

export function shapeLayer(kind: ShapeLayer['kind'], partial: Partial<ShapeLayer> = {}): ShapeLayer {
  const base: ShapeLayer = { id: newLayerId(), kind, x: 0.5, y: 0.5, w: 0.2, h: kind === 'arrow' ? 0.12 : 0.3, rotate: 0, color: '#FF2D2D', thickness: 12, fill: kind === 'arrow', ...defined(partial) };
  return base;
}

/** Frame drawn to cover the canvas, with zoom (≥ 1) and a focus point (0..1). */
export function coverRect(srcW: number, srcH: number, dstW: number, dstH: number, p: FramePlacement): { x: number; y: number; w: number; h: number } {
  const scale = Math.max(dstW / srcW, dstH / srcH) * Math.max(1, p.zoom);
  const w = srcW * scale;
  const h = srcH * scale;
  const x = Math.min(0, Math.max(dstW - w, dstW / 2 - p.x * w));
  const y = Math.min(0, Math.max(dstH - h, dstH / 2 - p.y * h));
  return { x, y, w, h };
}

function drawFrame(ctx: CanvasRenderingContext2D, a: ThumbAssets, doc: ThumbDoc, W: number, H: number) {
  if (!a.frame) return;
  const r = coverRect(a.frameW, a.frameH, W, H, doc.frame);
  ctx.drawImage(a.frame, r.x, r.y, r.w, r.h);
}

/** Person layer: the frame masked by the segmentation, at the frame's position (plus the cut-out offset). */
function personCanvas(a: ThumbAssets, doc: ThumbDoc, W: number, H: number): HTMLCanvasElement | null {
  if (!a.frame || !a.mask) return null;
  const c = document.createElement('canvas');
  c.width = W;
  c.height = H;
  const ctx = c.getContext('2d');
  if (!ctx) return null;
  const r = coverRect(a.frameW, a.frameH, W, H, doc.frame);
  const s = doc.cutout.scale;
  const cx = r.x + r.w / 2 + doc.cutout.dx * W;
  const cy = r.y + r.h / 2 + doc.cutout.dy * H;
  const rect = { x: cx - (r.w * s) / 2, y: cy - (r.h * s) / 2, w: r.w * s, h: r.h * s };
  ctx.drawImage(a.mask, rect.x, rect.y, rect.w, rect.h);
  ctx.globalCompositeOperation = 'source-in';
  ctx.drawImage(a.frame, rect.x, rect.y, rect.w, rect.h);
  return c;
}

/** The silhouette of a person canvas, filled with one colour. */
function silhouette(person: HTMLCanvasElement, color: string): HTMLCanvasElement {
  const c = document.createElement('canvas');
  c.width = person.width;
  c.height = person.height;
  const ctx = c.getContext('2d')!;
  ctx.drawImage(person, 0, 0);
  ctx.globalCompositeOperation = 'source-in';
  ctx.fillStyle = color;
  ctx.fillRect(0, 0, c.width, c.height);
  return c;
}

function drawCutout(ctx: CanvasRenderingContext2D, person: HTMLCanvasElement, cut: Cutout, k: number) {
  if (cut.glow > 0) {
    const sil = silhouette(person, cut.glowColor);
    ctx.save();
    ctx.shadowColor = cut.glowColor;
    ctx.shadowBlur = cut.glow * k;
    for (let i = 0; i < 2; i++) ctx.drawImage(sil, 0, 0);
    ctx.restore();
  }
  if (cut.outline > 0) {
    const sil = silhouette(person, cut.outlineColor);
    const r = cut.outline * k;
    // Dilate by stamping the silhouette around a circle.
    const steps = 24;
    for (let i = 0; i < steps; i++) {
      const a = (i / steps) * Math.PI * 2;
      ctx.drawImage(sil, Math.cos(a) * r, Math.sin(a) * r);
    }
  }
  ctx.drawImage(person, 0, 0);
}

function drawShape(ctx: CanvasRenderingContext2D, s: ShapeLayer, W: number, H: number, k: number) {
  ctx.save();
  ctx.translate(s.x * W, s.y * H);
  ctx.rotate((s.rotate * Math.PI) / 180);
  const w = s.w * W;
  const h = s.h * H;
  ctx.strokeStyle = s.color;
  ctx.fillStyle = s.color;
  ctx.lineWidth = s.thickness * k;
  ctx.lineJoin = 'round';
  ctx.lineCap = 'round';
  ctx.shadowColor = 'rgba(0,0,0,0.45)';
  ctx.shadowBlur = 8 * k;
  if (s.kind === 'rect') {
    if (s.fill) ctx.fillRect(-w / 2, -h / 2, w, h);
    else ctx.strokeRect(-w / 2, -h / 2, w, h);
  } else if (s.kind === 'circle') {
    ctx.beginPath();
    ctx.ellipse(0, 0, w / 2, h / 2, 0, 0, Math.PI * 2);
    if (s.fill) ctx.fill();
    else ctx.stroke();
  } else {
    // Arrow pointing right: shaft plus head, w = length, h = head height.
    const head = Math.min(w * 0.45, h);
    const shaft = Math.max(ctx.lineWidth, h * 0.32);
    ctx.beginPath();
    ctx.moveTo(-w / 2, -shaft / 2);
    ctx.lineTo(w / 2 - head, -shaft / 2);
    ctx.lineTo(w / 2 - head, -h / 2);
    ctx.lineTo(w / 2, 0);
    ctx.lineTo(w / 2 - head, h / 2);
    ctx.lineTo(w / 2 - head, shaft / 2);
    ctx.lineTo(-w / 2, shaft / 2);
    ctx.closePath();
    if (s.fill) {
      ctx.fill();
      ctx.shadowColor = 'transparent';
      ctx.lineWidth = Math.max(2, s.thickness * 0.4) * k;
      ctx.strokeStyle = 'rgba(0,0,0,0.85)';
      ctx.stroke();
    } else ctx.stroke();
  }
  ctx.restore();
}

/** Lines of a text layer (manual line breaks are kept). */
export function textLines(t: TextLayer): string[] {
  const text = t.uppercase ? t.text.toLocaleUpperCase('de') : t.text;
  return text.split('\n');
}

/**
 * Font size in canvas px: the layer's size, shrunk (down to 40 %) so its longest line stays inside the picture from
 * its anchor (a long headline must not run off the edge). Sets `ctx.font`.
 */
export function fitTextSize(ctx: CanvasRenderingContext2D, t: TextLayer, W: number, k: number): number {
  const lines = textLines(t);
  let size = t.size * k;
  ctx.font = `${t.weight} ${size}px ${t.font}`;
  const widest = Math.max(...lines.map((l) => ctx.measureText(l).width), 1);
  const margin = W * 0.03;
  const room = t.align === 'left' ? (1 - t.x) * W - margin : t.align === 'right' ? t.x * W - margin : 2 * Math.min(t.x, 1 - t.x) * W - 2 * margin;
  if (t.rotate === 0 && room > 0 && widest > room) {
    size = Math.max(size * 0.4, size * (room / widest));
    ctx.font = `${t.weight} ${size}px ${t.font}`;
  }
  return size;
}

function drawText(ctx: CanvasRenderingContext2D, t: TextLayer, W: number, H: number, k: number) {
  const lines = textLines(t);
  if (!lines.some((l) => l.trim())) return;
  ctx.save();
  const size = fitTextSize(ctx, t, W, k);
  ctx.translate(t.x * W, t.y * H);
  ctx.rotate((t.rotate * Math.PI) / 180);
  ctx.textAlign = t.align;
  ctx.textBaseline = 'middle';
  ctx.lineJoin = 'round';
  const lineH = size * 1.05;
  const top = -((lines.length - 1) * lineH) / 2;
  if (t.box) {
    const widths = lines.map((l) => ctx.measureText(l).width);
    const maxW = Math.max(...widths);
    const pad = size * 0.18;
    const x0 = t.align === 'left' ? -pad : t.align === 'right' ? -maxW - pad : -maxW / 2 - pad;
    ctx.fillStyle = t.box;
    ctx.fillRect(x0, top - lineH / 2 - pad / 2, maxW + pad * 2, lineH * lines.length + pad);
  }
  lines.forEach((line, i) => {
    const y = top + i * lineH;
    if (t.shadow > 0) {
      ctx.save();
      ctx.shadowColor = 'rgba(0,0,0,0.6)';
      ctx.shadowBlur = t.shadow * k;
      ctx.shadowOffsetY = t.shadow * 0.35 * k;
      ctx.fillStyle = t.outline > 0 ? t.outlineColor : t.color;
      ctx.fillText(line, 0, y);
      ctx.restore();
    }
    if (t.outline > 0) {
      ctx.strokeStyle = t.outlineColor;
      ctx.lineWidth = t.outline * 2 * k;
      ctx.strokeText(line, 0, y);
    }
    ctx.fillStyle = t.color;
    ctx.fillText(line, 0, y);
  });
  ctx.restore();
}

/** Renders the thumbnail into a canvas of any size (preview or 1280×720 export). */
export function renderThumbnail(canvas: HTMLCanvasElement, doc: ThumbDoc, assets: ThumbAssets) {
  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  const W = canvas.width;
  const H = canvas.height;
  const k = H / THUMB_H;
  ctx.save();
  ctx.clearRect(0, 0, W, H);
  const bg = doc.background;
  if (bg.mode === 'color' || !assets.frame) {
    if (bg.color2) {
      const g = ctx.createLinearGradient(0, 0, W, H);
      g.addColorStop(0, bg.color);
      g.addColorStop(1, bg.color2);
      ctx.fillStyle = g;
    } else ctx.fillStyle = bg.color;
    ctx.fillRect(0, 0, W, H);
  } else if (bg.mode === 'blur') {
    ctx.save();
    ctx.filter = `blur(${bg.blur * k}px)`;
    // Draw a bit larger so the blur does not fade at the edges.
    ctx.translate(W / 2, H / 2);
    ctx.scale(1.08, 1.08);
    ctx.translate(-W / 2, -H / 2);
    drawFrame(ctx, assets, doc, W, H);
    ctx.restore();
  } else {
    drawFrame(ctx, assets, doc, W, H);
  }
  if (bg.dim > 0) {
    ctx.fillStyle = `rgba(0,0,0,${Math.min(0.8, bg.dim)})`;
    ctx.fillRect(0, 0, W, H);
  }
  if (doc.cutout.enabled) {
    const person = personCanvas(assets, doc, W, H);
    if (person) drawCutout(ctx, person, doc.cutout, k);
  }
  for (const layer of doc.layers) {
    if (layer.kind === 'text') drawText(ctx, layer, W, H, k);
    else drawShape(ctx, layer, W, H, k);
  }
  ctx.restore();
}

/** Encodes the canvas below `maxBytes`: PNG when it fits, else JPEG with falling quality. */
export async function encodeThumbnail(canvas: HTMLCanvasElement, prefer: 'png' | 'jpeg', maxBytes = THUMB_MAX_BYTES): Promise<{ blob: Blob; type: 'png' | 'jpeg' }> {
  const toBlob = (type: string, q?: number) =>
    new Promise<Blob>((resolve, reject) => canvas.toBlob((b) => (b ? resolve(b) : reject(new Error('Bild konnte nicht erstellt werden.'))), type, q));
  if (prefer === 'png') {
    const png = await toBlob('image/png');
    if (png.size <= maxBytes) return { blob: png, type: 'png' };
  }
  for (const q of [0.92, 0.85, 0.78, 0.7, 0.6, 0.5]) {
    const jpg = await toBlob('image/jpeg', q);
    if (jpg.size <= maxBytes) return { blob: jpg, type: 'jpeg' };
  }
  throw new Error('Das Thumbnail ist auch stark komprimiert größer als 2 MB.');
}
