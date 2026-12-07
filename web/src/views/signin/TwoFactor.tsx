/**
 * The second sign-in step: `/sessions/two-factor` (sessions/two_factor_app_prompt.html.erb,
 * sessions/totp/_app_prompt.html.erb) asks for the authenticator code; `/sessions/two-factor/recovery`
 * (sessions/two_factor_recover_prompt.html.erb) for a recovery code. An expired half-finished
 * sign-in goes back to /login with the server's message. Dropped: SMS, security keys, GitVault
 * Mobile (not served).
 */
import { DeviceMobileIcon, KeyIcon } from '@primer/octicons-react';
import { Button, FormControl, Link as PrimerLink, TextInput } from '@primer/react';
import { useEffect, useRef, useState } from 'react';
import { Link, useLocation, useNavigate } from 'react-router-dom';

import { localPath, signin, SignInError } from '../../api/signin';
import { useApi } from '../../app/ApiContext';
import { safeReturnTo } from '../../app/navigation';
import { AuthLayout, authStyles as styles, type AuthNotice } from './AuthLayout';
import { twoFactorPath } from './helpers';

export function TwoFactor({ recovery = false }: { recovery?: boolean }) {
  const { api, refreshSession } = useApi();
  const navigate = useNavigate();
  const { search } = useLocation();
  const [code, setCode] = useState('');
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<AuthNotice | null>(null);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    input.current?.focus();
    setCode('');
    setNotice(null);
  }, [recovery]);

  const submit = async () => {
    setBusy(true);
    setNotice(null);
    try {
      const r = recovery ? await signin.recovery(api, code.trim()) : await signin.twoFactor(api, code.trim());
      await refreshSession();
      void navigate(localPath(r.status === 'signed_in' ? r.return_to : null, safeReturnTo(search)), { replace: true });
    } catch (e) {
      if (e instanceof SignInError && e.restart) {
        void navigate(`/login${search}`, { replace: true, state: { notice: { variant: 'danger', text: e.message } } });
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
      title={recovery ? 'Two-factor recovery' : 'Two-factor authentication'}
      icon={recovery ? <KeyIcon size={32} /> : <DeviceMobileIcon size={32} />}
      notice={notice}
      after={
        <div className={styles.Callout}>
          {recovery ? (
            <PrimerLink as={Link} to={twoFactorPath(search)}>
              Use your authenticator app
            </PrimerLink>
          ) : (
            <>
              <p className="mb-1">Having problems?</p>
              <PrimerLink as={Link} to={twoFactorPath(search, true)}>
                Use a recovery code
              </PrimerLink>
            </>
          )}
        </div>
      }
    >
      <form
        onSubmit={(ev) => {
          ev.preventDefault();
          void submit();
        }}
      >
        {recovery ? (
          <FormControl required>
            <FormControl.Label>Recovery code</FormControl.Label>
            <TextInput ref={input} name="recovery_code" autoComplete="off" placeholder="XXXXX-XXXXX" block value={code} onChange={(e) => setCode(e.target.value)} />
            <FormControl.Caption>
              If you are unable to access your mobile device, enter one of your recovery codes to verify your identity.
            </FormControl.Caption>
          </FormControl>
        ) : (
          <FormControl required>
            <FormControl.Label>Authentication code</FormControl.Label>
            <TextInput
              ref={input}
              name="app_otp"
              inputMode="numeric"
              autoComplete="one-time-code"
              pattern="[0-9]{6}"
              maxLength={6}
              placeholder="XXXXXX"
              block
              value={code}
              onChange={(e) => setCode(e.target.value.replace(/\D/g, ''))}
            />
            <FormControl.Caption>Open your two-factor authenticator (TOTP) app or browser extension to view your authentication code.</FormControl.Caption>
          </FormControl>
        )}
        <Button type="submit" variant="primary" block className="mt-3" disabled={busy}>
          {busy ? 'Verifying…' : 'Verify'}
        </Button>
      </form>
    </AuthLayout>
  );
}

export function TwoFactorRecovery() {
  return <TwoFactor recovery />;
}
