/**
 * The single sign-on prompt, `/orgs/:org/sso` and `/enterprises/:id/sso`
 * (orgs/identity_management/sso.html.erb, credential_authorized.html.erb): the organization's
 * avatar, "Single sign-on to <org>", and a Continue button that posts the sign-in form to the
 * server, which redirects to the identity provider. A failed sign-in comes back here with
 * `?error=`. With an active SSO session the page goes on to `return_to`; with an
 * `authorization_request` (from a token's `X-GitVault-SSO` answer) it authorizes the credential once
 * the SSO session is active. Owners get the recovery-code link.
 */
import { LockIcon, OrganizationIcon } from '@primer/octicons-react';
import { Avatar, Button, Link as PrimerLink } from '@primer/react';
import { useEffect, useRef, useState } from 'react';
import { Link, Navigate, useLocation, useNavigate, useParams } from 'react-router-dom';

import { org as fetchOrg } from '../../api/orgs';
import { SignInError } from '../../api/signin';
import { initiatePath, sso, SSO_ERRORS, type SsoKind, type SsoStatus } from '../../api/sso';
import { useApi } from '../../app/ApiContext';
import { loginPath } from '../../app/navigation';
import { localPath } from '../../api/signin';
import { Loading } from '../../components/common';
import { AuthLayout, authStyles, type AuthNotice } from '../signin/AuthLayout';
import styles from './Sso.module.css';

/** The route's owner: an organization login or an enterprise id. */
export function useSsoOwner(): { kind: SsoKind; name: string } {
  const { org, id } = useParams();
  return org !== undefined ? { kind: 'orgs', name: org } : { kind: 'enterprises', name: id ?? '' };
}

/** The organization's avatar (60px, as legacy), or the enterprise icon. */
export function OwnerAvatar({ kind, name }: { kind: SsoKind; name: string }) {
  const { api } = useApi();
  const [src, setSrc] = useState<string | null>(null);
  useEffect(() => {
    if (kind !== 'orgs') return;
    let live = true;
    fetchOrg(api, name).then(
      (o) => live && setSrc(o.avatar_url ?? null),
      () => {},
    );
    return () => {
      live = false;
    };
  }, [api, kind, name]);
  return src ? <Avatar src={src} size={60} square alt="" /> : <OrganizationIcon size={48} />;
}

export function SsoPrompt() {
  const { api, csrf } = useApi();
  const { kind, name } = useSsoOwner();
  const { pathname, search } = useLocation();
  const navigate = useNavigate();
  const params = new URLSearchParams(search);
  const authRequest = params.get('authorization_request');
  const returnTo = localPath(params.get('return_to'), '');
  const error = params.get('error');
  const [status, setStatus] = useState<SsoStatus | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [signedOut, setSignedOut] = useState(false);
  const [authorized, setAuthorized] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const token = useRef<HTMLInputElement>(null);

  useEffect(() => {
    let live = true;
    sso.status(api, kind, name, authRequest).then(
      (s) => {
        if (!live) return;
        if ('redirect' in s) {
          void navigate(localPath(s.redirect, '/'), { replace: true });
          return;
        }
        if (s.active && !authRequest && returnTo) {
          void navigate(returnTo, { replace: true });
          return;
        }
        setStatus(s);
      },
      (e: unknown) => {
        if (!live) return;
        if (e instanceof SignInError && e.signInRequired) setSignedOut(true);
        else setFailure(e instanceof Error ? e.message : String(e));
      },
    );
    return () => {
      live = false;
    };
  }, [api, kind, name, authRequest, returnTo, navigate]);

  const label = status?.name ?? name;
  useEffect(() => {
    document.title = `Sign in to ${label} · GitVault`;
  }, [label]);

  if (signedOut) return <Navigate to={loginPath(`${pathname}${search}`)} replace />;

  const notice: AuthNotice | null = failure
    ? { variant: 'danger', text: failure }
    : error
      ? { variant: 'danger', text: SSO_ERRORS[error] ?? SSO_ERRORS.invalid! }
      : status && !status.protocol
        ? { variant: 'warning', text: SSO_ERRORS.not_configured! }
        : null;

  const authorize = async () => {
    if (!authRequest) return;
    setBusy(true);
    try {
      const r = await sso.authorize(api, kind, name, authRequest);
      setAuthorized(r.credential_type);
    } catch (e) {
      setFailure(e instanceof Error ? e.message : String(e));
    }
    setBusy(false);
  };

  if (authorized) {
    return (
      <AuthLayout
        title={
          <>
            Credential authorized to access <strong>{label}</strong>
          </>
        }
        icon={<OwnerAvatar kind={kind} name={name} />}
      >
        <p className={styles.Lead}>Your {authorized} is now authorized to access this organization.</p>
        <Button as={Link} to={returnTo || '/'} variant="primary" block>
          Continue
        </Button>
      </AuthLayout>
    );
  }

  const credential = status?.authorization;
  // With a credential to authorize, come back here after the identity provider; else go on.
  const comeBack = authRequest ? `${pathname}?${new URLSearchParams({ authorization_request: authRequest, ...(returnTo ? { return_to: returnTo } : {}) }).toString()}` : returnTo;
  const description = !status ? null : authRequest ? (
    credential?.valid ? (
      <>Single sign-on to authorize the {credential.credential_type ?? 'credential'}.</>
    ) : (
      <>
        You’re trying to authorize your credentials but your request is <strong>expired or invalid</strong>. Try again.
      </>
    )
  ) : (
    <>Authenticate your account by logging into {label}’s single sign-on provider.</>
  );

  return (
    <AuthLayout
      title={
        <>
          Single sign-on to <strong>{label}</strong>
        </>
      }
      icon={<OwnerAvatar kind={kind} name={name} />}
      notice={notice}
      after={
        <>
          {authRequest && credential?.valid ? (
            <div className={styles.Scopes}>
              <LockIcon className={styles.ScopesIcon} />
              <div>
                By authorizing, owners of {label} will be able to see this {credential.credential_type ?? 'credential'}’s <strong>access scopes</strong> and when it
                was <strong>last used</strong>.
              </div>
            </div>
          ) : null}
          {status?.admin && status.protocol === 'saml' ? (
            <p className={authStyles.Callout}>
              Unable to single sign-on?{' '}
              <PrimerLink as={Link} to={`/${kind}/${encodeURIComponent(name)}/sso/recover`} inline>
                Use a recovery code
              </PrimerLink>
              .
            </p>
          ) : null}
        </>
      }
    >
      {!status ? (
        failure ? null : <Loading label="Loading…" />
      ) : (
        <>
          <p id="sso-description" className={styles.Lead}>
            {description}
          </p>
          {status.active && authRequest && credential?.valid ? (
            <Button variant="primary" block disabled={busy} onClick={() => void authorize()} aria-describedby="sso-description">
              {busy ? 'Authorizing…' : 'Authorize'}
            </Button>
          ) : status.protocol ? (
            <form
              method="post"
              action={initiatePath(kind, name, status.protocol)}
              onSubmit={() => {
                // The token may have been re-keyed since render (sudo, two-factor changes).
                if (token.current) token.current.value = api.getCsrf() ?? csrf ?? '';
              }}
            >
              <input ref={token} type="hidden" name="authenticity_token" defaultValue={csrf ?? ''} />
              {comeBack ? <input type="hidden" name="return_to" value={comeBack} /> : null}
              <Button type="submit" variant="primary" block autoFocus aria-describedby="sso-description">
                Continue
              </Button>
            </form>
          ) : null}
        </>
      )}
    </AuthLayout>
  );
}
