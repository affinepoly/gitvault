/**
 * Configure environment, from /work/decoded/app/views/edit_repositories/pages/environments/:
 * - edit.html.erb (Subhead "Environments / Configure {name}", sections in a `flex-column gap-4`)
 * - _protection_rules_form.html.erb (`protection-rules` element: Required reviewers with the
 *   people/team search and "Prevent self-review", Wait timer in minutes, the custom-rules app
 *   promotion row, "Allow administrators to bypass configured protection rules", "Save protection rules")
 * - _branch_policies.html.erb with Environments::BranchPoliciesActionMenuComponent (No restriction /
 *   Protected branches only / Selected branches and tags), CustomBranchesAndTagsPoliciesComponent,
 *   EditBranchOrTagGateRuleFormComponent (Ref type, Name pattern, matching refs) and
 *   ProtectedBranchesGateComponent
 * - _secrets.html.erb / _variables.html.erb (the `actions-secrets-variables-list` partial with
 *   dialogs; here the ported legacy component)
 *
 * Changes: the Catalyst `protection-rules` behaviour is React state; reviewer suggestions come from
 * the repository collaborators (legacy `suggested_approvers` endpoint has no REST equivalent);
 * custom protection rule apps are not listed (no REST data); writes are REST PUT
 * /environments/{name} carrying the full configuration, and the branch policy endpoints.
 */
import { GitBranchIcon, PlusCircleIcon, TagIcon, TriangleDownIcon, XIcon } from '@primer/octicons-react';
import { ActionList, ActionMenu, Button, Flash, IconButton, Label, Link as PrimerLink, TextInput } from '@primer/react';
import { Dialog } from '@primer/react/experimental';
import { useMemo, useState, type FormEvent } from 'react';
import { Link, useParams } from 'react-router-dom';

import { useApi } from '../../../app/ApiContext';
import {
  branchPolicyFor,
  branchPolicyKind,
  createBranchPolicy,
  deleteBranchPolicy,
  getEnvironment,
  listBranchPolicies,
  listSecrets,
  listVariables,
  matchesPattern,
  putEnvironment,
  secretsPublicKey,
  updateBranchPolicy,
  type BranchPolicy,
  type BranchPolicyKind,
  type Environment,
  type EnvironmentUpdate,
  type ProtectionRule,
  type Reviewer,
} from '../../../api/settings/actions';
import { collaborators } from '../../../api/settings/repo';
import { plural } from '../../../components/common';
import { ActionsSecretsVariablesList } from '../../../legacy/actions-secrets-variables-list/ActionsSecretsVariablesList';
import { ItemsScope, ListMode } from '../../../legacy/actions-secrets-variables-list/types';
import { useCurrentRepo } from '../../../repos/RepoContext';
import { SettingsAsync, Subhead, useSettingsData } from '../components';
import { settingsPaths } from '../paths';
import { HELP, errorMessage, secretOperations, variableOperations } from '../actions/shared';
import { UserAvatar } from '../../../shell/UserAvatar';
import s from './environments.module.css';

const MAX_REVIEWERS = 6;
const MAX_TIMEOUT_MINUTES = 43200;

type Required = Extract<ProtectionRule, { type: 'required_reviewers' }>;
type Wait = Extract<ProtectionRule, { type: 'wait_timer' }>;

/** The full PUT body for an environment, so a partial change never resets the other settings. */
export function environmentUpdate(e: Environment, change: Partial<EnvironmentUpdate> = {}): EnvironmentUpdate {
  const req = e.protection_rules?.find((r): r is Required => r.type === 'required_reviewers');
  const wait = e.protection_rules?.find((r): r is Wait => r.type === 'wait_timer');
  return {
    wait_timer: wait?.wait_timer ?? 0,
    prevent_self_review: req?.prevent_self_review ?? false,
    reviewers: (req?.reviewers ?? []).filter((r) => r.reviewer).map((r) => ({ type: r.type, id: r.reviewer?.id ?? 0 })),
    deployment_branch_policy: e.deployment_branch_policy,
    can_admins_bypass: e.can_admins_bypass ?? true,
    ...change,
  };
}

const reviewerName = (r: Reviewer) => (r.type === 'Team' ? (r.reviewer?.slug ?? r.reviewer?.name ?? '') : (r.reviewer?.login ?? ''));

export function EditEnvironmentPage() {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const { name = '' } = useParams();
  const [env, setEnv] = useState<Environment | null>(null);
  const state = useSettingsData(async () => {
    const [e, secrets, variables, key] = await Promise.all([
      getEnvironment(api, loc, name),
      listSecrets(api, loc, name).catch(() => []),
      listVariables(api, loc, name).catch(() => []),
      secretsPublicKey(api, loc, name).catch(() => null),
    ]);
    setEnv(e);
    return { secrets, variables, key };
  }, [api, loc, name]);

  return (
    <>
      <Subhead>
        <PrimerLink as={Link} to={settingsPaths.environments(loc)}>
          Environments
        </PrimerLink>{' '}
        / Configure <span className={s.truncate}>{name}</span>
      </Subhead>
      <SettingsAsync state={state} label="Loading environment…">
        {({ secrets, variables, key }) =>
          env ? (
            <div className="d-flex flex-column gap-4">
              <ProtectionRulesForm env={env} onSaved={setEnv} />
              <BranchPolicies env={env} onChanged={setEnv} />
              <div>
                <ActionsSecretsVariablesList
                  items={secrets.map((x) => ({ name: x.name, updated_at: x.updated_at, scope: ItemsScope.Environment }))}
                  scope={ItemsScope.Environment}
                  crudUrls={{ editUrls: Object.fromEntries(secrets.map((x) => [x.name, x.name])), deleteUrls: Object.fromEntries(secrets.map((x) => [x.name, x.name])) }}
                  tableActionProps={{ url: key ? `environments/${name}/secrets` : undefined, message: 'Add environment secret', useDialog: true, publicKey: key?.key, keyId: key?.key_id }}
                  mode={ListMode.secret}
                  operations={secretOperations(api, loc, name, key ?? undefined)}
                  description={{
                    text: 'Secrets are encrypted environment variables. They are accessible only by GitVault Actions in the context of this environment by using the ',
                    contextUrl: `${HELP}/actions/learn-gitvault-actions/contexts#secrets-context`,
                    contextLinkText: 'secret context',
                  }}
                />
              </div>
              <div>
                <ActionsSecretsVariablesList
                  items={variables.map((x) => ({ name: x.name, value: x.value, updated_at: x.updated_at, scope: ItemsScope.Environment }))}
                  scope={ItemsScope.Environment}
                  crudUrls={{ editUrls: Object.fromEntries(variables.map((x) => [x.name, x.name])), deleteUrls: Object.fromEntries(variables.map((x) => [x.name, x.name])) }}
                  tableActionProps={{ url: `environments/${name}/variables`, message: 'Add environment variable', useDialog: true }}
                  mode={ListMode.variable}
                  operations={variableOperations(api, loc, name)}
                  description={{
                    text: 'Variables are used for non-sensitive configuration data. They are accessible only by GitVault Actions in the context of this environment by using the ',
                    contextUrl: `${HELP}/actions/learn-gitvault-actions/contexts#vars-context`,
                    contextLinkText: 'variable context',
                  }}
                />
              </div>
            </div>
          ) : null
        }
      </SettingsAsync>
    </>
  );
}

function ProtectionRulesForm({ env, onSaved }: { env: Environment; onSaved: (e: Environment) => void }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const req = env.protection_rules?.find((r): r is Required => r.type === 'required_reviewers');
  const wait = env.protection_rules?.find((r): r is Wait => r.type === 'wait_timer');
  const [useApproval, setUseApproval] = useState(!!req);
  const [reviewers, setReviewers] = useState<Reviewer[]>(req?.reviewers ?? []);
  const [selfReview, setSelfReview] = useState(req?.prevent_self_review ?? false);
  const [useWait, setUseWait] = useState(!!wait);
  const [minutes, setMinutes] = useState(String(wait?.wait_timer ?? 15));
  const [bypass, setBypass] = useState(env.can_admins_bypass ?? true);
  const [query, setQuery] = useState('');
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);
  const people = useSettingsData(() => collaborators(api, loc).catch(() => []), [api, loc]);

  const remaining = MAX_REVIEWERS - reviewers.length;
  const waitValid = /^\d+$/.test(minutes) && Number(minutes) >= 1 && Number(minutes) <= MAX_TIMEOUT_MINUTES;
  const approvalValid = !useApproval || reviewers.length > 0;
  const suggestions = useMemo(() => {
    if (!query.trim() || people.status !== 'ok') return [];
    const q = query.trim().toLowerCase();
    return people.data.filter((u) => u.login.toLowerCase().includes(q) && !reviewers.some((r) => r.type === 'User' && r.reviewer?.id === u.id)).slice(0, 8);
  }, [query, people, reviewers]);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if ((useWait && !waitValid) || !approvalValid) return;
    setBusy(true);
    setMessage(null);
    try {
      const body = environmentUpdate(env, {
        wait_timer: useWait ? Number(minutes) : 0,
        reviewers: useApproval ? reviewers.filter((r) => r.reviewer).map((r) => ({ type: r.type, id: r.reviewer?.id ?? 0 })) : [],
        prevent_self_review: useApproval && selfReview,
        can_admins_bypass: bypass,
      });
      onSaved(await putEnvironment(api, loc, env.name, body));
      setMessage({ ok: true, text: 'Protection rules saved.' });
    } catch (err) {
      setMessage({ ok: false, text: errorMessage(err, 'Protection rules could not be saved') });
    } finally {
      setBusy(false);
    }
  };

  return (
    <form onSubmit={(e) => void submit(e)}>
      <h3 className="h4">Deployment protection rules</h3>
      <p className="color-fg-muted mb-3">Configure reviewers, timers, and custom rules that must pass before deployments to this environment can proceed.</p>
      {message ? (
        <Flash variant={message.ok ? 'success' : 'danger'} className="mb-3">
          {message.text}
        </Flash>
      ) : null}
      <div className={`${s.box} mb-3`}>
        <div className={`${s.row} d-flex flex-items-center`}>
          <div className={s.check}>
            <input type="checkbox" id="use-approval-gate" aria-describedby="help-text-for-approval-gate-checkbox" checked={useApproval} onChange={(e) => setUseApproval(e.target.checked)} />
            <label htmlFor="use-approval-gate">Required reviewers</label>
            <p className={s.note} id="help-text-for-approval-gate-checkbox">
              Specify people or teams that may approve workflow runs when they access this environment.
            </p>
            <div className={s.details}>
              <div className={s.reviewersGroup}>
                <label htmlFor="environment-approvers">
                  Add up to {remaining} more {remaining === 1 ? 'reviewer' : 'reviewers'}
                </label>
                <div className="position-relative">
                  <TextInput
                    id="environment-approvers"
                    size="small"
                    block
                    placeholder="Search for people or teams..."
                    value={query}
                    disabled={remaining <= 0}
                    onChange={(e) => setQuery(e.target.value)}
                    validationStatus={!approvalValid ? 'error' : undefined}
                    autoComplete="off"
                  />
                  {suggestions.length ? (
                    <div className={s.suggestions}>
                      <ActionList role="listbox" aria-label="Reviewer suggestions">
                        {suggestions.map((u) => (
                          <ActionList.Item
                            key={u.id}
                            role="option"
                            onSelect={() => {
                              setReviewers((rs) => [...rs, { type: 'User', reviewer: u }]);
                              setQuery('');
                            }}
                          >
                            <ActionList.LeadingVisual>
                              <UserAvatar login={u.login} src={u.avatar_url || undefined} size={20} />
                            </ActionList.LeadingVisual>
                            {u.login}
                          </ActionList.Item>
                        ))}
                      </ActionList>
                    </div>
                  ) : null}
                </div>
                <ul className={s.reviewers}>
                  {reviewers.map((r) => (
                    <li key={`${r.type}-${r.reviewer?.id}`} className={s.reviewer}>
                      <span className="d-flex flex-items-center gap-1">
                        <UserAvatar login={reviewerName(r)} src={r.reviewer?.avatar_url || undefined} size={20} square={r.type === 'Team'} />
                        <span>{reviewerName(r)}</span>
                      </span>
                      <IconButton icon={XIcon} variant="invisible" size="small" aria-label="Remove" onClick={() => setReviewers((rs) => rs.filter((x) => x !== r))} />
                    </li>
                  ))}
                </ul>
                {!approvalValid ? <p className={`${s.note} ${s.timerError} mt-1`}>At least one reviewer is required</p> : null}
              </div>
              <div className={s.check}>
                <input type="checkbox" id="require-different-reviewer" aria-describedby="help-text-for-require-different-reviewer-checkbox" checked={selfReview} onChange={(e) => setSelfReview(e.target.checked)} />
                <label htmlFor="require-different-reviewer">Prevent self-review</label>
                <p className={s.note} id="help-text-for-require-different-reviewer-checkbox">
                  Require a different approver than the user who triggered the workflow run.
                </p>
              </div>
            </div>
          </div>
        </div>
        <div className={`${s.row} d-flex flex-items-center`}>
          <div className={s.check}>
            <input type="checkbox" id="use-wait-gate" aria-describedby="help-text-for-use-wait-gate-checkbox" checked={useWait} onChange={(e) => setUseWait(e.target.checked)} />
            <label htmlFor="use-wait-gate">Wait timer</label>
            <p className={s.note} id="help-text-for-use-wait-gate-checkbox">
              Set an amount of time to wait before allowing deployments to proceed.
            </p>
            <div className={s.details}>
              <div className={s.timer}>
                <TextInput
                  type="number"
                  className={s.timerInput}
                  aria-label="Time to wait"
                  min={1}
                  max={MAX_TIMEOUT_MINUTES}
                  value={minutes}
                  onChange={(e) => setMinutes(e.target.value)}
                  validationStatus={useWait && !waitValid ? 'error' : undefined}
                />
                minutes
              </div>
              {useWait && !waitValid ? <p className={`${s.note} ${s.timerError} mt-1`}>The time to wait must be an integer number between 1 and {MAX_TIMEOUT_MINUTES}</p> : null}
            </div>
          </div>
        </div>
        <div className={s.row}>
          <p className="text-bold m-0">
            Enable custom rules with GitVault Apps{' '}
            <Label variant="success" className="ml-1">
              Beta
            </Label>
          </p>
          <p className={`${s.note} m-0`}>
            <PrimerLink inline href={`${HELP}/actions/deployment/protecting-deployments/configuring-custom-deployment-protection-rules#using-existing-custom-deployment-protection-rules`}>
              Learn about existing apps
            </PrimerLink>{' '}
            or{' '}
            <PrimerLink inline href={`${HELP}/actions/deployment/targeting-different-environments/using-environments-for-deployment#custom-deployment-protection-rules`}>
              create your own protection rules
            </PrimerLink>{' '}
            so you can deploy with confidence.
          </p>
        </div>
      </div>
      <div className={`${s.check} mb-3`}>
        <input type="checkbox" id="gates-admin-bypass-allowed" checked={bypass} onChange={(e) => setBypass(e.target.checked)} />
        <label htmlFor="gates-admin-bypass-allowed" className="text-normal">
          Allow administrators to bypass configured protection rules
        </label>
      </div>
      <Button type="submit" variant="primary" disabled={busy || (useWait && !waitValid) || !approvalValid}>
        Save protection rules
      </Button>
    </form>
  );
}

const POLICY_ITEMS: { value: BranchPolicyKind; label: string; description: string }[] = [
  { value: 'all-branches', label: 'No restriction', description: 'No restriction to which branch or tag from this repository can deploy.' },
  { value: 'protected-branches', label: 'Protected branches only', description: 'Deployment limited to branches with protection rules.' },
  { value: 'selected-branches-and-tags', label: 'Selected branches and tags', description: 'Specify a list of branches and tags using naming patterns.' },
];

function BranchPolicies({ env, onChanged }: { env: Environment; onChanged: (e: Environment) => void }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const kind = branchPolicyKind(env.deployment_branch_policy);
  const [error, setError] = useState<string | null>(null);
  const [reload, setReload] = useState(0);
  const refs = useSettingsData(async () => {
    const [branches, tags] = await Promise.all([api.branches(loc).catch(() => []), api.refs(loc, 'tags').catch(() => [])]);
    return { branches, tags: tags.map((t) => t.ref.replace(/^refs\/tags\//, '')) };
  }, [api, loc]);
  const policies = useSettingsData(() => (kind === 'selected-branches-and-tags' ? listBranchPolicies(api, loc, env.name) : Promise.resolve([] as BranchPolicy[])), [api, loc, env.name, kind, reload]);

  const choose = async (k: BranchPolicyKind) => {
    if (k === kind) return;
    setError(null);
    try {
      onChanged(await putEnvironment(api, loc, env.name, environmentUpdate(env, { deployment_branch_policy: branchPolicyFor(k) })));
    } catch (e) {
      setError(errorMessage(e, 'The deployment branch policy could not be changed'));
    }
  };

  const branchNames = refs.status === 'ok' ? refs.data.branches.map((b) => b.name) : [];
  const tagNames = refs.status === 'ok' ? refs.data.tags : [];
  const current = POLICY_ITEMS.find((i) => i.value === kind) ?? POLICY_ITEMS[0];

  return (
    <div>
      <div className="d-flex flex-column flex-lg-row gap-3">
        <div className="flex-auto">
          <h3 className="h4 d-block">Deployment branches and tags</h3>
          <p className="color-fg-muted m-0">Limit which branches and tags can deploy to this environment based on rules or naming patterns.</p>
        </div>
        <div className={s.menuButton}>
          <ActionMenu>
            <ActionMenu.Button trailingAction={TriangleDownIcon}>{current?.label}</ActionMenu.Button>
            <ActionMenu.Overlay align="end" width="medium">
              <ActionList selectionVariant="single">
                {POLICY_ITEMS.map((i) => (
                  <ActionList.Item key={i.value} selected={i.value === kind} onSelect={() => void choose(i.value)}>
                    {i.label}
                    <ActionList.Description variant="block">{i.description}</ActionList.Description>
                  </ActionList.Item>
                ))}
              </ActionList>
            </ActionMenu.Overlay>
          </ActionMenu>
        </div>
      </div>
      {error ? (
        <Flash variant="danger" className="mt-3">
          {error}
        </Flash>
      ) : null}
      {kind === 'protected-branches' ? <ProtectedBranchesGate branches={refs.status === 'ok' ? refs.data.branches.filter((b) => b.protected).map((b) => b.name) : []} /> : null}
      {kind === 'selected-branches-and-tags' ? (
        <SettingsAsync state={policies} label="Loading rules…">
          {(list) => (
            <div className={`${s.box} mt-3`}>
              {list.length ? (
                <div className={`${s.boxHeader} text-bold`}>{matchingRefTotal(list, branchNames, tagNames)} allowed</div>
              ) : (
                <div className={s.boxHeader}>
                  No branch or tag rules applied yet: <strong>all branches and tags are still allowed to deploy.</strong>
                </div>
              )}
              {list.map((p) => (
                <PolicyRow key={p.id} env={env} policy={p} refs={p.type === 'tag' ? tagNames : branchNames} onChanged={() => setReload((n) => n + 1)} />
              ))}
              <div className={s.row}>
                <RuleDialog
                  env={env}
                  branches={branchNames}
                  tags={tagNames}
                  onDone={() => setReload((n) => n + 1)}
                  trigger={(open) => (
                    <button type="button" className={`${s.addRule} d-flex`} onClick={open}>
                      <span className="mr-1 mr-md-2">
                        <PlusCircleIcon />
                      </span>
                      <span>Add deployment branch or tag rule</span>
                    </button>
                  )}
                />
              </div>
            </div>
          )}
        </SettingsAsync>
      ) : null}
    </div>
  );
}

/** Pull request ref patterns, as `is_pull_request_pattern?`. */
const PULL_PATTERN = /^refs\/pull\/(?:\*|\d+)\/merge$/;

/** `matching_ref_total_count`: distinct branches and tags matched by any rule, e.g. "2 branches and 1 tag". */
export function matchingRefTotal(list: BranchPolicy[], branches: string[], tags: string[]): string {
  const b = branches.filter((r) => list.some((p) => p.type !== 'tag' && matchesPattern(p.name, r))).length;
  const t = tags.filter((r) => list.some((p) => p.type === 'tag' && matchesPattern(p.name, r))).length;
  return `${plural(b, 'branch', 'branches')} and ${plural(t, 'tag')}`;
}

function ProtectedBranchesGate({ branches }: { branches: string[] }) {
  const { loc } = useCurrentRepo();
  const rules = (
    <PrimerLink inline as={Link} to={settingsPaths.branches(loc)}>
      repository branch protection rules
    </PrimerLink>
  );
  return (
    <div className={`${s.box} mt-3`}>
      {branches.length ? (
        <>
          <div className={s.boxHeader}>
            Applies to <strong>{plural(branches.length, 'branch', 'branches')}</strong>. Based on the existing {rules}.
          </div>
          {branches.map((b) => (
            <div key={b} className={`${s.row} d-flex flex-md-items-center flex-md-row flex-column`}>
              <span className={`${s.branchName} flex-self-start mt-1`}>{b}</span>
            </div>
          ))}
        </>
      ) : (
        <div className={s.row}>
          No {rules} set: <strong>all branches are still allowed to deploy</strong>.
        </div>
      )}
    </div>
  );
}

function PolicyRow({ env, policy, refs, onChanged }: { env: Environment; policy: BranchPolicy; refs: string[]; onChanged: () => void }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const isTag = policy.type === 'tag';
  const isPull = !isTag && PULL_PATTERN.test(policy.name);
  const count = refs.filter((r) => matchesPattern(policy.name, r)).length;
  return (
    <div className={`${s.row} d-flex flex-md-items-center flex-md-row flex-column`}>
      <span className={`${s.branchName} flex-self-center`}>
        {isTag ? <TagIcon size={12} className="mr-1" /> : null}
        {policy.name}
      </span>
      <div className="d-flex flex-items-center flex-md-justify-end flex-auto flex-justify-between">
        <span className="f6 mr-2">{isPull ? 'Currently applies to pull requests' : `Currently applies to ${plural(count, isTag ? 'tag' : 'branch', isTag ? 'tags' : 'branches')}`}</span>
      </div>
      <div className="d-flex flex-justify-end">
        <RuleDialog
          env={env}
          policy={policy}
          branches={isTag ? [] : refs}
          tags={isTag ? refs : []}
          onDone={onChanged}
          trigger={(open) => (
            <Button size="small" className="mr-2" aria-haspopup="dialog" onClick={open}>
              Edit
            </Button>
          )}
        />
        <Button
          size="small"
          className="mr-2"
          onClick={() => {
            void deleteBranchPolicy(api, loc, env.name, policy.id).then(onChanged, onChanged);
          }}
        >
          Remove
        </Button>
      </div>
    </div>
  );
}

const SHOWN_REFS = 10;

function RuleDialog({
  env,
  policy,
  branches,
  tags,
  onDone,
  trigger,
}: {
  env: Environment;
  policy?: BranchPolicy;
  branches: string[];
  tags: string[];
  onDone: () => void;
  trigger: (open: () => void) => React.ReactNode;
}) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const [open, setOpen] = useState(false);
  const [type, setType] = useState<'branch' | 'tag'>(policy?.type ?? 'branch');
  const [pattern, setPattern] = useState(policy?.name ?? '');
  const [showAll, setShowAll] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const refs = type === 'tag' ? tags : branches;
  const matches = pattern ? refs.filter((r) => matchesPattern(pattern, r)) : [];
  const title = policy ? (policy.type === 'tag' ? 'Update deployment tag rule' : 'Update deployment branch rule') : 'Add deployment branch or tag rule';

  const submit = async () => {
    if (!pattern.trim()) return;
    setBusy(true);
    setError(null);
    try {
      if (policy) await updateBranchPolicy(api, loc, env.name, policy.id, pattern.trim());
      else await createBranchPolicy(api, loc, env.name, { name: pattern.trim(), type });
      setOpen(false);
      if (!policy) setPattern('');
      onDone();
    } catch (e) {
      setError(errorMessage(e, 'The rule could not be saved'));
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      {trigger(() => setOpen(true))}
      {open ? (
        <Dialog
          title={title}
          width={policy ? 'medium' : 'large'}
          onClose={() => setOpen(false)}
          footerButtons={[{ buttonType: 'primary', content: policy ? 'Update rule' : 'Add rule', onClick: () => void submit(), disabled: busy || !pattern.trim() }]}
        >
          {error ? (
            <Flash variant="danger" className="mb-2">
              {error}
            </Flash>
          ) : null}
          {policy ? null : (
            <ActionMenu>
              <ActionMenu.Button trailingAction={TriangleDownIcon}>Ref type: {type === 'tag' ? 'Tag' : 'Branch'}</ActionMenu.Button>
              <ActionMenu.Overlay>
                <ActionList selectionVariant="single">
                  <ActionList.Item selected={type === 'branch'} onSelect={() => setType('branch')}>
                    <ActionList.LeadingVisual>
                      <GitBranchIcon />
                    </ActionList.LeadingVisual>
                    Branch
                  </ActionList.Item>
                  <ActionList.Item selected={type === 'tag'} onSelect={() => setType('tag')}>
                    <ActionList.LeadingVisual>
                      <TagIcon />
                    </ActionList.LeadingVisual>
                    Tag
                  </ActionList.Item>
                </ActionList>
              </ActionMenu.Overlay>
            </ActionMenu>
          )}
          <div className="my-3">
            <label htmlFor={`${policy?.id ?? 'new'}-gate-rule`} className="d-block text-bold mb-2">
              Name pattern:
            </label>
            <TextInput id={`${policy?.id ?? 'new'}-gate-rule`} value={pattern} onChange={(e) => setPattern(e.target.value)} block maxLength={100} autoComplete="off" required />
            <div className="text-left f5 mt-4">
              {pattern ? (
                <>
                  Applies to <strong>{plural(matches.length, type, type === 'branch' ? 'branches' : 'tags')}</strong>.
                </>
              ) : null}
              <div className="d-flex flex-row flex-wrap">
                {(showAll ? matches : matches.slice(0, SHOWN_REFS)).map((r) => (
                  <div key={r} className="d-flex flex-row ml-1 mr-1 mt-1 mb-1">
                    <span className={`${s.branchName} flex-self-center`}>{r}</span>
                  </div>
                ))}
                {!showAll && matches.length > SHOWN_REFS ? (
                  <button type="button" className={`${s.addRule} ml-1 mr-1`} aria-expanded="false" onClick={() => setShowAll(true)}>
                    {matches.length - SHOWN_REFS} more...
                  </button>
                ) : null}
              </div>
            </div>
          </div>
        </Dialog>
      ) : null}
    </>
  );
}
