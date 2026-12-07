/**
 * Webhooks list, from /work/decoded/app/views/hooks/index.html.erb and _webhook_list.html.erb:
 * Subhead "Webhooks" with "Add webhook", the intro paragraphs, and a `.listgroup` of hooks with
 * the delivery status icon, URL, events sentence, status message and Edit / Delete buttons.
 * Delete opens Hooks::DestroyConfirmationComponent (app/components/hooks/).
 *
 * Changes: rendered from `GET /repos/{o}/{r}/hooks`; the IncludeFragment status preloading is
 * not needed (the REST payload carries `last_response`); pre-receive hooks (enterprise) omitted.
 */
import { AlertIcon, CheckIcon, DotFillIcon } from '@primer/octicons-react';
import { Button, ButtonGroup, Flash } from '@primer/react';
import { useState } from 'react';
import { Link, useLocation } from 'react-router-dom';

import { useApi } from '../../../app/ApiContext';
import { hooks as listHooks, type Hook } from '../../../api/settings/hooks';
import { useCurrentRepo } from '../../../repos/RepoContext';
import { SettingsAsync, Subhead, useSettingsData } from '../components';
import { settingsPaths } from '../paths';
import { DeleteHookDialog } from './DeleteHookDialog';
import { eventsSentence, hookBaseUrl, hookStatusClass, hookStatusMessage } from './hook-events';
import s from './hooks.module.css';

export const STATUS_ICON = { success: CheckIcon, failure: AlertIcon, pending: DotFillIcon, inactive: DotFillIcon } as const;

export function HooksPage() {
  const { loc, repo } = useCurrentRepo();
  const { api } = useApi();
  const [version, setVersion] = useState(0);
  const state = useSettingsData(() => listHooks(api, loc), [api, loc, version]);
  const flash = (useLocation().state as { flash?: string } | null)?.flash;
  const [deleting, setDeleting] = useState<Hook | null>(null);
  const inOrg = repo.owner?.type === 'Organization';

  return (
    <div>
      {flash ? (
        <Flash variant="success" className="mb-3">
          {flash}
        </Flash>
      ) : null}
      <Subhead
        as="h1"
        actions={
          <Button as={Link} to={settingsPaths.newHook(loc)} variant="primary" size="small">
            Add webhook
          </Button>
        }
      >
        Webhooks
      </Subhead>
      <p>
        Webhooks allow external services to be notified when certain events happen. When the specified events happen, we&apos;ll send a POST request to each of the URLs you
        provide. Learn more in our <a href="https://docs.gitvault.com/webhooks/">Webhooks Guide</a>.
      </p>
      {inOrg ? (
        <p>
          We will also send events from this repository to your <a href="https://docs.gitvault.com/rest/orgs/">organization webhooks</a>.
        </p>
      ) : null}
      <SettingsAsync state={state} label="Loading webhooks…">
        {(list) =>
          list.length ? (
            <ul className={s.listgroup}>
              {list.map((h) => {
                const status = hookStatusClass(h);
                const Icon = STATUS_ICON[status];
                return (
                  <li key={h.id} className={s.listgroupItem}>
                    <div className={s.hookMain}>
                      <Link to={`${settingsPaths.hook(loc, h.id, 'deliveries')}`} aria-label="Deliveries" className={`${s.itemStatus} ${s[`status-${status}`]}`}>
                        <Icon />
                      </Link>
                      <Link to={settingsPaths.hook(loc, h.id)} className={s.hookUrl}>
                        {hookBaseUrl(h.config.url)}
                      </Link>
                      <em className={s.hookDescription}>({eventsSentence(h.events)})</em>
                      <p className={s.statusMessage}>{hookStatusMessage(h)}</p>
                    </div>
                    <ButtonGroup>
                      <Button as={Link} to={settingsPaths.hook(loc, h.id)}>
                        Edit
                      </Button>
                      <Button onClick={() => setDeleting(h)}>Delete</Button>
                    </ButtonGroup>
                  </li>
                );
              })}
            </ul>
          ) : null
        }
      </SettingsAsync>
      {deleting ? (
        <DeleteHookDialog
          hook={deleting}
          onClose={() => setDeleting(null)}
          onDeleted={() => {
            setDeleting(null);
            setVersion((v) => v + 1);
          }}
        />
      ) : null}
    </div>
  );
}
