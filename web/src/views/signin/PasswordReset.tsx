/**
 * Password reset (password_resets/new, create, edit .html.erb):
 * - `/password_reset`: "Reset your password", the verified email field, "Send password reset
 *   email"; afterwards the server's confirmation (the same whether or not the address is known).
 * - `/password_reset/:token`: the link from the mail. An invalid or expired link shows the
 *   server's message; an account with two-factor authentication verifies a code first; then
 *   "Change password for @login" with the strength hint. Success returns to /login.
 */
import { DeviceMobileIcon } from '@primer/octicons-react';
import { Button, Flash, FormControl, Link as PrimerLink, Spinner, TextInput } from '@primer/react';
import { useEffect, useRef, useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router-dom';

import { signin, SignInError, type ResetLink } from '../../api/signin';
import { useApi } from '../../app/ApiContext';
import { AuthLayout, authStyles as styles, type AuthNotice } from './AuthLayout';

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function PasswordResetRequest() {
  const { api, refreshSession } = useApi();
  const [email, setEmail] = useState('');
  const [busy, setBusy] = useState(false);
  const [sent, setSent] = useState<string | null>(null);
  const [notice, setNotice] = useState<AuthNotice | null>(null);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    input.current?.focus();
    void refreshSession();
  }, [refreshSession]);

  if (sent) {
    return (
      <AuthLayout title="Reset your password">
        <p className="mb-3">{sent}</p>
        <Button as={Link} to="/login" block>
          Return to sign in
        </Button>
      </AuthLayout>
    );
  }
  return (
    <AuthLayout title="Reset your password" notice={notice}>
      <form
        onSubmit={(ev) => {
          ev.preventDefault();
          setBusy(true);
          setNotice(null);
          signin.requestReset(api, email.trim()).then(
            (r) => setSent(r.message),
            (e: unknown) => {
              setNotice({ variant: 'danger', text: errText(e) });
              setBusy(false);
            },
          );
        }}
      >
        <FormControl required>
          <FormControl.Label>Enter your user account&apos;s verified email address and we will send you a password reset link.</FormControl.Label>
          <TextInput ref={input} type="email" name="email" autoComplete="email" placeholder="Enter your email address" block value={email} onChange={(e) => setEmail(e.target.value)} />
        </FormControl>
        <Button type="submit" variant="primary" block className="mt-3" disabled={busy}>
          Send password reset email
        </Button>
      </form>
    </AuthLayout>
  );
}

export function PasswordResetEdit() {
  const { token = '' } = useParams();
  const { api, refreshSession } = useApi();
  const navigate = useNavigate();
  const [link, setLink] = useState<ResetLink | null>(null);
  const [invalid, setInvalid] = useState<string | null>(null);
  const [password, setPassword] = useState('');
  const [confirmation, setConfirmation] = useState('');
  const [otp, setOtp] = useState('');
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<AuthNotice | null>(null);
  const [errors, setErrors] = useState<string[]>([]);

  useEffect(() => {
    let live = true;
    void refreshSession();
    signin.resetLink(api, token).then(
      (l) => live && setLink(l),
      (e: unknown) => live && setInvalid(errText(e)),
    );
    return () => {
      live = false;
    };
  }, [api, token, refreshSession]);

  if (invalid) {
    return (
      <AuthLayout title="Reset your password" notice={{ variant: 'danger', text: invalid }}>
        <Button as={Link} to="/password_reset" block>
          Send a new password reset email
        </Button>
      </AuthLayout>
    );
  }
  if (!link) {
    return (
      <AuthLayout title="Reset your password">
        <div className="d-flex flex-justify-center">
          <Spinner size="medium" />
        </div>
      </AuthLayout>
    );
  }

  if (link.two_factor_required && !link.two_factor_passed) {
    return (
      <AuthLayout
        title="Two-factor authentication"
        icon={<DeviceMobileIcon size={32} />}
        description="Your account has two-factor authentication. Verify it to change your password."
        notice={notice}
      >
        <form
          onSubmit={(ev) => {
            ev.preventDefault();
            setBusy(true);
            setNotice(null);
            signin.resetTwoFactor(api, token, otp.trim()).then(
              () => {
                setBusy(false);
                setLink({ ...link, two_factor_passed: true });
              },
              (e: unknown) => {
                setOtp('');
                setBusy(false);
                if (e instanceof SignInError && e.status === 404) setInvalid(e.message);
                else setNotice({ variant: 'danger', text: errText(e) });
              },
            );
          }}
        >
          <FormControl required>
            <FormControl.Label>Authentication code</FormControl.Label>
            <TextInput name="otp" autoComplete="one-time-code" block value={otp} onChange={(e) => setOtp(e.target.value)} />
            <FormControl.Caption>A code from your authenticator app, or one of your recovery codes.</FormControl.Caption>
          </FormControl>
          <Button type="submit" variant="primary" block className="mt-3" disabled={busy}>
            Verify
          </Button>
        </form>
      </AuthLayout>
    );
  }

  return (
    <AuthLayout title={`Change password for @${link.login}`} notice={notice}>
      {errors.length ? (
        <Flash variant="danger" className="mb-3" role="alert">
          <ul className="ml-3">
            {errors.map((e) => (
              <li key={e}>{e}</li>
            ))}
          </ul>
        </Flash>
      ) : null}
      <form
        onSubmit={(ev) => {
          ev.preventDefault();
          setBusy(true);
          setNotice(null);
          setErrors([]);
          signin.resetPassword(api, token, password, confirmation).then(
            (r) => {
              void navigate('/login', { replace: true, state: { notice: { variant: 'success', text: r.message } } });
            },
            (e: unknown) => {
              setBusy(false);
              if (e instanceof SignInError && e.errors.length) setErrors(e.errors);
              else if (e instanceof SignInError && e.twoFactorRequired) setLink({ ...link, two_factor_passed: false });
              else if (e instanceof SignInError && e.status === 404) setInvalid(e.message);
              else setNotice({ variant: 'danger', text: errText(e) });
            },
          );
        }}
      >
        <FormControl required className={styles.Field}>
          <FormControl.Label>Password</FormControl.Label>
          <TextInput type="password" name="password" autoComplete="new-password" block value={password} onChange={(e) => setPassword(e.target.value)} />
        </FormControl>
        <FormControl required className={styles.Field}>
          <FormControl.Label>Confirm password</FormControl.Label>
          <TextInput type="password" name="password_confirmation" autoComplete="new-password" block value={confirmation} onChange={(e) => setConfirmation(e.target.value)} />
        </FormControl>
        <p className={styles.Hint}>{link.hint}</p>
        <Button type="submit" variant="primary" block className="mt-3" disabled={busy}>
          Change password
        </Button>
      </form>
      <p className="mt-3 mb-0 text-center f6">
        <PrimerLink as={Link} to="/login">
          Return to sign in
        </PrimerLink>
      </p>
    </AuthLayout>
  );
}
