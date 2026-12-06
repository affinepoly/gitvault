/**
 * Webhook form fields, from /work/decoded/app/views/hooks/_webhook_form.html.erb with
 * _secret_field.html.erb (edit-hook-secret element, packages/edit-hook-secret-element),
 * _webhook_ssl_fields.html.erb (insecure SSL confirmation dialog) and _webhook_active.html.erb.
 *
 * Changes: Primer React FormControl/TextInput/Select/Checkbox replace the Primer ViewComponents;
 * the edit-hook-secret toggle is React state (the secret input only exists while editing, so an
 * untouched secret is never sent); the secret value is never displayed.
 */
import { LockIcon } from '@primer/octicons-react';
import { Banner, Button, Checkbox, Dialog, Flash, FormControl, Select, TextInput } from '@primer/react';
import { useState, type FormEvent, type ReactNode } from 'react';

import type { Hook, HookConfig } from '../../../api/settings/hooks';
import { ErrorBox } from '../../../components/common';
import { HOOK_EVENTS, WILDCARD, eventChoice, eventsFor, validateHookForm, type EventChoice, type HookFormErrors } from './hook-events';
import s from './hooks.module.css';

/** `Hooks::ShowView::CONTENT_TYPES`. */
const CONTENT_TYPES: [string, string][] = [
  ['application/json', 'json'],
  ['application/x-www-form-urlencoded', 'form'],
];

export interface HookFormValue {
  config: HookConfig;
  events: string[];
  active: boolean;
  /** `undefined` when the secret was not touched (keep it). */
  secret: string | undefined;
}

export function HookForm({
  hook,
  submitLabel,
  onSubmit,
  extraActions,
}: {
  hook?: Hook;
  submitLabel: string;
  onSubmit: (v: HookFormValue) => Promise<void>;
  extraActions?: ReactNode;
}) {
  const [url, setUrl] = useState(hook?.config.url ?? '');
  const [contentType, setContentType] = useState(hook?.config.content_type ?? 'form');
  const hasSecret = !!hook?.config.secret;
  const [editingSecret, setEditingSecret] = useState(false);
  const [secret, setSecret] = useState('');
  const [insecure, setInsecure] = useState(hook?.config.insecure_ssl === '1');
  const [confirmInsecure, setConfirmInsecure] = useState(false);
  const initialEvents = hook?.events ?? ['push'];
  const [choice, setChoice] = useState<EventChoice>(eventChoice(initialEvents));
  const [selected, setSelected] = useState<string[]>(initialEvents.filter((e) => e !== WILDCARD));
  const [active, setActive] = useState(hook?.active ?? true);
  const [errors, setErrors] = useState<HookFormErrors>({});
  const [error, setError] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const errs = validateHookForm(url, choice, selected);
    setErrors(errs);
    if (Object.keys(errs).length) return;
    setBusy(true);
    setError(null);
    try {
      const touched = hasSecret ? (editingSecret ? secret : undefined) : secret || undefined;
      await onSubmit({ config: { url: url.trim(), content_type: contentType, insecure_ssl: insecure ? '1' : '0' }, events: eventsFor(choice, selected), active, secret: touched });
    } catch (err) {
      setError(err);
      setBusy(false);
    }
  };

  const toggle = (type: string, on: boolean) => setSelected((cur) => (on ? [...cur, type] : cur.filter((t) => t !== type)));

  return (
    <form onSubmit={(e) => void submit(e)} noValidate>
      {error ? (
        <div className="mb-3">
          <ErrorBox error={error} />
        </div>
      ) : null}
      <p>
        We&apos;ll send a <code>POST</code> request to the URL below with details of any subscribed events. You can also specify which data format you&apos;d like to receive
        (JSON, <code>x-www-form-urlencoded</code>, <em>etc</em>). More information can be found in <a href="https://docs.gitvault.com/webhooks/">our developer documentation</a>.
      </p>
      <hr className={s.hr} />

      <FormControl required className="mb-3">
        <FormControl.Label>Payload URL</FormControl.Label>
        <TextInput
          block
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          placeholder="https://example.com/postreceive"
          autoComplete="off"
          validationStatus={errors.url ? 'error' : undefined}
        />
        {errors.url ? <FormControl.Validation variant="error">{errors.url}</FormControl.Validation> : null}
      </FormControl>

      <FormControl required className="mb-3">
        <FormControl.Label>Content type</FormControl.Label>
        <Select value={contentType} onChange={(e) => setContentType(e.target.value)}>
          {CONTENT_TYPES.map(([label, value]) => (
            <Select.Option key={value} value={value}>
              {label}
            </Select.Option>
          ))}
        </Select>
      </FormControl>

      {hasSecret && !editingSecret ? (
        <Banner
          title="Secret"
          hideTitle
          variant="info"
          description={
            <>
              There is currently a secret configured for this webhook. If you&apos;ve lost or forgotten this secret, you can change it, but be aware that any integrations
              using this secret will need to be updated.
            </>
          }
          primaryAction={<Banner.PrimaryAction onClick={() => setEditingSecret(true)}>Change secret</Banner.PrimaryAction>}
        />
      ) : (
        <div className={hasSecret ? 'mt-2' : undefined}>
          <FormControl>
            <FormControl.Label>Secret</FormControl.Label>
            <TextInput block type="password" value={secret} onChange={(e) => setSecret(e.target.value)} autoComplete="off" placeholder={hasSecret ? 'Leave blank to remove secret' : undefined} autoFocus={editingSecret} />
          </FormControl>
          {hasSecret ? (
            <Button
              className="mt-2"
              onClick={() => {
                setEditingSecret(false);
                setSecret('');
              }}
            >
              Cancel
            </Button>
          ) : null}
        </div>
      )}

      <hr className={s.hr} />
      <div className="my-3">
        <h3 className={s.sslTitle} id="ssl_verification">
          SSL verification
        </h3>
        <p className="note fgColor-muted f6 m-0">
          <LockIcon /> By default, we verify SSL certificates when delivering payloads.
        </p>
        <div className="mt-3">
          <label className={s.radioLabel}>
            <input type="radio" name="insecure_ssl" checked={!insecure} onChange={() => setInsecure(false)} aria-describedby="ssl_verification" />
            Enable SSL verification
          </label>
          <label className={`${s.radioLabel} ${s.radioDanger}`}>
            <input type="radio" name="insecure_ssl" checked={insecure} onChange={() => setConfirmInsecure(true)} aria-describedby="ssl_verification" />
            Disable <span className="f6">(not recommended)</span>
          </label>
        </div>
      </div>
      <hr className={s.hr} />

      <fieldset className={s.fieldset}>
        <legend>
          <strong id="web_hook_event_triggers">Which events would you like to trigger this webhook?</strong>
        </legend>
        <div className={s.choice}>
          <input type="radio" name="subscription-choice" id="hook-event-choice-push" checked={choice === 'push'} onChange={() => setChoice('push')} />
          <label htmlFor="hook-event-choice-push">
            Just the <code>push</code> event.
          </label>
        </div>
        <div className={s.choice}>
          <input type="radio" name="subscription-choice" id="hook-event-choice-everything" checked={choice === 'all'} onChange={() => setChoice('all')} />
          <label htmlFor="hook-event-choice-everything">
            Send me <strong>everything</strong>.
          </label>
        </div>
        <div className={s.choice}>
          <input type="radio" name="subscription-choice" id="hook-event-choice-individual" checked={choice === 'custom'} onChange={() => setChoice('custom')} />
          <label htmlFor="hook-event-choice-individual">Let me select individual events.</label>
        </div>
        {choice === 'custom' ? (
          <div className={s.eventGrid}>
            {HOOK_EVENTS.map((ev) => (
              <div key={ev.type} className={s.eventItem}>
                <label>
                  <input type="checkbox" checked={selected.includes(ev.type)} onChange={(e) => toggle(ev.type, e.target.checked)} />
                  {ev.name}
                  <span className={s.eventNote}>{ev.description}</span>
                </label>
              </div>
            ))}
          </div>
        ) : null}
        {errors.events ? (
          <Flash variant="danger" className="mt-3">
            {errors.events}
          </Flash>
        ) : null}
      </fieldset>
      <hr className={s.hr} />

      <div className="my-3">
        <FormControl>
          <Checkbox checked={active} onChange={(e) => setActive(e.target.checked)} />
          <FormControl.Label>Active</FormControl.Label>
          <FormControl.Caption>We will deliver event details when this hook is triggered.</FormControl.Caption>
        </FormControl>
      </div>

      <div className="d-flex gap-1">
        <Button type="submit" variant="primary" disabled={busy}>
          {submitLabel}
        </Button>
        {extraActions}
      </div>

      {confirmInsecure ? (
        <Dialog
          title="Are you sure?"
          onClose={() => setConfirmInsecure(false)}
          renderFooter={() => (
            <div className="p-3 border-top">
              <Button
                block
                variant="danger"
                onClick={() => {
                  setInsecure(true);
                  setConfirmInsecure(false);
                }}
              >
                Disable, I understand my webhooks may not be secure
              </Button>
            </div>
          )}
        >
          <Flash full variant="danger" style={{ margin: 'calc(var(--base-size-16) * -1) calc(var(--base-size-16) * -1) var(--base-size-16)' }}>
            <strong>Warning</strong>: Disabling SSL verification has serious implications.
          </Flash>
          SSL verification helps ensure that hook payloads are delivered to your URL endpoint securely, keeping your data away from prying eyes. Disabling this option is{' '}
          <strong>not recommended</strong>.
        </Dialog>
      ) : null}
    </form>
  );
}
