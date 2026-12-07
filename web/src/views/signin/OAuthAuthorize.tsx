/**
 * `GET /login/oauth/authorize` (oauth/authorize.html.erb): the consent page of the OAuth web
 * flow. The decision comes from the server's JSON (`/api/login/oauth/authorize`); a redirect
 * answer (already authorized, auto-approved, or an error for the client) is left to the browser
 * by loading the server URL itself. The form is a native POST to the server with the session's
 * CSRF token, so the server's 302 takes the browser to the application.
 *
 * Kept: heading, "{app} by {owner}" / "wants to access your {login} account", the requested
 * permissions, Cancel / "Authorize {owner}", "Authorizing will redirect to", the "Not owned or
 * operated by GitVault" note, the reauthorization (rate limited) heading, and the
 * invalid_redirect_uri "Be careful!" blankslate. Dropped: organization access, device warnings,
 * marketplace details (not served).
 */
import { AlertFillIcon, CircleSlashIcon, ShieldLockIcon } from '@primer/octicons-react';
import { Blankslate } from '@primer/react/experimental';
import { Button, Link as PrimerLink, Spinner } from '@primer/react';
import { useEffect, useState } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';

import { useApi } from '../../app/ApiContext';
import { loginPath } from '../../app/navigation';
import { UserAvatar } from '../../shell/UserAvatar';
import { consentFields, redirectOrigin, scopeText, type Decision } from './helpers';
import styles from './OAuthAuthorize.module.css';

export function OAuthAuthorize() {
  const { api, signedIn, csrf, refreshSession } = useApi();
  const { pathname, search } = useLocation();
  const navigate = useNavigate();
  const [decision, setDecision] = useState<Decision | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    document.title = 'Authorize application · GitVault';
    let live = true;
    const serverUrl = `${api.base}/login/oauth/authorize${search}`;
    void (async () => {
      await refreshSession();
      const res = await fetch(serverUrl, { credentials: 'same-origin', redirect: 'manual', headers: { Accept: 'application/json' } });
      if (!live) return;
      if (res.type === 'opaqueredirect' || (res.status >= 300 && res.status < 400)) {
        // Signed out → sign in, then come back here; otherwise let the browser follow the
        // server's redirect (to the application, with a code or an error).
        if (!api.csrf || !(await signedInNow())) {
          void navigate(loginPath(`${pathname}${search}`), { replace: true });
        } else {
          window.location.assign(serverUrl);
        }
        return;
      }
      if (!res.ok) {
        setError(res.status === 404 ? 'Not Found' : (await res.text()) || `HTTP ${res.status}`);
        return;
      }
      setDecision((await res.json()) as Decision);
    })().catch((e: unknown) => live && setError(e instanceof Error ? e.message : String(e)));
    return () => {
      live = false;
    };

    async function signedInNow(): Promise<boolean> {
      try {
        const r = await fetch(`${api.base}/session`, { credentials: 'same-origin', headers: { Accept: 'application/json' } });
        return ((await r.json()) as { signed_in?: boolean }).signed_in === true;
      } catch {
        return false;
      }
    }
    // Run once per authorize request.
  }, [search]);

  if (error) {
    return (
      <div className="container-md px-3 mt-4">
        <Blankslate border narrow>
          <Blankslate.Heading>{error}</Blankslate.Heading>
        </Blankslate>
      </div>
    );
  }
  if (!decision) {
    return (
      <div className="d-flex flex-justify-center py-6">
        <Spinner size="large" />
      </div>
    );
  }
  if (decision.decision === 'invalid_redirect_uri') {
    return (
      <div className="container-md px-3 mt-3">
        <Blankslate border narrow spacious>
          <Blankslate.Visual>
            <span className="fgColor-attention">
              <AlertFillIcon size="medium" />
            </span>
          </Blankslate.Visual>
          <Blankslate.Heading as="h2">Be careful!</Blankslate.Heading>
          <Blankslate.Description>
            {decision.rejection_reason === 'fragment_present' ? (
              <>
                <p>
                  The <code>redirect_uri</code> contains a hash fragment (<code>#</code>), which is not allowed.
                </p>
                <p>The application should update its registered callback URL to remove any hash fragments.</p>
              </>
            ) : (
              <>
                <p>
                  The <code>redirect_uri</code> is not associated with this application.
                </p>
                <p>The application might be misconfigured or could be trying to redirect you to a website you weren&apos;t expecting.</p>
              </>
            )}
          </Blankslate.Description>
        </Blankslate>
      </div>
    );
  }

  const d = decision;
  const owner = d.owner_login ?? 'its owner';
  const adding = d.authorized_scopes !== null && d.authorized_scopes.length > 0;
  return (
    <div className={styles.page}>
      <div className={styles.logos}>
        <UserAvatar login={d.owner_login ?? undefined} size={60} />
      </div>
      {d.rate_limited ? (
        <>
          <h1 className={styles.heading}>Reauthorization required</h1>
          <p className="fgColor-muted text-center">
            This application has made an unusually high number of requests to access your account. Please reauthorize the application to continue.
          </p>
        </>
      ) : (
        <h1 className={styles.heading}>{adding ? `${d.app_name} is requesting additional permissions` : `Authorize ${d.app_name}`}</h1>
      )}
      <div className={styles.box}>
        <div className={styles.body}>
          <div className={styles.who}>
            <span className={styles.whoAvatar}>
              <UserAvatar login={d.user_login ?? undefined} size={32} />
            </span>
            <strong>{d.app_name}</strong> by{' '}
            {d.owner_login ? (
              <PrimerLink href={`/${encodeURIComponent(d.owner_login)}`}>
                <strong>{d.owner_login}</strong>
              </PrimerLink>
            ) : (
              <strong>{owner}</strong>
            )}
            <small className={styles.whoSub}>
              {adding ? (
                'would like additional permissions to'
              ) : (
                <>
                  wants to access your <strong>{d.user_login ?? 'GitVault'}</strong> account
                </>
              )}
            </small>
          </div>
          <ul className={styles.scopes} aria-label="Requested permissions">
            {d.scopes.length === 0 ? (
              <li className={styles.scope}>
                <ShieldLockIcon />
                <span>
                  <strong>Public data only</strong>
                  <br />
                  <span className="fgColor-muted">Limited access to your public data</span>
                </span>
              </li>
            ) : (
              d.scopes.map((s) => (
                <li key={s} className={styles.scope}>
                  <ShieldLockIcon />
                  <span>
                    <strong>{scopeText(s)}</strong>
                    {scopeText(s) !== s ? <span className={styles.scopeName}> {s}</span> : null}
                  </span>
                </li>
              ))
            )}
          </ul>
          {adding ? (
            <>
              <h2 className={styles.subheading}>Existing access</h2>
              <ul className={styles.scopes}>
                {(d.authorized_scopes ?? []).map((s) => (
                  <li key={s} className={styles.scope}>
                    <ShieldLockIcon />
                    <span>{scopeText(s)}</span>
                  </li>
                ))}
              </ul>
            </>
          ) : null}
        </div>
        <div className={styles.footer}>
          <form method="post" action={`${api.base}/login/oauth/authorize`}>
            {consentFields(d, search, csrf).map(([k, v]) => (
              <input key={k} type="hidden" name={k} value={v} />
            ))}
            <div className={styles.buttons}>
              <Button type="submit" name="authorize" value="0" block>
                Cancel
              </Button>
              <Button type="submit" name="authorize" value="1" variant="primary" block disabled={!signedIn}>
                Authorize {owner}
              </Button>
            </div>
          </form>
          <p className={styles.redirect}>
            Authorizing will redirect to <br />
            <strong>{redirectOrigin(d.redirect_uri)}</strong>
          </p>
        </div>
      </div>
      <div className={styles.facts}>
        <span>
          <CircleSlashIcon /> <strong>Not</strong> owned or operated by GitVault
        </span>
        {d.app_url ? (
          <span>
            <PrimerLink href={d.app_url} rel="noopener noreferrer nofollow" target="_blank">
              {redirectOrigin(d.app_url)}
            </PrimerLink>
          </span>
        ) : null}
      </div>
    </div>
  );
}
