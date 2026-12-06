import { createContext, useContext, useMemo, useRef, useState, type ReactNode } from 'react';
import { useNavigate } from 'react-router-dom';
import { Client, type RateLimit } from '../api';
import { session } from '../session';

interface ApiState {
  api: Client;
  rateLimit: RateLimit | null;
  token: string | null;
  signIn: (token: string) => void;
  signOut: () => void;
  /** Message of the last 401, shown once on the sign-in screen. */
  takeAuthMessage: () => string;
}

const Ctx = createContext<ApiState | null>(null);

export function ApiProvider({ children }: { children: ReactNode }) {
  const navigate = useNavigate();
  const [rateLimit, setRateLimit] = useState<RateLimit | null>(null);
  const [token, setToken] = useState<string | null>(session.get());
  const authMsg = useRef('');
  const navRef = useRef(navigate);
  navRef.current = navigate;
  // One client for the app's lifetime, so views can fetch without re-running on state changes.
  const [api] = useState(
    () =>
      new Client({
        getToken: session.get,
        onRateLimit: setRateLimit,
        onUnauthorized(e) {
          session.clear();
          setToken(null);
          authMsg.current = e.message;
          void navRef.current('/signin');
        },
      }),
  );

  const value = useMemo<ApiState>(() => {
    return {
      api,
      rateLimit,
      token,
      signIn(t) {
        session.set(t);
        setToken(t);
      },
      signOut() {
        session.clear();
        setToken(null);
      },
      takeAuthMessage() {
        const m = authMsg.current;
        authMsg.current = '';
        return m;
      },
    };
  }, [api, rateLimit, token]);

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useApi(): ApiState {
  const v = useContext(Ctx);
  if (!v) throw new Error('useApi outside ApiProvider');
  return v;
}
