import { createContext, useContext, type ReactNode } from 'react';
import type { Me } from './hub';

export type SessionValue = {
  hubUrl: string;
  me: Me;
  /** Reachability of the Hub, from the periodic `/api/me` check. */
  online: boolean;
  logout: () => Promise<void>;
};

const SessionContext = createContext<SessionValue | null>(null);

export function SessionProvider({ value, children }: { value: SessionValue; children: ReactNode }) {
  return <SessionContext.Provider value={value}>{children}</SessionContext.Provider>;
}

export function useSession(): SessionValue {
  const ctx = useContext(SessionContext);
  if (!ctx) throw new Error('useSession outside SessionProvider');
  return ctx;
}

/** Host part of the Hub URL for the top bar ("hub.example" or "localhost:8080"). */
export function hubHost(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}
