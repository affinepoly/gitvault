/**
 * Sudo mode (sessions/sudo, the "Confirm access" dialog of `sudo_required` actions): the password,
 * or a code from the authenticator app. `useSudo().run(action)` runs a settings action and, when
 * the server answers `sudo_required`, asks for confirmation and retries once it is granted.
 * Recovery codes are not accepted for sudo (legacy).
 */
import { Button, Dialog, Flash, FormControl, Link as PrimerLink, TextInput } from '@primer/react';
import { useCallback, useRef, useState, type ReactNode } from 'react';

import { signin, SignInError } from '../../api/signin';
import { useApi } from '../../app/ApiContext';

type Pending = { resolve: (ok: boolean) => void };

export function useSudo(): { run: <T>(action: () => Promise<T>) => Promise<T | undefined>; dialog: ReactNode } {
  const [pending, setPending] = useState<Pending | null>(null);
  const ask = useCallback(() => new Promise<boolean>((resolve) => setPending({ resolve })), []);
  const run = useCallback(
    async <T,>(action: () => Promise<T>): Promise<T | undefined> => {
      try {
        return await action();
      } catch (e) {
        if (!(e instanceof SignInError && e.sudoRequired)) throw e;
        if (!(await ask())) return undefined;
        return await action();
      }
    },
    [ask],
  );
  const dialog = pending ? (
    <SudoDialog
      onDone={(ok) => {
        pending.resolve(ok);
        setPending(null);
      }}
    />
  ) : null;
  return { run, dialog };
}

export function SudoDialog({ onDone }: { onDone: (granted: boolean) => void }) {
  const { api, refreshSession } = useApi();
  const [useApp, setUseApp] = useState(false);
  const [value, setValue] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const confirm = async () => {
    setBusy(true);
    setError(null);
    try {
      if (useApp) await signin.sudoOtp(api, value.trim());
      else await signin.sudoPassword(api, value);
      // The session was re-keyed: the context picks up the new CSRF token.
      await refreshSession();
      onDone(true);
    } catch (e) {
      setValue('');
      setBusy(false);
      setError(e instanceof Error ? e.message : String(e));
      input.current?.focus();
    }
  };
  return (
    <Dialog
      title="Confirm access"
      onClose={() => onDone(false)}
      width="small"
      initialFocusRef={input}
      renderFooter={() => (
        <Dialog.Footer>
          <Button variant="primary" block disabled={busy || !value} onClick={() => void confirm()}>
            {useApp ? 'Verify' : 'Confirm'}
          </Button>
        </Dialog.Footer>
      )}
    >
      <form
        onSubmit={(ev) => {
          ev.preventDefault();
          void confirm();
        }}
      >
        {error ? (
          <Flash variant="danger" className="mb-3" role="alert">
            {error}
          </Flash>
        ) : null}
        {useApp ? (
          <FormControl required>
            <FormControl.Label>Authentication code</FormControl.Label>
            <TextInput ref={input} inputMode="numeric" autoComplete="one-time-code" block value={value} onChange={(e) => setValue(e.target.value)} />
            <FormControl.Caption>Open your two-factor authenticator (TOTP) app or browser extension to view your authentication code.</FormControl.Caption>
          </FormControl>
        ) : (
          <FormControl required>
            <FormControl.Label>Password</FormControl.Label>
            <TextInput ref={input} type="password" autoComplete="current-password" block value={value} onChange={(e) => setValue(e.target.value)} />
          </FormControl>
        )}
        <p className="mt-3 mb-0 f6 fgColor-muted">
          <PrimerLink
            as="button"
            type="button"
            onClick={() => {
              setUseApp(!useApp);
              setValue('');
              setError(null);
            }}
          >
            {useApp ? 'Use your password' : 'Use your authenticator app'}
          </PrimerLink>
        </p>
        <p className="mt-2 mb-0 f6 fgColor-muted">You are entering sudo mode. You will not be asked for your password again for a few hours.</p>
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}
