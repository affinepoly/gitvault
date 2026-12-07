/**
 * `/settings/security` and `/settings/two_factor_authentication` (settings/security, the
 * two_factor_authentication setup flow), reduced to what this server serves: the status, enabling
 * with an authenticator app (secret and `otpauth://` URI shown as text, a code to confirm, then the
 * recovery codes once), regenerating recovery codes, and disabling. Every change needs sudo mode;
 * enabling or disabling signs out the other sessions. Dropped: the QR code, SMS, security keys,
 * passkeys and the password change form (not served).
 */
import { Button, Flash, FormControl, Label, Spinner, TextInput } from '@primer/react';
import { useCallback, useEffect, useState } from 'react';

import { signin } from '../../api/signin';
import { useApi } from '../../app/ApiContext';
import { BorderBox, BoxRow, Note, Subhead } from '../settings/components';
import { useSudo } from './Sudo';
import { UserSettingsLayout } from './UserSettingsLayout';
import styles from './UserSettings.module.css';

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

function RecoveryCodes({ codes }: { codes: string[] }) {
  const download = () => {
    const url = URL.createObjectURL(new Blob([codes.join('\n') + '\n'], { type: 'text/plain' }));
    const a = document.createElement('a');
    a.href = url;
    a.download = 'gitvault-recovery-codes.txt';
    a.click();
    URL.revokeObjectURL(url);
  };
  return (
    <BoxRow>
      <Flash variant="warning" className="mb-3">
        Keep your recovery codes in a safe spot. They are shown only once. If you lose your device and these codes, you will lose access to your account.
      </Flash>
      <ul className={styles.codes} aria-label="Recovery codes">
        {codes.map((c) => (
          <li key={c}>{c}</li>
        ))}
      </ul>
      <div className="d-flex gap-2 mt-3">
        <Button size="small" onClick={download}>
          Download
        </Button>
        <Button size="small" onClick={() => void navigator.clipboard?.writeText(codes.join('\n'))}>
          Copy
        </Button>
      </div>
    </BoxRow>
  );
}

export function TwoFactorSettings() {
  const { api, refreshSession } = useApi();
  const { run, dialog } = useSudo();
  const [status, setStatus] = useState<{ enabled: boolean; recovery_codes_left: number } | null>(null);
  const [setup, setSetup] = useState<{ secret: string; provisioning_uri: string } | null>(null);
  const [otp, setOtp] = useState('');
  const [codes, setCodes] = useState<string[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(() => {
    signin.twoFactorStatus(api).then(setStatus, (e: unknown) => setError(errText(e)));
  }, [api]);
  useEffect(load, [load]);

  const act = async <T,>(what: () => Promise<T>, then: (r: T) => void) => {
    setBusy(true);
    setError(null);
    try {
      const r = await run(what);
      if (r !== undefined) then(r);
    } catch (e) {
      setError(errText(e));
    }
    setBusy(false);
  };

  return (
    <UserSettingsLayout title="Password and authentication">
      {dialog}
      <Subhead as="h2">Password and authentication</Subhead>
      {error ? (
        <Flash variant="danger" className="mb-3" role="alert">
          {error}
        </Flash>
      ) : null}
      <Subhead
        as="h3"
        hideBorder
        description="Two-factor authentication adds an additional layer of security to your account by requiring more than just a password to sign in."
      >
        Two-factor authentication{' '}
        {status ? <Label variant={status.enabled ? 'success' : 'secondary'}>{status.enabled ? 'Enabled' : 'Disabled'}</Label> : null}
      </Subhead>
      {status === null ? (
        error ? null : (
          <Spinner size="medium" />
        )
      ) : (
        <BorderBox>
          {codes ? <RecoveryCodes codes={codes} /> : null}
          {status.enabled ? (
            <>
              <BoxRow>
                <div className="d-flex flex-items-center gap-3">
                  <div className="flex-auto">
                    <strong>Authenticator app</strong>
                    <Note>Configured. Codes from the app are accepted at sign-in and for sudo mode.</Note>
                  </div>
                  <Button
                    variant="danger"
                    disabled={busy}
                    onClick={() =>
                      void act(
                        () => signin.twoFactorDisable(api),
                        () => {
                          setCodes(null);
                          void refreshSession();
                          load();
                        },
                      )
                    }
                  >
                    Disable
                  </Button>
                </div>
              </BoxRow>
              <BoxRow>
                <div className="d-flex flex-items-center gap-3">
                  <div className="flex-auto">
                    <strong>Recovery codes</strong>
                    <Note>{status.recovery_codes_left} unused recovery codes left.</Note>
                  </div>
                  <Button disabled={busy} onClick={() => void act(() => signin.recoveryCodes(api), (r) => {
                    setCodes(r.recovery_codes);
                    load();
                  })}>
                    Generate new recovery codes
                  </Button>
                </div>
              </BoxRow>
            </>
          ) : setup ? (
            <BoxRow>
              <p>Enter this setup key in your authenticator app or browser extension (no QR code yet):</p>
              <div className={styles.secret} aria-label="Setup key">
                {setup.secret}
              </div>
              <details className="mt-2 f6">
                <summary>Show the otpauth:// URI</summary>
                <div className={styles.secret}>{setup.provisioning_uri}</div>
              </details>
              <form
                className="mt-3"
                onSubmit={(ev) => {
                  ev.preventDefault();
                  void act(
                    () => signin.twoFactorEnable(api, otp.trim()),
                    (r) => {
                      setSetup(null);
                      setOtp('');
                      setCodes(r.recovery_codes);
                      void refreshSession();
                      load();
                    },
                  );
                }}
              >
                <FormControl required>
                  <FormControl.Label>Verify the code from the app</FormControl.Label>
                  <TextInput inputMode="numeric" autoComplete="one-time-code" maxLength={6} value={otp} onChange={(e) => setOtp(e.target.value.replace(/\D/g, ''))} />
                </FormControl>
                <div className="d-flex gap-2 mt-3">
                  <Button type="submit" variant="primary" disabled={busy || otp.length !== 6}>
                    Enable two-factor authentication
                  </Button>
                  <Button type="button" onClick={() => setSetup(null)}>
                    Cancel
                  </Button>
                </div>
              </form>
            </BoxRow>
          ) : (
            <BoxRow>
              <div className="d-flex flex-items-center gap-3">
                <div className="flex-auto">
                  <strong>Two-factor authentication is not enabled yet.</strong>
                  <Note>Use an authenticator app or browser extension to get two-factor authentication codes when prompted.</Note>
                </div>
                <Button variant="primary" disabled={busy} onClick={() => void act(() => signin.twoFactorSetup(api), setSetup)}>
                  Enable two-factor authentication
                </Button>
              </div>
            </BoxRow>
          )}
        </BorderBox>
      )}
    </UserSettingsLayout>
  );
}
