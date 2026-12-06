import { useEffect, useState } from 'react';
import { Link, useNavigate } from 'react-router-dom';
import { useApi } from '../app/ApiContext';

export function Home() {
  const { token } = useApi();
  const navigate = useNavigate();
  const [id, setId] = useState('');
  useEffect(() => {
    document.title = 'GitVault';
  }, []);
  return (
    <>
      <h1>Open a repository</h1>
      {token ? null : (
        <p className="muted">
          <Link to="/signin">Sign in</Link> to see private repositories.
        </p>
      )}
      <form
        className="stack"
        onSubmit={(ev) => {
          ev.preventDefault();
          void navigate(`/repo/${encodeURIComponent(id.trim())}`);
        }}
      >
        <label htmlFor="repo-id">Repository id</label>
        <input id="repo-id" inputMode="numeric" pattern="[0-9]+" required value={id} onChange={(e) => setId(e.target.value)} />
        <p className="muted">The API currently addresses repositories by numeric id (/repositories/{'{id}'}).</p>
        <div>
          <button type="submit" className="btn-primary">Open</button>
        </div>
      </form>
    </>
  );
}
