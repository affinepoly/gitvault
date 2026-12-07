/**
 * Settings → Branches → New / edit branch protection rule (legacy branch_protection_rules/new.html.erb,
 * show.html.erb, _branch_pattern.html.erb, _form.html.erb, _required_status_contexts.html.erb).
 *
 * Layout as legacy: "Branch protection rule" Subhead, the callout (first rule: "Protect your most
 * important branches"; otherwise "Level up your branch protections with Repository Rules"), the
 * "Branch name pattern" box (with "Applies to N branches" and the matching branches when editing),
 * "Protect matching branches" with the checkbox options and their notes, "Rules applied to everyone
 * including administrators", then Create / Save changes.
 *
 * Data: GET/PUT/DELETE /repos/{o}/{r}/branches/{b}/protection (+ required_signatures). Classic rules
 * are per branch here, so the pattern is a branch name; renaming deletes the old protection.
 * Not ported (no REST field on the server, or organization-only): restrict who can dismiss reviews,
 * bypass allowances, restrict pushes, require merge queue, require deployments, ignore approvals
 * from contributors, Code Owners plan upsell.
 */
import { useMemo, useState, type ReactNode } from 'react';
import { useNavigate, useParams } from 'react-router-dom';
import { ActionList, ActionMenu, Button, Checkbox, Flash, IconButton, Link, TextInput } from '@primer/react';
import { GitBranchIcon, TrashIcon } from '@primer/octicons-react';

import { useApi } from '../../../app/ApiContext';
import { useCurrentRepo } from '../../../repos/RepoContext';
import {
  branchList,
  createRuleset,
  emptyProtectionForm,
  formToPatternRuleset,
  isBranchPattern,
  getProtection,
  deleteProtection,
  protectedBranches,
  protectionToForm,
  saveProtection,
  statusContexts,
  type BranchProtectionForm,
} from '../../../api/settings/rules';
import { ApiError } from '../../../api/client';
import { matchingRefs } from '../../../legacy/repos-rules/helpers/patterns';
import { NotAvailable, SettingsAsync, Subhead, settingsStyles as st, useSettingsData } from '../components';
import { settingsPaths } from '../paths';
import s from './rules.module.css';

const DOCS = 'https://docs.gitvault.com/repositories/configuring-branches-and-merges-in-your-repository';

export function BranchProtectionPage() {
  const { loc, repo } = useCurrentRepo();
  const { api } = useApi();
  const { pattern: rawPattern } = useParams();
  const pattern = rawPattern && rawPattern !== 'new' ? rawPattern : undefined;
  const state = useSettingsData(
    async () => {
      const [heads, rules, checks] = await Promise.all([
        branchList(api, loc),
        protectedBranches(api, loc),
        statusContexts(api, loc, repo.default_branch ?? 'main'),
      ]);
      const form = pattern ? protectionToForm(pattern, await getProtection(api, loc, pattern)) : emptyProtectionForm();
      return { heads, hasRules: rules.length > 0, checks, form };
    },
    [api, loc, pattern],
  );
  return (
    <SettingsAsync
      state={state}
      label="Loading branch protection rule"
      notAvailable={
        <>
          <Subhead>Branch protection rule</Subhead>
          <NotAvailable>This GitVault server does not serve classic branch protection yet, or this rule does not exist.</NotAvailable>
        </>
      }
    >
      {(d) => <RuleForm key={pattern ?? 'new'} persisted={!!pattern} {...d} />}
    </SettingsAsync>
  );
}

function RuleForm({
  persisted,
  heads,
  hasRules,
  checks,
  form: initial,
}: {
  persisted: boolean;
  heads: string[];
  hasRules: boolean;
  checks: string[];
  form: BranchProtectionForm;
}) {
  const { loc, repo } = useCurrentRepo();
  const { api } = useApi();
  const navigate = useNavigate();
  const [f, setF] = useState(initial);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const set = <K extends keyof BranchProtectionForm>(k: K, v: BranchProtectionForm[K]) => setF((p) => ({ ...p, [k]: v }));
  const matches = useMemo(
    () => (persisted ? matchingRefs([initial.pattern], [], heads, 'branch', repo.default_branch ?? 'main') : []),
    [persisted, initial.pattern, heads, repo.default_branch],
  );

  const onSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = f.pattern.trim();
    if (!name) {
      setError('Branch name pattern can’t be blank');
      return;
    }
    setSaving(true);
    setError(null);
    try {
      if (isBranchPattern(name)) {
        // The classic endpoint takes a branch name only: a pattern becomes a repository ruleset.
        await createRuleset(api, loc, formToPatternRuleset({ ...f, pattern: name }));
        if (persisted) await deleteProtection(api, loc, initial.pattern);
      } else if (persisted && name !== initial.pattern) {
        await saveProtection(api, loc, { ...f, pattern: name });
        await deleteProtection(api, loc, initial.pattern);
      } else {
        await saveProtection(api, loc, { ...f, pattern: name }, persisted ? initial : undefined);
      }
      navigate(settingsPaths.branches(loc));
    } catch (err) {
      setError(err instanceof ApiError || err instanceof Error ? err.message : String(err));
      setSaving(false);
    }
  };

  return (
    <div>
      <Subhead>Branch protection rule</Subhead>
      {hasRules ? (
        <aside className={s.callout} aria-label="Rulesets are the preferred path">
          <span className={s.calloutIcon}>
            <GitBranchIcon />
          </span>
          <div>
            <h1 className={s.calloutHeading}>Level up your branch protections with Repository Rules</h1>
            <p className="color-fg-muted mb-0">
              Rulesets are the recommended replacement for classic branch protections. They support rule layering, evaluate mode, and
              organization-wide policies.{' '}
              <Link inline href={`${DOCS}/managing-rulesets/about-rulesets`}>
                Learn more about Rulesets.
              </Link>
            </p>
          </div>
        </aside>
      ) : (
        <aside className={s.callout} aria-label="About branch protection rules">
          <span className={s.calloutIcon}>
            <GitBranchIcon />
          </span>
          <div>
            <h1 className={s.calloutHeading}>Protect your most important branches</h1>
            <p className="color-fg-muted mb-0">
              <Link inline href={`${DOCS}/defining-the-mergeability-of-pull-requests/about-protected-branches`}>
                Branch protection rules
              </Link>{' '}
              define whether collaborators can delete or force push to the branch and set requirements for any pushes to the branch, such as
              passing status checks or a linear commit history.
            </p>
          </div>
        </aside>
      )}

      {error && (
        <Flash variant="danger" className="mb-3">
          {error}
        </Flash>
      )}

      <form onSubmit={onSubmit} noValidate>
        <div className={`${st.box} mb-3`}>
          <div className={st.boxHeader}>
            <h3 className={`${st.boxTitle} m-0`}>
              <label htmlFor="rule_field">
                Branch name pattern <span className="color-fg-danger">*</span>
              </label>
            </h3>
          </div>
          <div className={s.boxBody}>
            <TextInput
              id="rule_field"
              className={s.patternInput}
              autoCapitalize="off"
              spellCheck={false}
              autoComplete="off"
              required
              aria-required="true"
              value={f.pattern}
              onChange={(e) => set('pattern', e.target.value)}
            />
            {isBranchPattern(f.pattern) && (
              <p className="note mt-2 mb-0" id="rule_field_pattern_note">
                Branch name patterns are saved as a repository ruleset that targets <code>{f.pattern.trim()}</code>, with the rules chosen below.
              </p>
            )}
          </div>
          {persisted && (
            <>
              <div className={`${st.boxFooter} pb-2`}>
                <strong>
                  Applies to {matches.length} {matches.length === 1 ? 'branch' : 'branches'}
                </strong>
              </div>
              {matches.slice(0, 100).map((m) => (
                <div key={m} className={s.boxBody}>
                  <span className={s.branchName}>{m}</span>
                </div>
              ))}
            </>
          )}
        </div>

        <div className={st.box}>
          <div className={st.boxHeader}>
            <h3 className={st.boxTitle}>Protect matching branches</h3>
          </div>
          <Section>
            <Option id="has_required_reviews" checked={f.requirePullRequest} onChange={(v) => set('requirePullRequest', v)} label="Require a pull request before merging">
              When enabled, all commits must be made to a non-protected branch and submitted via a pull request before they can be merged into a
              branch that matches this rule.
            </Option>
            {f.requirePullRequest && (
              <div className="pl-4">
                <Option id="has_required_reviews_reviews" checked={f.requireApprovals} onChange={(v) => set('requireApprovals', v)} label="Require approvals">
                  When enabled, pull requests targeting a matching branch require a number of approvals and no changes requested before they can be
                  merged.
                </Option>
                {f.requireApprovals && (
                  <div className="pl-4 mt-1 mb-2">
                    <ActionMenu>
                      <ActionMenu.Button size="small">
                        <i>Required number of approvals before merging:</i> {f.approvals}
                      </ActionMenu.Button>
                      <ActionMenu.Overlay width="auto">
                        <ActionList selectionVariant="single">
                          {[1, 2, 3, 4, 5, 6].map((n) => (
                            <ActionList.Item key={n} selected={n === f.approvals} onSelect={() => set('approvals', n)}>
                              {n}
                            </ActionList.Item>
                          ))}
                        </ActionList>
                      </ActionMenu.Overlay>
                    </ActionMenu>
                  </div>
                )}
                <Option id="dismiss_stale_reviews_on_push" checked={f.dismissStale} onChange={(v) => set('dismissStale', v)} label="Dismiss stale pull request approvals when new commits are pushed">
                  New reviewable commits pushed to a matching branch will dismiss pull request review approvals.
                </Option>
                <Option id="require_code_owner_review" checked={f.codeOwners} onChange={(v) => set('codeOwners', v)} label="Require review from Code Owners">
                  Require an approved review in pull requests including files with a designated code owner.
                </Option>
                <Option id="require_last_push_approval" checked={f.lastPushApproval} onChange={(v) => set('lastPushApproval', v)} label="Require approval of the most recent reviewable push">
                  Whether the most recent reviewable push must be approved by someone other than the person who pushed it.
                </Option>
              </div>
            )}
          </Section>
          <Section>
            <Option id="has_required_statuses" checked={f.requireStatusChecks} onChange={(v) => set('requireStatusChecks', v)} label="Require status checks to pass before merging">
              Choose which{' '}
              <Link inline href="https://docs.gitvault.com/pull-requests/collaborating-with-pull-requests/collaborating-on-repositories-with-code-quality-features/about-status-checks">
                status checks
              </Link>{' '}
              must pass before branches can be merged into a branch that matches this rule. When enabled, commits must first be pushed to another
              branch, then merged or pushed directly to a branch that matches this rule after status checks have passed.
            </Option>
            {f.requireStatusChecks && (
              <div className="pl-4 pb-3">
                <Option id="strict_required_status_checks_policy" checked={f.strict} onChange={(v) => set('strict', v)} label="Require branches to be up to date before merging">
                  This ensures pull requests targeting a matching branch have been tested with the latest code. This setting will not take effect
                  unless at least one status check is enabled (see below).
                </Option>
                <StatusChecks value={f.contexts} suggestions={checks} onChange={(v) => set('contexts', v)} />
              </div>
            )}
          </Section>
          <Section>
            <Option id="requires_conversation_resolution" checked={f.conversationResolution} onChange={(v) => set('conversationResolution', v)} label="Require conversation resolution before merging">
              When enabled, all conversations on code must be resolved before a pull request can be merged into a branch that matches this rule.{' '}
              <Link inline href={`${DOCS}/defining-the-mergeability-of-pull-requests/about-protected-branches#require-conversation-resolution-before-merging`}>
                Learn more about requiring conversation completion before merging
              </Link>
              .
            </Option>
          </Section>
          <Section>
            <Option id="has_signature_requirement" checked={f.signedCommits} onChange={(v) => set('signedCommits', v)} label="Require signed commits">
              Commits pushed to matching branches must have verified signatures.
            </Option>
          </Section>
          <Section>
            <Option id="block_merge_commits" checked={f.linearHistory} onChange={(v) => set('linearHistory', v)} label="Require linear history">
              Prevent merge commits from being pushed to matching branches.
            </Option>
          </Section>
          <Section>
            <Option id="lock_branch" checked={f.lockBranch} onChange={(v) => set('lockBranch', v)} label="Lock branch">
              Branch is read-only. Users cannot push to the branch.
            </Option>
            {f.lockBranch && (
              <div className="pl-4">
                <Option id="lock_allows_fetch_and_merge" checked={f.allowForkSyncing} onChange={(v) => set('allowForkSyncing', v)} label="Allow fork syncing">
                  Branch can pull changes from its upstream repository
                </Option>
              </div>
            )}
          </Section>
          <Section>
            <Option id="enforce_all_for_admins" checked={f.enforceAdmins} onChange={(v) => set('enforceAdmins', v)} label="Do not allow bypassing the above settings">
              The above settings will apply to administrators and custom roles with the &quot;bypass branch protections&quot; permission.
            </Option>
          </Section>
        </div>

        <div className={`${st.box} mt-3`}>
          <div className={st.boxHeader}>
            <h3 className={st.boxTitle}>Rules applied to everyone including administrators</h3>
          </div>
          <Section>
            <Option id="allows_force_pushes" checked={f.allowForcePushes} onChange={(v) => set('allowForcePushes', v)} label="Allow force pushes">
              Permit force pushes for all users with push access.
            </Option>
          </Section>
          <Section>
            <Option id="allows_deletions" checked={f.allowDeletions} onChange={(v) => set('allowDeletions', v)} label="Allow deletions">
              Allow users with push access to delete matching branches.
            </Option>
          </Section>
        </div>

        <hr className={s.formHr} />
        <Button type="submit" variant="primary" disabled={saving}>
          {persisted ? 'Save changes' : 'Create'}
        </Button>
      </form>
    </div>
  );
}

/** `.Box-body.py-0.pl-0 > .protected-branch-options` */
function Section({ children }: { children: ReactNode }) {
  return <div className={`${s.boxBody} py-0 pl-3`}>{children}</div>;
}

/** `.form-checkbox` with its label and `.note`. */
function Option({ id, checked, onChange, label, children }: { id: string; checked: boolean; onChange: (v: boolean) => void; label: string; children: ReactNode }) {
  return (
    <div className={st.formCheckbox}>
      <Checkbox id={id} checked={checked} onChange={(e) => onChange(e.target.checked)} aria-describedby={`${id}_desc`} />
      <label htmlFor={id}>{label}</label>
      <span className={st.note} id={`${id}_desc`}>
        {children}
      </span>
    </div>
  );
}

/** _required_status_contexts.html.erb: search field and the required checks box. */
function StatusChecks({ value, suggestions, onChange }: { value: string[]; suggestions: string[]; onChange: (v: string[]) => void }) {
  const [q, setQ] = useState('');
  const term = q.trim();
  const matches = term ? suggestions.filter((c) => c.toLowerCase().includes(term.toLowerCase()) && !value.includes(c)).slice(0, 8) : [];
  const add = (c: string) => {
    if (c && !value.includes(c)) onChange([...value, c]);
    setQ('');
  };
  return (
    <div className="width-full">
      <TextInput
        block
        aria-label="Search for status checks in the last week for this repository"
        value={q}
        onChange={(e) => setQ(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter') {
            e.preventDefault();
            add(term);
          }
        }}
      />
      <div className="color-fg-muted mt-1 f6">Search for status checks in the last week for this repository</div>
      {term && (
        <div className={s.suggestions}>
          {matches.map((c) => (
            <Button key={c} size="small" onClick={() => add(c)}>
              {c}
            </Button>
          ))}
          {!matches.includes(term) && !value.includes(term) && (
            <Button size="small" variant="invisible" onClick={() => add(term)}>
              Add {term}
            </Button>
          )}
        </div>
      )}
      <div className={`${st.box} mt-2`}>
        <div className={st.boxHeader}>{value.length ? 'Status checks that are required' : 'No required checks'}</div>
        <ul className={s.checksList}>
          {value.length === 0 ? (
            <li className={st.boxRow}>No checks have been added</li>
          ) : (
            value.map((c) => (
              <li key={c} className={`${st.boxRow} d-flex flex-justify-between flex-items-center`}>
                <span className="wb-break-word">{c}</span>
                <IconButton icon={TrashIcon} size="small" variant="invisible" aria-label={`Remove ${c}`} onClick={() => onChange(value.filter((x) => x !== c))} />
              </li>
            ))
          )}
        </ul>
      </div>
    </div>
  );
}
