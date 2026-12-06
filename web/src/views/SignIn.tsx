import { useEffect, useRef, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { useApi } from '../app/ApiContext';

export function SignIn() {
  const { signIn, takeAuthMessage } = useApi();
  const navigate = useNavigate();
  const [msg] = useState(takeAuthMessage);
  const [token, setToken] = useState('');
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    document.title = 'Sign in · GitVault';
    input.current?.focus();
  }, []);
  return (
    <>
      <h1>Sign in with a token</h1>
      {msg ? <div className="error" role="alert">The server rejected the token: {msg}</div> : null}
      <form
        className="stack"
        onSubmit={(ev) => {
          ev.preventDefault();
          signIn(token.trim());
          void navigate('/');
        }}
      >
        <label htmlFor="token">Personal access token</label>
        <input id="token" ref={input} type="password" autoComplete="off" required aria-describedby="token-help" value={token} onChange={(e) => setToken(e.target.value)} />
        <p id="token-help" className="muted">
          Kept in this tab only (sessionStorage) and sent as an Authorization header. Closing the tab forgets it.
        </p>
        <div>
          <button type="submit" className="btn-primary">Sign in</button>
        </div>
      </form>
    </>
  );
}
