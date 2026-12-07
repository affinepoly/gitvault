/**
 * `/orgs/:org/sso/recover` and `/enterprises/:id/sso/recover` (orgs/identity_management/recover.html.erb):
 * an owner who has signed in with single sign-on before enters one of the organization's recovery
 * codes to skip single sign-on for a day, for example while the identity provider is down. Each code
 * works once.
 */
import { KeyIcon } from '@primer/octicons-react';
import { Button, FormControl, TextInput } from '@primer/react';
import { useEffect, useRef, useState } from 'react';
import { Navigate, useLocation, useNavigate } from 'react-router-dom';

import { SignInError } from '../../api/signin';
import { sso, ssoPagePath } from '../../api/sso';
import { useApi } from '../../app/ApiContext';
import { loginPath } from '../../app/navigation';
import { AuthLayout, authStyles, type AuthNotice } from '../signin/AuthLayout';
import { OwnerAvatar, useSsoOwner } from './SsoPrompt';
import styles from './Sso.module.css';

export function SsoRecover() {
  const { api } = useApi();
  const { kind, name } = useSsoOwner();
  const { pathname, search } = useLocation();
  const navigate = useNavigate();
  const [code, setCode] = useState('');
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<AuthNotice | null>(null);
  const [signedOut, setSignedOut] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    document.title = `Skip single sign-on for ${name} · GitVault`;
  }, [name]);

  if (signedOut) return <Navigate to={loginPath(`${pathname}${search}`)} replace />;

  const submit = async () => {
    setBusy(true);
    setNotice(null);
    try {
      const r = await sso.recover(api, kind, name, code.trim());
      void navigate(kind === 'orgs' ? `/${encodeURIComponent(name)}` : ssoPagePath(kind, name), {
        replace: true,
        state: { notice: { variant: 'success', text: r.message } },
      });
    } catch (e) {
      if (e instanceof SignInError && e.signInRequired) {
        setSignedOut(true);
        return;
      }
      setCode('');
      setNotice({ variant: 'danger', text: e instanceof Error ? e.message : String(e) });
      setBusy(false);
      input.current?.focus();
    }
  };

  return (
    <AuthLayout
      title={
        <>
          Skip single sign-on for <strong>{name}</strong>
        </>
      }
      icon={<OwnerAvatar kind={kind} name={name} />}
      description="If your IdP is unavailable enter a recovery code to skip single sign-on."
      notice={notice}
      after={
        <p className={authStyles.Callout}>
          <KeyIcon className={styles.CalloutIcon} />
          You can enter one of your recovery codes in case you lost access to your SAML IdP
        </p>
      }
    >
      <form
        onSubmit={(ev) => {
          ev.preventDefault();
          void submit();
        }}
      >
        <FormControl required>
          <FormControl.Label>Recovery code</FormControl.Label>
          <TextInput
            ref={input}
            name="recovery_code"
            autoComplete="off"
            autoFocus
            placeholder="XXXXX-XXXXX"
            block
            value={code}
            onChange={(e) => setCode(e.target.value)}
          />
        </FormControl>
        <Button type="submit" variant="primary" block className="mt-3" disabled={busy || !code.trim()}>
          {busy ? 'Verifying…' : 'Verify'}
        </Button>
      </form>
    </AuthLayout>
  );
}
