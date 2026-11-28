/** Shared Recharts styling: workbench colours via CSS variables, German number formatting. */
import { formatCompact, formatNumber } from '@fanout/ui/format';
import type { CSSProperties } from 'react';
import type { Platform } from '../lib/hub';

export const PLATFORM_COLOR: Record<Platform, string> = { youtube: 'var(--yt)', tiktok: 'var(--tt)', instagram: 'var(--ig)' };

export const axisTick = { fill: 'var(--muted)', fontSize: 11, fontFamily: 'IBM Plex Mono, monospace' };

export const tooltipStyle: CSSProperties = {
  background: 'var(--surface)',
  border: '1px solid var(--line)',
  borderRadius: 6,
  boxShadow: 'var(--shadow-overlay)',
  color: 'var(--text)',
  fontSize: 12,
  padding: '8px 10px',
};

export const tooltipLabelStyle: CSSProperties = { color: 'var(--muted)', marginBottom: 4 };

export const tickCompact = (v: number) => (v === 0 ? '0' : formatCompact(v));
export const valueInt = (v: unknown) => formatNumber(typeof v === 'number' ? v : Number(v));
