/**
 * Settings → Branches (legacy branch_protection_rules/index.html.erb): the classic branch protection
 * rules list. With rules: the "Level up your branch protections" growth banner, the "Branch
 * protection rules" Subhead with "Add rule", and one row per rule with "Currently applies to N
 * branches" and Edit / Delete (the delete dialog of _delete_branch_protection_rule_dialog). Without
 * rules: the "Classic branch protections have not been configured" banner. Without branches: the
 * "You don’t have any branches" blankslate.
 *
 * Classic rules are per protected branch here (REST `/branches?protected=true` and
 * `/branches/{b}/protection`), so a rule's pattern is its branch name. Pattern rules (`release/*`)
 * are saved as repository rulesets named after the pattern and listed here too, marked "Ruleset";
 * Edit opens the ruleset editor.
 * Not ported: "Convert to ruleset" (convert_to_ruleset_ui, needs Rails conversion endpoints),
 * coverage hints, pagination (100 rules), the plan "Not enforced" warning.
 */
import { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { Blankslate, Dialog } from '@primer/react/experimental';
import { Button, ButtonGroup, Flash, Label, LinkButton } from '@primer/react';
import { GitBranchIcon } from '@primer/octicons-react';

import { useApi } from '../../../app/ApiContext';
import { useCurrentRepo } from '../../../repos/RepoContext';
import { branchList, deleteProtection, deleteRuleset, listRulesets, patternRulesets, protectedBranches } from '../../../api/settings/rules';
import { GrowthBannerPartial } from '../../../legacy/growth-banner-partial/GrowthBannerPartial';
import { matchingRefs } from '../../../legacy/repos-rules/helpers/patterns';
import { SettingsAsync, Subhead, useSettingsData, NotAvailable } from '../components';
import { settingsPaths } from '../paths';
import s from './rules.module.css';

const HELP_URL = 'https://docs.gitvault.com';

/** A classic rule (per protected branch) or a pattern rule saved as a ruleset. */
type Rule = { name: string; rulesetId?: number };

export function BranchesPage() {
  const { loc, repo } = useCurrentRepo();
  const { api } = useApi();
  const navigate = useNavigate();
  const [version, setVersion] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<Rule | null>(null);
  const state = useSettingsData(
    async () => {
      const [protectedList, heads, rulesets] = await Promise.all([
        protectedBranches(api, loc),
        branchList(api, loc),
        // Pattern rules are saved as rulesets (see BranchProtectionPage); a server without rulesets lists none.
        listRulesets(api, loc, 'branch').catch(() => []),
      ]);
      const rules: Rule[] = [
        ...protectedList.map((b): Rule => ({ name: b.name })),
        ...patternRulesets(rulesets).map((r): Rule => ({ name: r.pattern, rulesetId: r.id })),
      ];
      return { rules, heads };
    },
    [api, loc, version],
  );
  const canEdit = repo.permissions ? repo.permissions.admin : true;
  const disabledText = 'branch editing was disabled by administrators';

  const onDelete = async (rule: Rule) => {
    setDeleting(null);
    try {
      if (rule.rulesetId !== undefined) await deleteRuleset(api, loc, rule.rulesetId);
      else await deleteProtection(api, loc, rule.name);
      setVersion((v) => v + 1);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  return (
    <SettingsAsync
      state={state}
      label="Loading branch protection rules"
      notAvailable={
        <>
          <Subhead>Branch protection rules</Subhead>
          <NotAvailable>This GitVault server does not serve classic branch protection yet.</NotAvailable>
        </>
      }
    >
      {({ rules, heads }) =>
        heads.length === 0 ? (
          <Blankslate>
            <Blankslate.Visual>
              <GitBranchIcon size="medium" />
            </Blankslate.Visual>
            <Blankslate.Heading as="h2">You don’t have any branches</Blankslate.Heading>
            <Blankslate.Description>Before you can edit branch settings, you need to add a branch.</Blankslate.Description>
            <Blankslate.SecondaryAction href={`${HELP_URL}/articles/creating-and-deleting-branches-within-your-repository/`}>
              Learn how to add a branch
            </Blankslate.SecondaryAction>
          </Blankslate>
        ) : (
          <>
            {rules.length > 0 && (
              <GrowthBannerPartial
                bannerType="branch_protection_deprecation_header"
                childrenProps={{ helpUrl: HELP_URL, rulesetsPath: `${settingsPaths.rulesets(loc)}` }}
              />
            )}
            <Subhead
              actions={
                !canEdit ? (
                  <Button size="small" disabled aria-label={disabledText}>
                    Add rule
                  </Button>
                ) : rules.length > 0 ? (
                  <LinkButton size="small" href={`${settingsPaths.newBranchProtection(loc)}`}>
                    Add rule
                  </LinkButton>
                ) : null
              }
            >
              Branch protection rules
            </Subhead>
            {error && (
              <Flash variant="danger" className="mb-3">
                {error}
              </Flash>
            )}
            {rules.length > 0 ? (
              <ul className={`${s.listgroup} mt-0`}>
                {rules.map((rule) => {
                  const { name } = rule;
                  const n = matchingRefs([name], [], heads, 'branch', repo.default_branch ?? 'main').length;
                  return (
                    <li key={`${rule.rulesetId ?? 'classic'}:${name}`} className={`${s.listgroupItem} flex-md-row flex-column flex-md-items-center`}>
                      <span className="flex-self-start flex-md-self-auto">
                        <span className={s.branchName}>{name}</span>
                        {rule.rulesetId !== undefined && (
                          <Label variant="secondary" className="ml-2">
                            Ruleset
                          </Label>
                        )}
                      </span>
                      <div className="d-flex flex-items-center flex-md-justify-end flex-auto flex-justify-between">
                        <span className="f6 mr-2">
                          Currently applies to {n} {n === 1 ? 'branch' : 'branches'}
                        </span>
                        <ButtonGroup>
                          <Button
                            size="small"
                            disabled={!canEdit}
                            aria-label={canEdit ? `Edit branch protection rule for ${name}` : disabledText}
                            onClick={() => navigate(rule.rulesetId !== undefined ? settingsPaths.ruleset(loc, rule.rulesetId) : settingsPaths.branchProtection(loc, name))}
                          >
                            Edit
                          </Button>
                          <Button
                            size="small"
                            variant="danger"
                            disabled={!canEdit}
                            aria-label={canEdit ? `Delete branch protection rule for ${name}` : disabledText}
                            onClick={() => setDeleting(rule)}
                          >
                            Delete
                          </Button>
                        </ButtonGroup>
                      </div>
                    </li>
                  );
                })}
              </ul>
            ) : (
              <GrowthBannerPartial
                bannerType="branch_protection_deprecation_blankslate"
                childrenProps={{
                  helpUrl: HELP_URL,
                  newBranchRulesetPath: `${settingsPaths.newRuleset(loc, 'branch')}`,
                  newClassicBranchProtectionPath: `${settingsPaths.newBranchProtection(loc)}`,
                }}
              />
            )}
            {deleting && (
              <Dialog
                title="Delete branch protection rule"
                width="large"
                onClose={() => setDeleting(null)}
                renderHeader={() => (
                  <Dialog.Header>
                    <h3 className="f4">Delete this branch protection rule?</h3>
                  </Dialog.Header>
                )}
                footerButtons={[{ content: 'I understand, delete this rule.', buttonType: 'danger', block: true, onClick: () => void onDelete(deleting) }]}
              >
                <Flash variant="warning">This action cannot be undone.</Flash>
              </Dialog>
            )}
          </>
        )
      }
    </SettingsAsync>
  );
}
