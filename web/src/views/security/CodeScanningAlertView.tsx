/**
 * Code scanning alert (`#/{owner}/{repo}/security/code-scanning/{n}`), after the
 * server-rendered /work/decoded/app/views/repos/code_scanning/show.html.erb in
 * Repos::Security::SecurityShowPageComponent: the ported
 * code-scanning-alert-show-header (title, state, branch, dismiss / reopen), the
 * location Box (path header, flagged line, the instance message), the Rule Box
 * (Tool / Rule ID / Query header and the rule help as markdown), and the ported
 * code-scanning-alert-sidebar (severity, affected branches, tags, weaknesses).
 * The source line itself is not fetched (the location box shows the line range);
 * the alert timeline, autofix (out of scope) and "show paths" are dropped.
 *
 * Data: `GET /repos/{o}/{r}/code-scanning/alerts/{n}` and `/instances`; dismiss
 * and reopen through `PATCH` (gitvault-api-security, mocked until mounted).
 */
import { CodescanIcon, FileCodeIcon } from '@primer/octicons-react';
import { Button, Link } from '@primer/react';
import { useState } from 'react';
import { Link as RouterLink, useParams } from 'react-router-dom';

import { useApi } from '../../app/ApiContext';
import { cweNumbers, getCodeScanningAlert, listCodeScanningInstances, replaceQualifier, updateCodeScanningAlert, type CodeScanningAlert, type CodeScanningUpdate } from '../../api/security';
import { useAsync } from '../../components/common';
import { CodeScanningAlertShowHeader } from '../../legacy/code-scanning-alert-show-header/CodeScanningAlertShowHeader';
import { CodeScanningAlertSidebar } from '../../legacy/code-scanning-alert-sidebar/CodeScanningAlertSidebar';
import type { RuleSeverity, SecuritySeverity } from '../../legacy/code-scanning-shared/types';
import { useCurrentRepo } from '../../repos/RepoContext';
import { TabAsync } from '../repo-tabs/Unavailable';
import { affectedBranches } from './mappers';
import { blobPath, codeScanningListPath, shortRef } from './paths';
import { ShowContainer, ShowPage } from './SecurityLayout';
import { SecurityMarkdown } from './SecurityMarkdown';
import { useStickyAsync } from './useStickyAsync';
import styles from './Security.module.css';


function LocationBox({ alert }: { alert: CodeScanningAlert }) {
  const { loc } = useCurrentRepo();
  const inst = alert.most_recent_instance;
  const l = inst.location;
  const lines = l.end_line > l.start_line ? `${l.start_line}-${l.end_line}` : `${l.start_line}`;
  return (
    <div className={`${styles.Box} mb-4`}>
      <div style={{ gap: 'var(--base-size-8)' }} className={`${styles.BoxHeader} py-2 px-3 d-flex flex-items-center`}>
        <FileCodeIcon className="fgColor-muted" />
        <Link as={RouterLink} to={`${blobPath(loc, inst.commit_sha, l.path)}#L${lines.replace('-', '-L')}`} className="text-mono f6 fgColor-default wb-break-all">
          {l.path}:{lines}
        </Link>
      </div>
      <div className="pt-2">
        <div className={styles.CodeLine}>
          <span className={styles.CodeLineNumber}>{l.start_line}</span>
          <span className="fgColor-muted text-italic">
            columns {l.start_column}–{l.end_column}
          </span>
        </div>
        <div className={styles.CodeMessage}>{inst.message.text}</div>
      </div>
    </div>
  );
}

function RuleBox({ alert }: { alert: CodeScanningAlert }) {
  const [expanded, setExpanded] = useState(false);
  const help = alert.rule.help ?? alert.rule.full_description ?? '';
  const long = help.length > 600;
  return (
    <div className={styles.Box}>
      <div style={{ gap: 'var(--base-size-24)' }} className={`${styles.BoxHeader} d-flex flex-wrap`}>
        <div>
          <div className="text-small fgColor-muted">Tool</div>
          <div className="text-bold">
            {alert.tool.name}
            {alert.tool.version ? <span className="fgColor-muted text-normal"> {alert.tool.version}</span> : null}
          </div>
        </div>
        <div>
          <div className="text-small fgColor-muted">Rule ID</div>
          <div className="text-mono f6">{alert.rule.id}</div>
        </div>
        <div>
          <div className="text-small fgColor-muted">Query</div>
          {alert.rule.help_uri && /^https?:\/\//.test(alert.rule.help_uri) ? (
            <Link href={alert.rule.help_uri} target="_blank" rel="noopener noreferrer">
              View source
            </Link>
          ) : (
            <span className="fgColor-muted">—</span>
          )}
        </div>
      </div>
      <div className={`${styles.BoxBody} p-4`}>
        {help ? (
          <>
            <div className={long && !expanded ? styles.RuleHelpCollapsed : undefined}>
              <SecurityMarkdown source={help} />
            </div>
            {long && (
              <Button variant="invisible" size="small" className="mt-2" onClick={() => setExpanded((e) => !e)}>
                {expanded ? 'Show less' : 'Show more'}
              </Button>
            )}
          </>
        ) : (
          <p className="fgColor-muted mb-0">No rule help available for this alert.</p>
        )}
      </div>
    </div>
  );
}

function AlertPage({ alert, onUpdate }: { alert: CodeScanningAlert; onUpdate: (b: CodeScanningUpdate) => Promise<void> }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const listQuery = 'is:open';
  const instances = useAsync(() => listCodeScanningInstances(api, loc.owner, loc.repo, alert.number), [api, loc.owner, loc.repo, alert.number, alert.state]);
  const statusDate = alert.state === 'fixed' ? alert.fixed_at : alert.state === 'dismissed' ? alert.dismissed_at : alert.created_at;
  const sev = alert.rule.security_severity_level ?? alert.rule.severity ?? '';
  return (
    <ShowPage
      header={
        <CodeScanningAlertShowHeader
          alertTitle={alert.rule.description || alert.rule.name}
          alertNumber={alert.number}
          backButtonUrl={codeScanningListPath(loc)}
          branchName={shortRef(alert.most_recent_instance.ref)}
          status={alert.state}
          statusDate={statusDate}
          onDismiss={(reason, comment) => onUpdate({ state: 'dismissed', dismissed_reason: reason as CodeScanningUpdate['dismissed_reason'], dismissed_comment: comment || undefined })}
          onReopen={() => onUpdate({ state: 'open' })}
        />
      }
      main={
        <>
          <LocationBox alert={alert} />
          <RuleBox alert={alert} />
        </>
      }
      sidebar={
        <CodeScanningAlertSidebar
          ruleSeverity={(alert.rule.severity ?? 'none') as RuleSeverity}
          securitySeverity={(alert.rule.security_severity_level ?? null) as SecuritySeverity | null}
          severityFilterUrl={codeScanningListPath(loc, replaceQualifier(listQuery, 'severity', sev))}
          affectedBranches={instances.status === 'ok' ? affectedBranches(instances.data, (b) => codeScanningListPath(loc, `is:open branch:${b}`)) : instances.status === 'loading' ? null : []}
          ruleTags={(alert.rule.tags ?? []).filter((t) => !/^external\/cwe\//.test(t)).map((t) => ({ name: t, path: codeScanningListPath(loc, `is:open tag:${t}`) }))}
          cweNumbers={cweNumbers(alert.rule.tags)}
        />
      }
    />
  );
}

export function CodeScanningAlertView() {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const n = Number(useParams().number);
  const [version, setVersion] = useState(0);
  const state = useStickyAsync(() => getCodeScanningAlert(api, loc.owner, loc.repo, n), `${loc.owner}/${loc.repo}#${n}`, [api, version]);
  const onUpdate = async (body: CodeScanningUpdate) => {
    await updateCodeScanningAlert(api, loc.owner, loc.repo, n, body);
    setVersion((v) => v + 1);
  };
  if (state.status !== 'ok')
    return (
      <ShowContainer>
        <p className="mb-3">
          <Link as={RouterLink} to={codeScanningListPath(loc)}>
            ← Code scanning alerts
          </Link>
        </p>
        <TabAsync state={state} what="This code scanning alert" icon={CodescanIcon} label="Loading alert…">
          {() => null}
        </TabAsync>
      </ShowContainer>
    );
  return <AlertPage alert={state.data} onUpdate={onUpdate} />;
}
