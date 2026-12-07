/**
 * `/settings/sessions` and `/settings/sessions/:id` (settings/sessions.html.erb,
 * settings/sessions/show.html.erb): the web sessions of the account, newest activity first, with
 * "Your current session", the last access, "See more", and "Revoke" (sudo) for the others; the
 * detail page shows one session. Dropped: GitVault Mobile sessions and the location lookup (not
 * served); "Revoke all other sessions" is added for the session endpoint that does it.
 */
import { DeviceDesktopIcon } from '@primer/octicons-react';
import { Button, Flash, Label, Link as PrimerLink, Spinner } from '@primer/react';
import { clsx } from 'clsx';
import { useCallback, useEffect, useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router-dom';

import { signin, type WebSession } from '../../api/signin';
import { useApi } from '../../app/ApiContext';
import { BorderBox, BoxRow, Subhead } from '../settings/components';
import { agentSummary } from '../signin/helpers';
import { useSudo } from './Sudo';
import { UserSettingsLayout } from './UserSettingsLayout';
import styles from './UserSettings.module.css';

const date = (secs: number) => new Date(secs * 1000).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
const dateTime = (secs: number) => new Date(secs * 1000).toLocaleString();

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function SessionsPage() {
  const { api } = useApi();
  const { run, dialog } = useSudo();
  const [list, setList] = useState<WebSession[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const load = useCallback(() => {
    signin.sessions(api).then(
      (r) => setList([...r.sessions].sort((a, b) => Number(b.current) - Number(a.current) || b.accessed_at - a.accessed_at)),
      (e: unknown) => setError(errText(e)),
    );
  }, [api]);
  useEffect(load, [load]);

  const act = async (what: () => Promise<unknown>, done: string) => {
    setError(null);
    setNotice(null);
    try {
      const r = await run(what);
      if (r !== undefined) setNotice(done);
      load();
    } catch (e) {
      setError(errText(e));
    }
  };

  const others = list?.filter((s) => !s.current).length ?? 0;
  return (
    <UserSettingsLayout title="Sessions">
      {dialog}
      <Subhead as="h2">Sessions</Subhead>
      {notice ? (
        <Flash variant="success" className="mb-3">
          {notice}
        </Flash>
      ) : null}
      {error ? (
        <Flash variant="danger" className="mb-3" role="alert">
          {error}
        </Flash>
      ) : null}
      <Subhead
        as="h3"
        hideBorder
        actions={
          others > 0 ? (
            <Button size="small" variant="danger" onClick={() => void act(() => signin.revokeOthers(api), 'Revoked all other sessions.')}>
              Revoke all other sessions
            </Button>
          ) : null
        }
        description="This is a list of devices that have logged into your account. Revoke any sessions that you do not recognize."
      >
        Web sessions
      </Subhead>
      {list === null ? (
        error ? null : (
          <Spinner size="medium" />
        )
      ) : (
        <BorderBox as="ul">
          {list.map((s) => (
            <BoxRow key={s.id} as="li">
              <div className={styles.sessionRow}>
                <span className={clsx(styles.sessionIcon, s.recent && styles.sessionIconRecent)} title={s.recent ? 'Active in the last 24 hours' : undefined}>
                  <DeviceDesktopIcon size={24} />
                </span>
                <div className={styles.sessionMain}>
                  <div className={styles.sessionTitle}>
                    {s.last_ip || s.ip} {s.current ? <Label variant="success">Your current session</Label> : null}
                  </div>
                  <div className={styles.sessionMeta}>{agentSummary(s.user_agent)}</div>
                  <div className={styles.sessionMeta}>Last accessed on {date(s.accessed_at)}</div>
                </div>
                <div className={styles.actions}>
                  <Button as={Link} to={`/settings/sessions/${s.id}`} size="small">
                    See more
                  </Button>
                  {!s.current ? (
                    <Button size="small" variant="danger" onClick={() => void act(() => signin.revoke(api, s.id), 'Revoked the session.')}>
                      Revoke
                    </Button>
                  ) : null}
                </div>
              </div>
            </BoxRow>
          ))}
        </BorderBox>
      )}
    </UserSettingsLayout>
  );
}

export function SessionPage() {
  const { id = '' } = useParams();
  const { api } = useApi();
  const navigate = useNavigate();
  const { run, dialog } = useSudo();
  const [s, setS] = useState<WebSession | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    signin.sessionById(api, id).then(setS, (e: unknown) => setError(errText(e)));
  }, [api, id]);
  return (
    <UserSettingsLayout title="Session details">
      {dialog}
      <Subhead as="h2">
        <PrimerLink as={Link} to="/settings/sessions">
          Sessions
        </PrimerLink>{' '}
        / Session details
      </Subhead>
      {error ? (
        <Flash variant="danger" className="mb-3" role="alert">
          {error}
        </Flash>
      ) : null}
      {s ? (
        <BorderBox
          header={
            <div className={styles.sessionRow}>
              <span className={styles.sessionIcon}>
                <DeviceDesktopIcon size={24} />
              </span>
              <div className={styles.sessionMain}>
                <div className={styles.sessionTitle}>
                  {agentSummary(s.user_agent)} {s.current ? <Label variant="success">Your current session</Label> : null}
                </div>
              </div>
              {!s.current ? (
                <Button
                  size="small"
                  variant="danger"
                  onClick={() =>
                    void run(() => signin.revoke(api, s.id)).then(
                      (r) => r !== undefined && void navigate('/settings/sessions'),
                      (e: unknown) => setError(errText(e)),
                    )
                  }
                >
                  Revoke session
                </Button>
              ) : null}
            </div>
          }
        >
          <BoxRow>
            <dl className={styles.details}>
              <dt>Last accessed</dt>
              <dd>{dateTime(s.accessed_at)}</dd>
              <dt>Last IP address</dt>
              <dd>{s.last_ip}</dd>
              <dt>Signed in from</dt>
              <dd>{s.ip}</dd>
              <dt>Signed in</dt>
              <dd>{dateTime(s.created_at)}</dd>
              <dt>Expires</dt>
              <dd>{dateTime(s.expires_at)}</dd>
              <dt>Two-factor</dt>
              <dd>{s.two_factor_verified ? 'Verified with two-factor authentication' : 'Password only'}</dd>
              <dt>Device</dt>
              <dd>{s.user_agent || 'Unknown'}</dd>
            </dl>
          </BoxRow>
        </BorderBox>
      ) : error ? null : (
        <Spinner size="medium" />
      )}
    </UserSettingsLayout>
  );
}
