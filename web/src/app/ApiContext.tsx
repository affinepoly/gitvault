import { createContext, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { useNavigate } from 'react-router-dom';
import { ApiError, Client, type RateLimit, type User } from '../api';
import { session } from '../session';
import { loginPath } from './navigation';

interface ApiState {
  api: Client;
  rateLimit: RateLimit | null;
  token: string | null;
  /**
   * The signed-in user from `GET /user`. `null` while signed out, while loading, or when the
   * backend does not serve `/user` yet (404); the frame then shows a neutral identity.
   */
  user: User | null;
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
        // Reuse responses for a short while so moving between views does not refetch the same data.
        cacheTtlMs: 30_000,
        onUnauthorized(e) {
          api.clearCache();
          session.clear();
          setToken(null);
          authMsg.current = e.message;
          void navRef.current(loginPath(`${window.location.pathname}${window.location.search}`));
        },
      }),
  );

  const [user, setUser] = useState<User | null>(null);
  useEffect(() => {
    setUser(null);
    if (!token) return;
    let live = true;
    api.user().then(
      (u) => live && setUser(u),
      (e: unknown) => {
        // 404: `/user` is not mounted yet. Other errors are shown by the views that need data.
        if (!(e instanceof ApiError)) console.warn('GET /user failed', e);
      },
    );
    return () => {
      live = false;
    };
  }, [api, token]);

  const value = useMemo<ApiState>(() => {
    return {
      api,
      rateLimit,
      token,
      user,
      signIn(t) {
        api.clearCache();
        session.set(t);
        setToken(t);
      },
      signOut() {
        api.clearCache();
        session.clear();
        setToken(null);
      },
      takeAuthMessage() {
        const m = authMsg.current;
        authMsg.current = '';
        return m;
      },
    };
  }, [api, rateLimit, token, user]);

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useApi(): ApiState {
  const v = useContext(Ctx);
  if (!v) throw new Error('useApi outside ApiProvider');
  return v;
}
