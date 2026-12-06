import { Button, Flash, FormControl, TextInput } from '@primer/react';
import { useEffect, useRef, useState } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { useApi } from '../app/ApiContext';
import { safeReturnTo } from '../app/navigation';
import { GitVaultMark } from '../shell/GitVaultMark';
import styles from './SignIn.module.css';

/** Token sign-in, in the layout of the legacy session page (logo, heading, form box). */
export function SignIn() {
  const { signIn, takeAuthMessage } = useApi();
  const navigate = useNavigate();
  const { search } = useLocation();
  const [msg] = useState(takeAuthMessage);
  const [token, setToken] = useState('');
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    document.title = 'Sign in · GitVault';
    input.current?.focus();
  }, []);
  return (
    <div className={styles.Page}>
      <div className={styles.Logo}>
        <GitVaultMark size={48} />
      </div>
      <h1 className={styles.Heading}>Sign in to GitVault</h1>
      {msg ? (
        <Flash variant="danger" className="mb-3" role="alert">
          The server rejected the token: {msg}
        </Flash>
      ) : null}
      <form
        className={styles.Box}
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
          <FormControl.Caption>Kept in this tab only (sessionStorage) and sent as an Authorization header. Closing the tab forgets it.</FormControl.Caption>
        </FormControl>
        <Button type="submit" variant="primary" block className="mt-3">
          Sign in
        </Button>
      </form>
    </div>
  );
}
