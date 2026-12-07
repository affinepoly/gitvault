import { RepoIcon } from '@primer/octicons-react';
import { Button, FormControl, Heading, Link as PrimerLink, TextInput } from '@primer/react';
import { useEffect, useState } from 'react';
import { Link, useNavigate } from 'react-router-dom';
import { useApi } from '../app/ApiContext';
import { repoPath } from '../app/paths';
import { UserAvatar } from '../shell/UserAvatar';
import legacy from '../styles/legacy.module.css';
import { clsx } from 'clsx';

/** `owner/name`, also accepting a pasted `/owner/name/...` or full URL. */
export function parseRepoInput(v: string): { owner: string; repo: string } | null {
  const m = v.trim().replace(/^.*#\//, '').replace(/^https?:\/\/[^/]+\//, '').replace(/\.git$/, '').match(/^([^/\s]+)\/([^/\s]+)/);
  return m?.[1] && m[2] ? { owner: m[1], repo: m[2] } : null;
}

/**
 * Start page. The dashboard is not served yet: this offers "open a repository by owner/name".
 * The header greets the signed-in user once `GET /user` works; until then it stays neutral.
 */
export function Home() {
  const { signedIn, user } = useApi();
  const navigate = useNavigate();
  const [value, setValue] = useState('');
  const [invalid, setInvalid] = useState(false);
  useEffect(() => {
    document.title = 'GitVault';
  }, []);
  return (
    <div className="container-md px-3 py-6">
      <div className="d-flex flex-items-center gap-3 mb-4">
        {user ? <UserAvatar login={user.login} src={user.avatar_url} size={48} /> : null}
        <div>
          <Heading as="h1" className="f2 text-normal">
            {user ? `Welcome, ${user.name || user.login}` : 'Welcome to GitVault'}
          </Heading>
          {!signedIn ? (
            <p className="fgColor-muted mb-0">
              <PrimerLink as={Link} to="/login">
                Sign in
              </PrimerLink>{' '}
              to see private repositories.
            </p>
          ) : null}
        </div>
      </div>
      <div className={clsx(legacy.box, 'p-4')}>
        <form
          onSubmit={(ev) => {
            ev.preventDefault();
            const r = parseRepoInput(value);
            setInvalid(!r);
            if (r) void navigate(repoPath(r));
          }}
        >
          <FormControl>
            <FormControl.Label>Open a repository</FormControl.Label>
            <div className="d-flex gap-2 width-full">
              <TextInput
                leadingVisual={RepoIcon}
                placeholder="owner/name"
                value={value}
                onChange={(e) => setValue(e.target.value)}
                className="flex-1"
                block
                aria-invalid={invalid || undefined}
                autoFocus
              />
              <Button type="submit" variant="primary">
                Open
              </Button>
            </div>
            {invalid ? <FormControl.Validation variant="error">Enter the repository as owner/name, for example dev/hello.</FormControl.Validation> : <FormControl.Caption>For example dev/hello.</FormControl.Caption>}
          </FormControl>
        </form>
      </div>
    </div>
  );
}
