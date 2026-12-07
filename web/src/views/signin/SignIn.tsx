/**
 * `GET /login` (sessions/new.html.erb, sessions/_password_sign_in.html.erb): "Sign in to
 * GitVault", the username-or-email and password fields with "Forgot password?" on the password
 * label's line, "Sign in". The form posts to `POST /session`; a second factor continues at
 * `/sessions/two-factor`. Dropped: passkeys, social sign-in and the sign-up callout (not served).
 * Token sign-in stays as a development fallback behind the secondary link (`/login/token`).
 */
import { Button, FormControl, Link as PrimerLink, TextInput } from '@primer/react';
import { useEffect, useRef, useState } from 'react';
import { Link, useLocation, useNavigate } from 'react-router-dom';

import { localPath, signin, SignInError } from '../../api/signin';
import { useApi } from '../../app/ApiContext';
import { safeReturnTo } from '../../app/navigation';
import { twoFactorPath } from './helpers';
import { AuthLayout, authStyles as styles, useRouteNotice, type AuthNotice } from './AuthLayout';

export function SignIn() {
  const { api, refreshSession, takeAuthMessage } = useApi();
  const navigate = useNavigate();
  const { search } = useLocation();
  const handed = useRouteNotice();
  const [notice, setNotice] = useState<AuthNotice | null>(() => {
    const m = takeAuthMessage();
    return handed ?? (m ? { variant: 'danger', text: m } : null);
  });
  const [login, setLogin] = useState('');
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    input.current?.focus();
    // A fresh CSRF token for the form (sets the signed-out CSRF cookie when missing).
    void refreshSession();
  }, [refreshSession]);

  const submit = async () => {
    setBusy(true);
    setNotice(null);
    try {
      if (!api.csrf) await refreshSession();
      const returnTo = safeReturnTo(search);
      const r = await signin.signIn(api, login.trim(), password, returnTo === '/' ? undefined : returnTo);
      if (r.status === 'two_factor_required') {
        void navigate(twoFactorPath(search));
        return;
      }
      await refreshSession();
      void navigate(localPath(r.return_to, returnTo), { replace: true });
    } catch (e) {
      setPassword('');
      setNotice({ variant: 'danger', text: e instanceof SignInError ? e.message : String(e) });
      setBusy(false);
    }
  };

  return (
    <AuthLayout
      title="Sign in to GitVault"
      notice={notice}
      after={
        <p className={styles.Secondary}>
          <PrimerLink as={Link} to={`/login/token${search}`} muted>
            Sign in with a personal access token (development)
          </PrimerLink>
        </p>
      }
    >
      <form
        onSubmit={(ev) => {
          ev.preventDefault();
          void submit();
        }}
      >
        <FormControl required className={styles.Field}>
          <FormControl.Label>Username or email address</FormControl.Label>
          <TextInput
            ref={input}
            name="login"
            autoComplete="username"
            autoCapitalize="off"
            autoCorrect="off"
            block
            value={login}
            onChange={(e) => setLogin(e.target.value)}
          />
        </FormControl>
        <div className={`${styles.Field} ${styles.LabelRow}`}>
          <FormControl required>
            <FormControl.Label>Password</FormControl.Label>
            <TextInput type="password" name="password" autoComplete="current-password" block value={password} onChange={(e) => setPassword(e.target.value)} />
          </FormControl>
          <PrimerLink as={Link} to="/password_reset" className={styles.LabelLink} id="forgot-password">
            Forgot password?
          </PrimerLink>
        </div>
        <Button type="submit" variant="primary" block className="mt-3" disabled={busy}>
          {busy ? 'Signing in…' : 'Sign in'}
        </Button>
      </form>
    </AuthLayout>
  );
}
