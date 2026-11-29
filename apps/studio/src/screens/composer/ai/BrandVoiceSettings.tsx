/** Settings card "Markenstimme" (Einstellungen → Medien & lokale KI): default text plus optional per channel. */
import { Button } from '@fanout/ui/components/button';
import { Card, CardBody, CardHeader } from '@fanout/ui/components/card';
import { Field, Textarea } from '@fanout/ui/components/input';
import { useToast } from '@fanout/ui/components/toast';
import { useQuery } from '@tanstack/react-query';
import { Save } from 'lucide-react';
import { useEffect, useId, useState } from 'react';
import { ChannelLabel } from '../../../components/ui';
import { hub } from '../../../lib/hub';
import { keys } from '../../../lib/query';
import { BRAND_VOICE_MAX, saveBrandVoices, useBrandVoices, type BrandVoices } from './brandVoice';

export function BrandVoiceSettings() {
  const stored = useBrandVoices();
  const [value, setValue] = useState<BrandVoices>(stored);
  const channels = useQuery({ queryKey: keys.channels, queryFn: hub.channels });
  const { toast } = useToast();
  const defaultId = useId();
  useEffect(() => setValue(stored), [stored]);
  const dirty = JSON.stringify(value) !== JSON.stringify(stored);

  return (
    <Card>
      <CardHeader title="Markenstimme" meta="für Texte, Titel und Hashtags der lokalen KI" />
      <CardBody className="flex flex-col gap-3.5">
        <Field
          label="Standard"
          htmlFor={defaultId}
          help="Wie klingt ihr? Zum Beispiel: „locker, per du, kurze Sätze, höchstens zwei Emojis, keine Anglizismen“. Bleibt auf diesem Computer."
        >
          <Textarea id={defaultId} rows={3} maxLength={BRAND_VOICE_MAX} value={value.default} onChange={(e) => setValue((v) => ({ ...v, default: e.target.value }))} />
        </Field>
        {(channels.data ?? []).length > 0 && (
          <div className="flex flex-col gap-2.5">
            <span className="text-ui font-semibold">Pro Kanal (optional)</span>
            {channels.data!.map((c) => (
              <div key={c.id} className="flex flex-col gap-1">
                <ChannelLabel channel={c} className="text-xs" />
                <Textarea
                  rows={2}
                  maxLength={BRAND_VOICE_MAX}
                  aria-label={`Markenstimme für ${c.display_name}`}
                  placeholder="leer = Standard"
                  value={value.channels[c.id] ?? ''}
                  onChange={(e) => setValue((v) => ({ ...v, channels: { ...v.channels, [c.id]: e.target.value } }))}
                />
              </div>
            ))}
          </div>
        )}
        <Button
          variant="primary"
          className="self-start"
          disabled={!dirty}
          onClick={() => {
            saveBrandVoices(value);
            toast({ tone: 'success', title: 'Markenstimme gespeichert' });
          }}
        >
          <Save aria-hidden="true" />
          Speichern
        </Button>
      </CardBody>
    </Card>
  );
}
