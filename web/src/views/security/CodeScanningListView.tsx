/**
 * Code scanning alerts (`/{owner}/{repo}/security/code-scanning?q=&page=`).
 * Server-rendered in legacy: /work/decoded/app/views/repos/code_scanning/index.html.erb
 * with components/code_scanning/table_component (Box--condensed Box--responsive),
 * alert_table_header_component (Open / Closed, Tool, Branch, Severity, Sort menus)
 * and alert_table_row_component (state octicon, bold title, severity label from the
 * ported code-scanning-shared badges, classifications, "#n opened 2 days ago •
 * Detected by CodeQL in path:line"). Built with Primer React and the Security
 * CSS module. Checkboxes, assignees and tracking links are dropped (no endpoints).
 *
 * Data: `GET /repos/{o}/{r}/code-scanning/alerts` (gitvault-api-security, mocked
 * until mounted), filters mapped by `codeScanningParams`.
 */
import { CodescanIcon, ShieldCheckIcon, ShieldIcon, ShieldSlashIcon } from '@primer/octicons-react';
import { ActionList, ActionMenu, Button, CounterLabel, Heading, Label, Link } from '@primer/react';
import { RelativeTime } from '../../components/RelativeTime';
import { Blankslate } from '@primer/react/experimental';
import { useMemo, useState } from 'react';
import { Link as RouterLink, useNavigate, useSearchParams } from 'react-router-dom';

import { useApi } from '../../app/ApiContext';
import { facetCounts, listCodeScanningAlerts, parseAlertQuery, replaceQualifier, type CodeScanningAlert } from '../../api/security';
import { useAsync } from '../../components/common';
import { RuleSeverityBadge } from '../../legacy/code-scanning-shared/RuleSeverityBadge';
import { SecuritySeverityBadge } from '../../legacy/code-scanning-shared/SecuritySeverityBadge';
import type { RuleSeverity, SecuritySeverity } from '../../legacy/code-scanning-shared/types';
import { ListFilterButton } from '../../legacy/list-filter-button/ListFilterButton';
import { useCurrentRepo } from '../../repos/RepoContext';
import { TabAsync } from '../repo-tabs/Unavailable';
import { AlertFilterBar, AlertPagination, lastPage } from './ListChrome';
import { codeScanningStateLabel, reverseTruncatePath } from './mappers';
import { codeScanningAlertPath, codeScanningListPath, shortRef } from './paths';
import styles from './Security.module.css';

export const DEFAULT_CODE_SCANNING_QUERY = 'is:open branch:main';

/** CodeScanning::AlertSeverityComponent: the security severity label wins, else the rule severity badge. */
export function CodeScanningSeverity({ alert, className }: { alert: CodeScanningAlert; className?: string }) {
  if (alert.rule.security_severity_level) return <SecuritySeverityBadge severity={alert.rule.security_severity_level as SecuritySeverity} className={className} />;
  if (alert.rule.severity) return <RuleSeverityBadge severity={alert.rule.severity as RuleSeverity} className={className} />;
  return null;
}

/** SecurityCenter::StateComponent icon of a row. */
function StateIcon({ alert }: { alert: CodeScanningAlert }) {
  if (alert.state === 'fixed') return <ShieldCheckIcon className="fgColor-done" aria-label="Fixed" />;
  if (alert.state === 'dismissed') return <ShieldSlashIcon className="fgColor-muted" aria-label="Dismissed" />;
  return <ShieldIcon className="fgColor-muted" aria-label="Open" />;
}

function FilterMenu({ label, options, current, toQuery }: { label: string; options: { value: string; label?: string; count?: number }[]; current: string | undefined; toQuery: (v: string | undefined) => string }) {
  const navigate = useNavigate();
  const { loc } = useCurrentRepo();
  const [open, setOpen] = useState(false);
  return (
    <ActionMenu open={open} onOpenChange={setOpen}>
      <ActionMenu.Anchor>
        <ListFilterButton aria-expanded={open} aria-haspopup="menu">
          {label}
        </ListFilterButton>
      </ActionMenu.Anchor>
      <ActionMenu.Overlay align="end">
        <ActionList selectionVariant="single" aria-label={`Filter by ${label.toLowerCase()}`}>
          {options.length === 0 && <ActionList.Item disabled>No options</ActionList.Item>}
          {options.map((o) => (
            <ActionList.Item key={o.value} selected={current === o.value} onSelect={() => navigate(codeScanningListPath(loc, toQuery(current === o.value ? undefined : o.value)))}>
              {o.label ?? o.value}
              {o.count !== undefined && (
                <ActionList.TrailingVisual>
                  <CounterLabel>{o.count}</CounterLabel>
                </ActionList.TrailingVisual>
              )}
            </ActionList.Item>
          ))}
        </ActionList>
      </ActionMenu.Overlay>
    </ActionMenu>
  );
}

function AlertRow({ alert, queryString }: { alert: CodeScanningAlert; queryString: string }) {
  const { loc } = useCurrentRepo();
  const inst = alert.most_recent_instance;
  const path = inst.location.path;
  const truncated = reverseTruncatePath(path, 24) || '(no path)';
  const closedReason = alert.state === 'dismissed' ? alert.dismissed_reason : null;
  const ts = alert.state === 'fixed' ? alert.fixed_at : alert.state === 'dismissed' ? alert.dismissed_at : alert.created_at;
  const filterLink = (key: string, value: string) => codeScanningListPath(loc, replaceQualifier(queryString, key, value));
  return (
    <li className={`${styles.BoxRow} ${styles.BoxRowHover} d-flex flex-justify-between flex-row mt-0`} data-testid="code-scanning-alert">
      <div className="d-flex">
        <div className="d-flex mr-2 mt-1">
          <StateIcon alert={alert} />
        </div>
        <div className="d-flex flex-column flex-auto min-width-0 lh-default mr-2" id={`alert-${alert.number}`}>
          <div className="flex-items-start d-flex flex-wrap wb-break-word">
            <Link as={RouterLink} to={codeScanningAlertPath(loc, alert.number)} className="fgColor-default mr-2 f4 text-bold">
              {alert.rule.description || alert.rule.name}
            </Link>
            <div style={{ gap: 'var(--base-size-4)' }} className="mt-1 d-flex flex-wrap flex-items-start">
              <CodeScanningSeverity alert={alert} className="flex-shrink-0" />
              {inst.classifications.map((c) => (
                <Label key={c} variant="secondary">
                  {c}
                </Label>
              ))}
            </div>
          </div>
          <div className="text-small fgColor-muted mt-1">
            <span>#{alert.number}</span> {codeScanningStateLabel(alert)}
            {closedReason && (
              <>
                {' '}
                as <span className="text-bold">{closedReason}</span>
              </>
            )}{' '}
            {ts && <RelativeTime datetime={ts} />} &bull;{' '}
            <Link as={RouterLink} to={filterLink('tool', alert.tool.name)} muted className="f6">
              Detected by <b>{alert.tool.name}</b>
            </Link>{' '}
            in{' '}
            <span title={path} className="text-bold">
              {truncated}
            </span>
            :{inst.location.start_line}
          </div>
        </div>
      </div>
      <div className="no-wrap mt-1 ml-2 d-flex flex-items-center fgColor-muted text-small">{shortRef(inst.ref)}</div>
    </li>
  );
}

export function CodeScanningListView() {
  const { api } = useApi();
  const { loc, repo } = useCurrentRepo();
  const [params] = useSearchParams();
  const navigate = useNavigate();
  const defaultQuery = `is:open branch:${repo.default_branch}`;
  const queryString = params.get('q') ?? defaultQuery;
  const page = Math.max(1, Number(params.get('page') ?? 1) || 1);
  const q = useMemo(() => parseAlertQuery(queryString), [queryString]);
  const state = useAsync(() => listCodeScanningAlerts(api, loc.owner, loc.repo, queryString, page), [api, loc.owner, loc.repo, queryString, page]);

  return (
    <>
      <Heading as="h2" className="f2 text-normal mb-3">
        Code scanning
      </Heading>
      <AlertFilterBar query={queryString} label="Filter alerts" placeholder="Filter alerts" toPath={(raw) => codeScanningListPath(loc, raw || defaultQuery)} />
      <TabAsync state={state} what="Code scanning" icon={CodescanIcon} label="Loading alerts…">
        {(data) => {
          const text = q.text.toLowerCase();
          const rows = text ? data.items.filter((a) => `${a.rule.description} ${a.most_recent_instance.location.path}`.toLowerCase().includes(text)) : data.items;
          const isOpen = q.state === 'open';
          return (
            <>
              <div className={`${styles.Box} ${styles.Condensed} mt-3`}>
                <div className={`${styles.BoxHeader} d-flex flex-items-center flex-justify-between flex-wrap p-2`}>
                  <div style={{ gap: 'var(--base-size-4)' }} className="d-flex flex-items-center">
                    <Button variant="invisible" leadingVisual={ShieldIcon} className={isOpen ? 'fgColor-default text-bold' : 'fgColor-muted'} aria-current={isOpen} onClick={() => navigate(codeScanningListPath(loc, replaceQualifier(queryString, 'is', 'open')))}>
                      {data.open.toLocaleString()} Open
                    </Button>
                    <Button variant="invisible" leadingVisual={ShieldCheckIcon} className={!isOpen ? 'fgColor-default text-bold' : 'fgColor-muted'} aria-current={!isOpen} onClick={() => navigate(codeScanningListPath(loc, replaceQualifier(queryString, 'is', 'closed')))}>
                      {data.closed.toLocaleString()} Closed
                    </Button>
                  </div>
                  <div className="d-flex flex-wrap">
                    <FilterMenu label="Tool" options={facetCounts(data.items, (a) => a.tool.name).map((f) => ({ value: f.value, count: f.count }))} current={q.filters.tool?.[0]} toQuery={(v) => replaceQualifier(queryString, 'tool', v)} />
                    <FilterMenu label="Branch" options={[{ value: repo.default_branch }, ...facetCounts(data.items, (a) => shortRef(a.most_recent_instance.ref)).filter((f) => f.value !== repo.default_branch).map((f) => ({ value: f.value }))]} current={q.filters.branch?.[0]} toQuery={(v) => replaceQualifier(queryString, 'branch', v)} />
                    <FilterMenu
                      label="Severity"
                      options={['critical', 'high', 'medium', 'low', 'error', 'warning', 'note'].map((s) => ({ value: s, label: s[0]?.toUpperCase() + s.slice(1) }))}
                      current={q.filters.severity?.[0]}
                      toQuery={(v) => replaceQualifier(queryString, 'severity', v)}
                    />
                    <FilterMenu
                      label="Sort"
                      options={[
                        { value: 'created', label: 'Newest' },
                        { value: 'oldest', label: 'Oldest' },
                        { value: 'updated', label: 'Recently updated' },
                      ]}
                      current={q.sort ?? 'created'}
                      toQuery={(v) => replaceQualifier(queryString, 'sort', v === 'created' ? undefined : v)}
                    />
                  </div>
                </div>
                {rows.length ? (
                  <ul className={styles.BoxList}>
                    {rows.map((a) => (
                      <AlertRow key={a.number} alert={a} queryString={queryString} />
                    ))}
                  </ul>
                ) : (
                  <Blankslate spacious>
                    <Blankslate.Visual>
                      <ShieldCheckIcon size="medium" />
                    </Blankslate.Visual>
                    <Blankslate.Heading as="h3">{queryString === defaultQuery ? 'No code scanning alerts here!' : 'No results matched your search.'}</Blankslate.Heading>
                    {queryString !== defaultQuery && <Blankslate.SecondaryAction href={`${codeScanningListPath(loc)}`}>Clear current search query, filters, and sorts</Blankslate.SecondaryAction>}
                  </Blankslate>
                )}
              </div>
              <AlertPagination page={page} last={lastPage(data.links, page)} toPath={(p) => `${codeScanningListPath(loc, queryString)}&page=${p}`} />
            </>
          );
        }}
      </TabAsync>
    </>
  );
}
