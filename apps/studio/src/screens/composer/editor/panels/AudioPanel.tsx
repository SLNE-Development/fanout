import { Select } from '@fanout/ui/components/select';
import { SwitchField } from '../../../../components/ui';
import { LOUDNESS_OPTIONS } from '../defaults';
import { useEditor } from '../EditorContext';
import { Hint, PanelSection } from './common';

export function AudioPanel() {
  const { project, update, readOnly, analysisFor } = useEditor();
  const fx = project.audio_fx ?? {};
  const lufs = fx.loudness_lufs === undefined ? -14 : fx.loudness_lufs;
  const value = lufs === null ? 'off' : String(lufs);
  const options = LOUDNESS_OPTIONS.some((o) => o.value === value) ? LOUDNESS_OPTIONS : [...LOUDNESS_OPTIONS, { value, label: `${value} LUFS` }];
  const first = project.video?.[0];
  const measured = first ? analysisFor(first.source)?.loudness : null;

  return (
    <>
      <PanelSection title="Lautstärke angleichen">
        <Select
          value={value}
          onChange={(v) => update((p) => ({ ...p, audio_fx: { ...p.audio_fx, loudness_lufs: v === 'off' ? null : Number(v) } }))}
          options={options}
          disabled={readOnly}
          aria-label="Ziel-Lautstärke"
        />
        <Hint>
          YouTube, TikTok und Instagram regeln zu laute Videos herunter und lassen zu leise leise. Auf den Standard angeglichen klingt das Video überall gleich laut.
          {measured && ` Das Original liegt bei ${measured.integrated_lufs.toLocaleString('de-DE', { maximumFractionDigits: 1 })} LUFS.`}
        </Hint>
      </PanelSection>
      <PanelSection title="Klang verbessern">
        <SwitchField
          label="Rauschen entfernen"
          help="Gegen Brummen, Lüfter und Straßenlärm."
          checked={!!fx.denoise}
          onChange={(denoise) => update((p) => ({ ...p, audio_fx: { ...p.audio_fx, denoise } }))}
          disabled={readOnly}
        />
        <SwitchField
          label="Hall reduzieren"
          help="Für Aufnahmen in leeren oder gefliesten Räumen."
          checked={!!fx.dereverb}
          onChange={(dereverb) => update((p) => ({ ...p, audio_fx: { ...p.audio_fx, dereverb } }))}
          disabled={readOnly}
        />
        <Hint>Die Wirkung ist in der gerenderten Vorschau zu hören.</Hint>
      </PanelSection>
    </>
  );
}
