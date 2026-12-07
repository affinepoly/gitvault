/**
 * `/login/token`: the development fallback, a personal access token kept in this tab
 * (sessionStorage) and sent as an Authorization header. Not a legacy page.
 */
import { Button, FormControl, Link as PrimerLink, TextInput } from '@primer/react';
import { useEffect, useRef, useState } from 'react';
import { Link, useLocation, useNavigate } from 'react-router-dom';

import { useApi } from '../../app/ApiContext';
import { safeReturnTo } from '../../app/navigation';
import { AuthLayout, authStyles as styles } from './AuthLayout';

export function TokenSignIn() {
  const { signIn, takeAuthMessage } = useApi();
  const navigate = useNavigate();
  const { search } = useLocation();
  const [msg] = useState(takeAuthMessage);
  const [token, setToken] = useState('');
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    input.current?.focus();
  }, []);
  return (
    <AuthLayout
      title="Sign in with a token"
      notice={msg ? { variant: 'danger', text: `The server rejected the token: ${msg}` } : null}
      after={
        <p className={styles.Secondary}>
          <PrimerLink as={Link} to={`/login${search}`} muted>
            Sign in with your password
          </PrimerLink>
        </p>
      }
    >
      <form
        onSubmit={(ev) => {
          ev.preventDefault();
          signIn(token.trim());
          // Back to the page that asked for sign-in (`/login?return_to=`, legacy session flow).
          void navigate(safeReturnTo(search), { replace: true });
        }}
      >
        <FormControl required>
          <FormControl.Label>Personal access token</FormControl.Label>
          <TextInput ref={input} type="password" autoComplete="off" block value={token} onChange={(e) => setToken(e.target.value)} />
          <FormControl.Caption>Development only. Kept in this tab (sessionStorage) and sent as an Authorization header. Closing the tab forgets it.</FormControl.Caption>
        </FormControl>
        <Button type="submit" variant="primary" block className="mt-3">
          Sign in
        </Button>
      </form>
    </AuthLayout>
  );
}
