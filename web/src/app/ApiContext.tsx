import { createContext, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { useNavigate } from 'react-router-dom';
import { ApiError, Client, type RateLimit, type User } from '../api';
import { signin } from '../api/signin';
import { ssoRequiredPath } from '../api/sso';
import { session } from '../session';
import { loginPath } from './navigation';

interface ApiState {
  api: Client;
  rateLimit: RateLimit | null;
  token: string | null;
  /** Signed in: a pasted token, or a browser session (web sign-in). */
  signedIn: boolean;
  /** The browser session's CSRF token (also kept on `api.csrf`). */
  csrf: string | null;
  /** Re-read `GET /session` (after sign-in, two-factor, sign-out elsewhere). */
  refreshSession: () => Promise<void>;
  /**
   * The signed-in user from `GET /user`. `null` while signed out, while loading, or when the
   * backend does not serve `/user` yet (404); the frame then shows a neutral identity.
   */
  user: User | null;
  signIn: (token: string) => void;
  /** Ends the server session (when there is one), forgets the token and goes home. */
  signOut: () => Promise<void>;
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
        // An organization that requires single sign-on: its SSO page, then back here.
        onSsoRequired(header) {
          const to = ssoRequiredPath(header, `${window.location.pathname}${window.location.search}`);
          if (to && window.location.pathname !== to.split('?')[0]) void navRef.current(to);
        },
        onUnauthorized(e) {
          api.clearCache();
          session.clear();
          setToken(null);
          authMsg.current = e.message;
          void refreshRef.current();
          void navRef.current(loginPath(`${window.location.pathname}${window.location.search}`));
        },
      }),
  );

  // The browser session: `GET /session` on load and after every sign-in step.
  const [sessionUser, setSessionUser] = useState<User | null>(null);
  const [sessionSignedIn, setSessionSignedIn] = useState(false);
  const [csrf, setCsrf] = useState<string | null>(null);
  const refreshSession = useMemo(
    () => async () => {
      try {
        const s = await signin.session(api);
        setSessionSignedIn(s.signed_in);
        setSessionUser(s.signed_in ? s.user : null);
      } catch {
        // No web sign-in on this backend (older server, mock layer): token sign-in only.
        setSessionSignedIn(false);
        setSessionUser(null);
      }
      setCsrf(api.csrf);
    },
    [api],
  );
  const refreshRef = useRef(refreshSession);
  refreshRef.current = refreshSession;
  useEffect(() => {
    void refreshSession();
  }, [refreshSession]);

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

  const signedIn = Boolean(token) || sessionSignedIn;
  const value = useMemo<ApiState>(() => {
    return {
      api,
      rateLimit,
      token,
      signedIn,
      csrf,
      refreshSession,
      // With a token, `GET /user` answers for it; with only a session, the bootstrap's user.
      user: user ?? (token ? null : sessionUser),
      signIn(t) {
        api.clearCache();
        session.set(t);
        setToken(t);
      },
      async signOut() {
        if (sessionSignedIn) {
          try {
            await signin.signOut(api);
          } catch (e) {
            console.warn('sign-out failed', e);
          }
        }
        api.clearCache();
        session.clear();
        setToken(null);
        await refreshSession();
        void navRef.current('/');
      },
      takeAuthMessage() {
        const m = authMsg.current;
        authMsg.current = '';
        return m;
      },
    };
  }, [api, rateLimit, token, signedIn, csrf, refreshSession, user, sessionUser, sessionSignedIn]);

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useApi(): ApiState {
  const v = useContext(Ctx);
  if (!v) throw new Error('useApi outside ApiProvider');
  return v;
}
