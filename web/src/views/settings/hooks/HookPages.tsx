/**
 * Add and manage webhook pages:
 * - New: /work/decoded/app/views/hooks/new.html.erb, a Box with the "Webhooks / Add webhook"
 *   breadcrumb header and the form in the Box body, submit "Add webhook".
 * - Manage: hooks/show.html.erb with the new hooks UI: Subhead "Webhooks / Manage webhook",
 *   `.tabnav` with Settings and Recent Deliveries, the form in a BorderBox with
 *   "Update webhook" and "Delete webhook" (Hooks::DestroyConfirmationComponent with button).
 *
 * Changes: the tab is a route segment (`hooks/{id}/deliveries`) instead of `?tab=deliveries`;
 * after saving, the list shows the legacy flash notice.
 */
import { Button } from '@primer/react';
import { useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router-dom';

import { useApi } from '../../../app/ApiContext';
import { createHook, hook as getHook, updateHook, updateHookConfig, type HookConfig } from '../../../api/settings/hooks';
import { useCurrentRepo } from '../../../repos/RepoContext';
import { BorderBox, SettingsAsync, Subhead, settingsStyles, useSettingsData } from '../components';
import { settingsPaths } from '../paths';
import { DeleteHookDialog } from './DeleteHookDialog';
import { HookDeliveries } from './HookDeliveries';
import { HookForm } from './HookForm';
import s from './hooks.module.css';

export function NewHookPage() {
  const { loc } = useCurrentRepo();
  const { api } = useApi();
  const navigate = useNavigate();
  return (
    <BorderBox
      header={
        <h2 className={settingsStyles.boxTitle}>
          <Link to={settingsPaths.hooks(loc)} className={s.breadcrumb}>
            Webhooks
          </Link>{' '}
          / Add webhook
        </h2>
      }
    >
      <div className={settingsStyles.boxBody}>
        <HookForm
          submitLabel="Add webhook"
          onSubmit={async (v) => {
            const config: HookConfig = { ...v.config };
            if (v.secret) config.secret = v.secret;
            await createHook(api, loc, { active: v.active, events: v.events, config });
            navigate(settingsPaths.hooks(loc), { state: { flash: 'Okay, that hook was successfully created. We sent a ping payload to test it out!' } });
          }}
        />
      </div>
    </BorderBox>
  );
}

export function HookPage({ tab }: { tab: 'settings' | 'deliveries' }) {
  const { loc } = useCurrentRepo();
  const { api } = useApi();
  const { id = '' } = useParams();
  const navigate = useNavigate();
  const state = useSettingsData(() => getHook(api, loc, id), [api, loc, id]);
  const [deleting, setDeleting] = useState(false);

  return (
    <>
      <Subhead>
        <Link to={settingsPaths.hooks(loc)} className={s.breadcrumb}>
          Webhooks
        </Link>{' '}
        / Manage webhook
      </Subhead>
      <SettingsAsync state={state} label="Loading webhook…">
        {(h) => (
          <>
            <div className={s.tabnav}>
              <nav className={s.tabnavTabs} aria-label="Manage Webhook">
                <Link to={settingsPaths.hook(loc, h.id)} className={s.tabnavTab} aria-current={tab === 'settings' ? 'page' : undefined}>
                  Settings
                </Link>
                <Link to={settingsPaths.hook(loc, h.id, 'deliveries')} className={s.tabnavTab} aria-current={tab === 'deliveries' ? 'page' : undefined}>
                  Recent Deliveries
                </Link>
              </nav>
            </div>
            {tab === 'deliveries' ? (
              <HookDeliveries hook={h} />
            ) : (
              <BorderBox className="mb-5">
                <div className={settingsStyles.boxBody}>
                  <HookForm
                    hook={h}
                    submitLabel="Update webhook"
                    extraActions={
                      <Button variant="danger" onClick={() => setDeleting(true)}>
                        Delete webhook
                      </Button>
                    }
                    onSubmit={async (v) => {
                      const config: HookConfig = { ...v.config };
                      if (v.secret !== undefined) config.secret = v.secret;
                      await updateHookConfig(api, loc, h.id, config);
                      await updateHook(api, loc, h.id, { events: v.events, active: v.active });
                      navigate(settingsPaths.hooks(loc), { state: { flash: 'Okay, the hook was successfully updated.' } });
                    }}
                  />
                </div>
              </BorderBox>
            )}
            {deleting ? <DeleteHookDialog hook={h} onClose={() => setDeleting(false)} onDeleted={() => navigate(settingsPaths.hooks(loc))} /> : null}
          </>
        )}
      </SettingsAsync>
    </>
  );
}
