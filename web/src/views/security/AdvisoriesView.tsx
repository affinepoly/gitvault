/**
 * Repository security advisories (`/{owner}/{repo}/security/advisories?state=`),
 * after /work/decoded/app/components/repos/advisories/advisory_list_component.html.erb
 * and views/repos/advisories/_row.html.erb: a Box whose header holds the
 * Triage / Draft / Published / Closed segmented control with counts, one row per
 * advisory (state octicon, title, GHSA id, "published 3 days ago by …",
 * severity label) and the Advisory Database note under the list.
 *
 * Data: `GET /repos/{o}/{r}/security-advisories` (no Rust route yet: mocked in
 * dev, "not available yet" on the real server). Counts come from one unfiltered
 * request; the selected state filters it client-side.
 */
import { CheckIcon, InboxIcon, InfoIcon, ShieldIcon, ShieldSlashIcon, XIcon } from '@primer/octicons-react';
import { Label, Link, SegmentedControl } from '@primer/react';
import { RelativeTime } from '../../components/RelativeTime';
import type { LabelColorOptions } from '@primer/react';
import { Blankslate } from '@primer/react/experimental';
import { Link as RouterLink, useNavigate, useSearchParams } from 'react-router-dom';

import { useApi } from '../../app/ApiContext';
import { listAdvisories, type AdvisoryState, type RepositoryAdvisory } from '../../api/security';
import { useAsync } from '../../components/common';
import { useCurrentRepo } from '../../repos/RepoContext';
import { TabAsync } from '../repo-tabs/Unavailable';
import { advisoriesPath, advisoryPath } from './paths';
import { Subhead } from './SecurityLayout';
import styles from './Security.module.css';

const SEVERITY_VARIANT: Record<string, LabelColorOptions> = { critical: 'danger', high: 'severe', medium: 'attention', moderate: 'attention', low: 'secondary' };

/** DependabotAlerts::SeverityLabelComponent (verbose: false). */
export function AdvisorySeverityLabel({ severity, size }: { severity: string | null; size?: 'small' | 'large' }) {
  if (!severity) return null;
  return (
    <Label variant={SEVERITY_VARIANT[severity] ?? 'secondary'} size={size} className="text-capitalize">
      {severity}
    </Label>
  );
}

/** `RepositoryAdvisories::ShowView#state_badge_icon` / `state_text_color`. */
export function advisoryStateIcon(state: AdvisoryState) {
  switch (state) {
    case 'published':
      return { Icon: ShieldIcon, color: 'fgColor-success' };
    case 'closed':
    case 'withdrawn':
      return { Icon: ShieldSlashIcon, color: 'fgColor-muted' };
    case 'triage':
      return { Icon: InboxIcon, color: 'fgColor-attention' };
    default:
      return { Icon: ShieldIcon, color: 'fgColor-muted' };
  }
}

const STATES: { state: AdvisoryState; label: string; icon: typeof ShieldIcon }[] = [
  { state: 'triage', label: 'Triage', icon: InboxIcon },
  { state: 'draft', label: 'Draft', icon: ShieldIcon },
  { state: 'published', label: 'Published', icon: CheckIcon },
  { state: 'closed', label: 'Closed', icon: XIcon },
];

function AdvisoryRow({ advisory }: { advisory: RepositoryAdvisory }) {
  const { loc } = useCurrentRepo();
  const { Icon, color } = advisoryStateIcon(advisory.state);
  const who = (u: { login: string } | null) =>
    u ? (
      <Link as={RouterLink} to={`/${encodeURIComponent(u.login)}`} muted>
        {u.login}
      </Link>
    ) : (
      'ghost'
    );
  return (
    <li className={`${styles.BoxRow} ${styles.BoxRowHover} p-0`}>
      <div className="d-flex position-relative">
        <div className="flex-shrink-0 pt-2 pl-3">
          <Icon className={color} aria-label={`${advisory.state[0]?.toUpperCase()}${advisory.state.slice(1)} advisory`} />
        </div>
        <div className="d-flex flex-auto flex-column flex-md-row p-2 pr-3">
          <div className="lh-condensed flex-auto">
            <Link as={RouterLink} to={advisoryPath(loc, advisory.ghsa_id)} className="v-align-middle h4 fgColor-default">
              {advisory.summary}
            </Link>
            <div className="mt-1 text-small fgColor-muted">
              {advisory.ghsa_id}{' '}
              {advisory.state === 'published' && advisory.published_at ? (
                <>
                  published <RelativeTime datetime={advisory.published_at} /> by {who(advisory.publisher)}
                </>
              ) : advisory.state === 'closed' && advisory.closed_at ? (
                <>
                  by {who(advisory.author)} was closed <RelativeTime datetime={advisory.closed_at} />
                </>
              ) : (
                <>
                  opened <RelativeTime datetime={advisory.created_at} /> by {who(advisory.author)}
                </>
              )}
            </div>
          </div>
          {advisory.severity && (
            <div className="pl-md-2 pt-2 pt-md-0 flex-shrink-0">
              <AdvisorySeverityLabel severity={advisory.severity} />
            </div>
          )}
        </div>
      </div>
    </li>
  );
}

export function AdvisoriesView() {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const navigate = useNavigate();
  const [params] = useSearchParams();
  const state = useAsync(() => listAdvisories(api, loc.owner, loc.repo), [api, loc.owner, loc.repo]);

  return (
    <>
      <Subhead>Security advisories</Subhead>
      <TabAsync state={state} what="Security advisories" icon={ShieldIcon} label="Loading advisories…">
        {(all) => {
          const count = (s: AdvisoryState) => all.filter((a) => a.state === s || (s === 'closed' && a.state === 'withdrawn')).length;
          const visible = STATES.filter((s) => s.state === 'published' || count(s.state) > 0);
          const current = (params.get('state') as AdvisoryState | null) ?? 'published';
          const rows = all.filter((a) => a.state === current || (current === 'closed' && a.state === 'withdrawn'));
          const label = STATES.find((s) => s.state === current)?.label.toLowerCase() ?? current;
          return (
            <>
              <div className={styles.Box}>
                {visible.length > 1 && (
                  <div className={`${styles.BoxHeader} p-2 d-flex flex-items-center flex-justify-between`}>
                    <SegmentedControl aria-label="Sort advisories" onChange={(i) => navigate(advisoriesPath(loc, visible[i]?.state))}>
                      {visible.map((s) => (
                        <SegmentedControl.Button key={s.state} leadingVisual={s.icon} selected={s.state === current}>
                          {`${count(s.state).toLocaleString()} ${s.label}`}
                        </SegmentedControl.Button>
                      ))}
                    </SegmentedControl>
                  </div>
                )}
                {rows.length ? (
                  <ul className={styles.BoxList}>
                    {rows.map((a) => (
                      <AdvisoryRow key={a.ghsa_id} advisory={a} />
                    ))}
                  </ul>
                ) : (
                  <Blankslate spacious>
                    <Blankslate.Visual>
                      <ShieldIcon size="medium" />
                    </Blankslate.Visual>
                    <Blankslate.Heading as="h2">{`There aren't any ${label} security advisories`}</Blankslate.Heading>
                  </Blankslate>
                )}
              </div>
              {all.length > 0 && (
                <div className="fgColor-muted text-small mt-3">
                  <InfoIcon /> Learn more about advisories related to{' '}
                  <strong>
                    {loc.owner}/{loc.repo}
                  </strong>{' '}
                  in the GitVault Advisory Database
                </div>
              )}
            </>
          );
        }}
      </TabAsync>
    </>
  );
}
