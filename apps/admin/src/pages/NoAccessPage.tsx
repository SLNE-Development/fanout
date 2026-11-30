import { Button } from '@fanout/ui/components/button';
import { BrandMark } from '@fanout/ui/components/misc';
import { Lock, LogOut } from 'lucide-react';
import { useEffect } from 'react';
import type { Me } from '../api';
import { useLogout } from '../auth';
import { Spinner } from '@fanout/ui/components/state';
import { PermissionName } from '../components/common';
import { PERM } from '../auth';

/** Shown to signed-in users without `admin.access`. */
export function NoAccessPage({ me }: { me: Me }) {
  const logout = useLogout();

  useEffect(() => {
    document.title = 'Kein Zugriff · Fanout Hub';
  }, []);

  return (
    <div className="grid min-h-full place-items-center bg-canvas px-5 py-10">
      <div className="flex w-full max-w-[420px] flex-col items-center gap-[22px] text-center">
        <BrandMark hub size={48} />
        <div className="flex w-full flex-col items-center gap-3 rounded-md border border-line bg-surface p-[22px]">
          <Lock aria-hidden="true" className="size-7 text-warning" />
          <h1 className="text-xl font-semibold">Kein Zugriff</h1>
          <p className="text-muted">
            Du bist als <b className="font-semibold text-text">{me.name}</b> ({me.email}) angemeldet. Diesem Konto fehlt das Recht{' '}
            <PermissionName permission={PERM.adminAccess} />.
          </p>
          <p className="text-xs text-muted">Beiträge planst du in Fanout Studio. Für Admin-Rechte wende dich an eine Administratorin oder einen Administrator.</p>
          <Button className="mt-2" onClick={() => logout.mutate()} disabled={logout.isPending}>
            {logout.isPending ? <Spinner /> : <LogOut aria-hidden="true" />}
            Abmelden
          </Button>
        </div>
      </div>
    </div>
  );
}
