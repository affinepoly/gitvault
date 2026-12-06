/**
 * Settings → Tags (legacy edit_repositories/pages/tag_protection/index.html.erb): the tag protection
 * deprecation banner, the "Protected tags" Subhead and the "Protected tags have been deprecated"
 * blankslate with "Go to rulesets to create new tag rules" (new tag ruleset).
 *
 * Addition (the directive asks for it; legacy had no list here): the repository's tag rulesets
 * (REST `/rulesets`, target=tag) are listed under the blankslate, linking to their editor.
 */
import { Link as RouterLink } from 'react-router-dom';
import { Blankslate } from '@primer/react/experimental';

import { useApi } from '../../../app/ApiContext';
import { useCurrentRepo } from '../../../repos/RepoContext';
import { listRulesets, rulesetToLegacy } from '../../../api/settings/rules';
import { GrowthBannerPartial } from '../../../legacy/growth-banner-partial/GrowthBannerPartial';
import { EnforcementIcon } from '../../../legacy/repos-rules/components/EnforcementIcon';
import { BorderBox, Subhead, isNotServed, settingsStyles as st, useSettingsData } from '../components';
import { settingsPaths } from '../paths';

export function TagsPage() {
  const { loc } = useCurrentRepo();
  const { api } = useApi();
  const state = useSettingsData(async () => {
    try {
      return (await listRulesets(api, loc)).filter((r) => r.target === 'tag').map((r) => rulesetToLegacy(r));
    } catch (e) {
      if (isNotServed(e)) return [];
      throw e;
    }
  }, [api, loc]);
  const tagRulesets = state.status === 'ok' ? state.data : [];

  return (
    <div>
      <GrowthBannerPartial bannerType="tag_protection_deprecation_header" />
      <Subhead as="h1">Protected tags</Subhead>
      <BorderBox>
        <Blankslate>
          <Blankslate.Heading as="h3">Protected tags have been deprecated</Blankslate.Heading>
          <Blankslate.SecondaryAction href={`#${settingsPaths.newRuleset(loc, 'tag')}`}>Go to rulesets to create new tag rules</Blankslate.SecondaryAction>
        </Blankslate>
      </BorderBox>
      {tagRulesets.length > 0 && (
        <BorderBox className="mt-4" header={<h2 className={`${st.boxTitle} f5`}>Tag rulesets</h2>} as="ul">
          {tagRulesets.map((r) => (
            <li key={r.id} className={`${st.boxRow} d-flex flex-items-center flex-justify-between`}>
              <RouterLink className="f5 text-bold color-fg-default" to={settingsPaths.ruleset(loc, r.id)}>
                {r.name}
              </RouterLink>
              <span className="text-small color-fg-muted">
                <EnforcementIcon enforcement={r.enforcement} />
              </span>
            </li>
          ))}
        </BorderBox>
      )}
    </div>
  );
}
