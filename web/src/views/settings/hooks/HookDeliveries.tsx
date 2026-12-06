/**
 * Recent deliveries of a webhook, from /work/decoded/app/views/hook_deliveries/:
 * index.html.erb (the `.boxed-group-list` or the empty-state paragraph), _delivery_log.html.erb
 * (a `<details>` row per delivery: status icon, package icon and GUID, activity title,
 * redelivery label, delivered-at time and the ellipsis expander; the body loads on open),
 * _webhook_delivery.html.erb (UnderlinePanels with Request and Response tabs, headers and payload,
 * the response status chip, Redeliver and "Completed in N seconds.") and _redeliver_button.html.erb
 * ("Redeliver payload?" dialog).
 *
 * Changes: data from `GET .../hooks/{id}/deliveries` and `.../deliveries/{id}`; payloads are
 * pretty-printed JSON text (no server-side highlighting); outage notices and the delivery search
 * bar (not on repository hooks) are omitted; cursor pagination is not offered (first 30).
 */
import { AlertIcon, CheckIcon, ClockIcon, DotFillIcon, PackageIcon } from '@primer/octicons-react';
import { Button, Label, Spinner } from '@primer/react';
import { UnderlinePanels } from '@primer/react/experimental';
import { useState } from 'react';

import { useApi } from '../../../app/ApiContext';
import { hookDeliveries, hookDelivery, redeliver, type Hook, type HookDelivery, type HookDeliveryItem } from '../../../api/settings/hooks';
import { Async, ErrorBox } from '../../../components/common';
import { useCurrentRepo } from '../../../repos/RepoContext';
import { SettingsAsync, useSettingsData } from '../components';
import { ConfirmDialog } from './ConfirmDialog';
import s from './hooks.module.css';

/** `strftime("%Y-%m-%d %H:%M:%S")` in local time. */
export function deliveryTime(iso: string): string {
  const d = new Date(iso);
  const p = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
}

/** `Hooks::DeliveryView#activity_title`: `event` or `event.action`. */
export const activityTitle = (d: Pick<HookDeliveryItem, 'event' | 'action'>) => (d.action ? `${d.event}.${d.action}` : d.event);

const statusOf = (d: HookDeliveryItem) => (d.status_code === 0 && d.status === 'pending' ? 'pending' : d.status_code >= 200 && d.status_code < 300 ? 'success' : 'failure');

export function HookDeliveries({ hook }: { hook: Hook }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const [version, setVersion] = useState(0);
  const state = useSettingsData(() => hookDeliveries(api, loc, hook.id), [api, loc, hook.id, version]);
  return (
    <SettingsAsync state={state} label="Loading deliveries…">
      {(list) =>
        list.length ? (
          <ul className={s.deliveries}>
            {list.map((d) => (
              <DeliveryRow key={d.id} hook={hook} delivery={d} onRedelivered={() => setVersion((v) => v + 1)} />
            ))}
          </ul>
        ) : (
          <p>Detailed delivery information will be shown here once the hook has been triggered.</p>
        )
      }
    </SettingsAsync>
  );
}

function DeliveryRow({ hook, delivery: d, onRedelivered }: { hook: Hook; delivery: HookDeliveryItem; onRedelivered: () => void }) {
  const [open, setOpen] = useState(false);
  const status = statusOf(d);
  return (
    <li className={s.deliveryItem}>
      <details onToggle={(e) => setOpen((e.currentTarget as HTMLDetailsElement).open)}>
        <summary className={s.deliverySummary}>
          <span className={s[`status-${status}`]}>{status === 'pending' ? <DotFillIcon /> : status === 'success' ? <CheckIcon /> : <AlertIcon />}</span>
          <span className={s.deliveryGuid}>
            <PackageIcon />
            {d.guid}
          </span>
          <span className={s.deliveryTitle}>{activityTitle(d)}</span>
          {d.redelivery ? <Label variant="accent">redelivery</Label> : null}
          <span className={s.deliveryWhen}>
            <time className={s.deliveryTime} dateTime={d.delivered_at}>
              {deliveryTime(d.delivered_at)}
            </time>
            <span className={s.expander} aria-hidden="true">
              &hellip;
            </span>
          </span>
        </summary>
        {open ? <DeliveryDetail hook={hook} id={d.id} onRedelivered={onRedelivered} /> : null}
      </details>
    </li>
  );
}

const pretty = (v: unknown) => {
  if (typeof v === 'string') {
    try {
      return JSON.stringify(JSON.parse(v), null, 2);
    } catch {
      return v;
    }
  }
  return JSON.stringify(v, null, 2);
};

const headerText = (h: Record<string, string>) =>
  Object.entries(h)
    .map(([k, v]) => `${k}: ${v}`)
    .join('\n');

function DeliveryDetail({ hook, id, onRedelivered }: { hook: Hook; id: number; onRedelivered: () => void }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const state = useSettingsData(() => hookDelivery(api, loc, hook.id, id), [api, loc, hook.id, id]);
  if (state.status === 'loading')
    return (
      <p className="text-center mt-3" aria-busy="true">
        <Spinner size="small" />
      </p>
    );
  if (state.status === 'error')
    return (
      <div className="mt-2">
        <ErrorBox error={new Error("Sorry, something went wrong and we weren't able to fetch this delivery's details.")} />
      </div>
    );
  return (
    <Async state={state}>
      {(d) => <DeliveryPanels hook={hook} delivery={d} onRedelivered={onRedelivered} />}
    </Async>
  );
}

function DeliveryPanels({ hook, delivery: d, onRedelivered }: { hook: Hook; delivery: HookDelivery; onRedelivered: () => void }) {
  const hasResponse = d.status_code > 0;
  const success = d.status_code >= 200 && d.status_code < 300;
  const payloadEmpty = d.request.payload === null || d.request.payload === undefined;
  return (
    <div className={`${s.deliveryBody} mt-2`}>
      <UnderlinePanels aria-label="Hook request and response">
        <UnderlinePanels.Tab>Request</UnderlinePanels.Tab>
        {hasResponse ? (
          <UnderlinePanels.Tab>
            Response <span className={`${s.code} ${success ? s.codeSuccess : s.codeDanger}`}>{d.status_code}</span>
          </UnderlinePanels.Tab>
        ) : null}
        <UnderlinePanels.Panel className="mt-2">
          {hasResponse ? null : (
            <div className="mb-2">
              <ErrorBox error={new Error(`We couldn't deliver this payload: ${d.status}`)} />
            </div>
          )}
          {hasResponse ? (
            <>
              <span className={s.panelLabel}>Headers</span>
              <pre className={s.pre} tabIndex={0}>
                <strong>Request URL:</strong> {d.url}
                {'\n'}
                <strong>Request method:</strong> POST{'\n'}
                {headerText(d.request.headers)}
              </pre>
            </>
          ) : null}
          <span className={s.panelLabel}>Payload</span>
          <pre className={s.pre} tabIndex={0}>
            {pretty(d.request.payload)}
          </pre>
        </UnderlinePanels.Panel>
        {hasResponse ? (
          <UnderlinePanels.Panel className="mt-2">
            <span className={s.panelLabel}>Headers</span>
            <pre className={s.pre} tabIndex={0}>
              {headerText(d.response.headers)}
            </pre>
            <span className={s.panelLabel}>Body</span>
            <pre className={s.pre} tabIndex={0}>
              {d.response.payload ?? ''}
            </pre>
          </UnderlinePanels.Panel>
        ) : null}
      </UnderlinePanels>
      <div className={s.deliveryActions}>
        {payloadEmpty ? null : <RedeliverButton hook={hook} delivery={d} onRedelivered={onRedelivered} />}
        {hasResponse ? (
          <span className={s.completed}>
            <ClockIcon size={12} />
            Completed in {d.duration} {d.duration === 1 ? 'second' : 'seconds'}.
          </span>
        ) : null}
      </div>
    </div>
  );
}

function RedeliverButton({ hook, delivery, onRedelivered }: { hook: Hook; delivery: HookDelivery; onRedelivered: () => void }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button size="small" onClick={() => setOpen(true)}>
        Redeliver
      </Button>
      {open ? (
        <ConfirmDialog
          title="Redeliver payload?"
          banner={
            <>
              The payload will be delivered to <em>{hook.config.url}</em> using the current webhook configuration.
            </>
          }
          danger={false}
          confirmLabel="Yes, redeliver this payload"
          onConfirm={async () => {
            await redeliver(api, loc, hook.id, delivery.id);
            setOpen(false);
            onRedelivered();
          }}
          onClose={() => setOpen(false)}
        />
      ) : null}
    </>
  );
}
