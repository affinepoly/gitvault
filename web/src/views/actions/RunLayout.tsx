/**
 * Workflow run page frame (`#/{o}/{r}/actions/runs/{id}[/job/{jobId}]`).
 *
 * After decoded app/views/layouts/repository/actions_workflow_run.html.erb (SplitPageLayout:
 * header region, pane, content) and app/components/actions/workflow_runs/header_component.html.erb
 * (PageHeader with the workflow parent link, the 22px status icon, "title #number", and the
 * Cancel workflow / Re-run jobs actions of `_rerun.html.erb` with RerunDialogComponent).
 * The pane is the ported legacy React jobs list (src/legacy/actions-run-jobs-list).
 * Data: `GET .../actions/runs/{id}` and `.../runs/{id}/jobs`, re-fetched every 5 s while the
 * run is not completed (legacy used live-update sockets).
 */
import { PlayIcon, SyncIcon, TriangleDownIcon } from '@primer/octicons-react';
import { ActionList, ActionMenu, Button, Checkbox, Dialog, FormControl, Link, PageHeader } from '@primer/react';
import { useCallback, useMemo, useState } from 'react';
import { Link as RouterLink, Outlet, useOutletContext, useParams } from 'react-router-dom';
import { useApi } from '../../app/ApiContext';
import { cancelRun, getRun, listJobs, listWorkflows, rerunFailedJobs, rerunJob, rerunRun, type Job, type WorkflowRun } from '../../api/actions';
import { ErrorBox } from '../../components/common';
import { useCurrentRepo } from '../../repos/RepoContext';
import { ActionsRunJobsList } from '../../legacy/actions-run-jobs-list/ActionsRunJobsList';
import { StatusIcon } from '../../legacy/actions-run-jobs-list/StatusIcon';
import type { CheckRunConclusion, CheckRunStatus } from '../../legacy/actions-run-jobs-list/types';
import { workflowRouteHref } from '../../legacy/actions-workflows/workflow-path';
import { isNotServed, NotAvailableYet } from '../repo-tabs/Unavailable';
import { toJobGroups } from './map';
import { useLoad } from './use-load';
import styles from './Actions.module.css';

export interface RunContext {
  owner: string;
  repo: string;
  run: WorkflowRun;
  jobs: Job[];
  canWrite: boolean;
  reload: () => void;
  /** Opens the re-run dialog for one job. */
  rerunJob: (job: Job) => void;
}

export const useRunContext = () => useOutletContext<RunContext>();

const POLL_MS = 5000;

type RerunVariant = { kind: 'all' } | { kind: 'failed' } | { kind: 'job'; job: Job };

export function RunLayout() {
  const { api } = useApi();
  const { loc, repo } = useCurrentRepo();
  const { owner, repo: name } = loc;
  const { runId = '', jobId } = useParams();
  const [reloadKey, setReloadKey] = useState(0);
  const reload = useCallback(() => {
    api.clearCache();
    setReloadKey((k) => k + 1);
  }, [api]);
  const [running, setRunning] = useState(false);

  const data = useLoad(
    async () => {
      if (running) api.clearCache();
      const [run, jobs] = await Promise.all([getRun(api, owner, name, runId), listJobs(api, owner, name, runId)]);
      // The run body has no workflow state; disabled workflows cannot be re-run.
      const workflows = await listWorkflows(api, owner, name, 1, 100).catch(() => null);
      const workflow = workflows?.workflows.find((w) => w.id === run.workflow_id);
      const done = run.status === 'completed';
      if (running === done) setRunning(!done);
      return { run, jobs: jobs.jobs, workflowDisabled: Boolean(workflow && workflow.state !== 'active') };
    },
    [api, owner, name, runId, reloadKey],
    running ? POLL_MS : undefined,
  );
  const canWrite = Boolean(repo.permissions?.push);
  const [rerun, setRerun] = useState<RerunVariant | null>(null);

  const jobGroups = useMemo(() => (data.data ? toJobGroups(data.data.jobs, owner, name, canWrite) : []), [data.data, owner, name, canWrite]);

  if (data.status === 'error' && !data.data) {
    return isNotServed(data.error) ? (
      <div className="py-4">
        <NotAvailableYet what="This workflow run" icon={PlayIcon}>
          This GitVault server does not serve workflow runs yet.
        </NotAvailableYet>
      </div>
    ) : (
      <div className="py-4">
        <ErrorBox error={data.error} />
      </div>
    );
  }
  if (!data.data) return <div className="py-4 color-fg-muted">Loading workflow run…</div>;
  const { run, jobs, workflowDisabled } = data.data;
  const ctx: RunContext = { owner, repo: name, run, jobs, canWrite, reload, rerunJob: (job) => setRerun({ kind: 'job', job }) };
  const base = `/${owner}/${name}/actions/runs/${run.id}`;
  const selectedJobId = jobId ? Number(jobId) : null;

  return (
    <div className={styles.runLayout}>
      <div className={styles.runHeader}>
        <RunHeader run={run} jobs={jobs} owner={owner} repo={name} canWrite={canWrite} workflowDisabled={workflowDisabled} onRerun={setRerun} onChanged={reload} />
      </div>
      <nav className={styles.runPane} aria-label="Workflow run">
        <ActionsRunJobsList
          summaryHref={`#${base}`}
          summarySelected={selectedJobId === null}
          jobGroups={jobGroups}
          selectedJobId={selectedJobId}
          showRunDetails
          workflowFileHref={`#/${owner}/${name}/blob/${encodeURIComponent(run.head_branch ?? run.head_sha)}/${run.path}`}
          workflowFileSelected={false}
          viewingCurrent
          onRerunJob={(id) => {
            const job = jobs.find((j) => j.id === id);
            if (job) setRerun({ kind: 'job', job });
          }}
        />
      </nav>
      <main className={styles.runContent}>
        <Outlet context={ctx} />
      </main>
      {rerun && <RerunDialog variant={rerun} run={run} jobs={jobs} owner={owner} repo={name} onClose={() => setRerun(null)} onDone={reload} />}
    </div>
  );
}

function RunHeader({
  run,
  jobs,
  owner,
  repo,
  canWrite,
  workflowDisabled,
  onRerun,
  onChanged,
}: {
  run: WorkflowRun;
  jobs: Job[];
  owner: string;
  repo: string;
  canWrite: boolean;
  workflowDisabled: boolean;
  onRerun: (v: RerunVariant) => void;
  onChanged: () => void;
}) {
  const { api } = useApi();
  const [cancelling, setCancelling] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const canCancel = canWrite && run.status !== 'completed';
  const canRerun = canWrite && run.status === 'completed';
  const canRerunFailed = canRerun && jobs.some((j) => j.status === 'completed' && j.conclusion !== 'success' && j.conclusion !== 'skipped');
  const status = run.status as CheckRunStatus;
  const conclusion = (run.conclusion ?? null) as CheckRunConclusion;

  return (
    <>
      <PageHeader role="banner" aria-label={run.display_title} className="ml-md-3">
        <PageHeader.ContextArea>
          <PageHeader.ParentLink as={RouterLink} to={workflowRouteHref(owner, repo, run.path)}>
            {run.name}
          </PageHeader.ParentLink>
        </PageHeader.ContextArea>
        <PageHeader.TitleArea variant="medium">
          <PageHeader.LeadingVisual>
            <span className="d-flex flex-items-center height-full">
              <StatusIcon status={status} conclusion={conclusion} size={22} />
            </span>
          </PageHeader.LeadingVisual>
          <PageHeader.Title as="h1" className="lh-default">
            <span>
              <span>{run.display_title}</span> <span className="color-fg-muted text-normal">#{run.run_number}</span>
            </span>
          </PageHeader.Title>
        </PageHeader.TitleArea>
        <PageHeader.Actions>
          {canCancel && (
            <Button
              variant="danger"
              loading={cancelling}
              onClick={async () => {
                setCancelling(true);
                setError(null);
                try {
                  await cancelRun(api, owner, repo, run.id);
                  onChanged();
                } catch (e) {
                  setError(e);
                } finally {
                  setCancelling(false);
                }
              }}
            >
              Cancel workflow
            </Button>
          )}
          {canRerun && workflowDisabled && (
            <Button leadingVisual={SyncIcon} trailingVisual={TriangleDownIcon} inactive aria-disabled="true" title="Unable to re-run jobs for disabled workflows">
              Re-run all jobs
            </Button>
          )}
          {canRerun && !workflowDisabled && canRerunFailed && (
            <ActionMenu>
              <ActionMenu.Button leadingVisual={SyncIcon}>Re-run jobs</ActionMenu.Button>
              <ActionMenu.Overlay align="end">
                <ActionList>
                  <ActionList.Item onSelect={() => onRerun({ kind: 'all' })}>Re-run all jobs</ActionList.Item>
                  <ActionList.Item onSelect={() => onRerun({ kind: 'failed' })}>Re-run failed jobs</ActionList.Item>
                </ActionList>
              </ActionMenu.Overlay>
            </ActionMenu>
          )}
          {canRerun && !workflowDisabled && !canRerunFailed && <Button onClick={() => onRerun({ kind: 'all' })}>Re-run all jobs</Button>}
        </PageHeader.Actions>
      </PageHeader>
      {error !== null && (
        <div className="mt-2">
          <ErrorBox error={error} />
        </div>
      )}
    </>
  );
}

/** `RerunDialogComponent`: title, "A new attempt … including <strong>…</strong> and dependents:", job list, debug logging. */
function RerunDialog({ variant, run, jobs, owner, repo, onClose, onDone }: { variant: RerunVariant; run: WorkflowRun; jobs: Job[]; owner: string; repo: string; onClose: () => void; onDone: () => void }) {
  const { api } = useApi();
  const [debug, setDebug] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const title = variant.kind === 'failed' ? 'Re-run failed jobs' : variant.kind === 'job' ? 'Re-run single job' : 'Re-run all jobs';
  const what = variant.kind === 'failed' ? 'all failed jobs' : variant.kind === 'job' ? variant.job.name : 'all the jobs';
  const listed = useMemo(() => {
    if (variant.kind === 'all') return jobs;
    if (variant.kind === 'failed') return jobs.filter((j) => j.status === 'completed' && j.conclusion !== 'success' && j.conclusion !== 'skipped');
    // The job and the jobs that need it (downstream list).
    const ids = new Set([variant.job.id]);
    let grew = true;
    while (grew) {
      grew = false;
      for (const j of jobs) if (!ids.has(j.id) && (j.needs ?? []).some((n) => ids.has(n))) (ids.add(j.id), (grew = true));
    }
    return jobs.filter((j) => ids.has(j.id));
  }, [variant, jobs]);

  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      if (variant.kind === 'all') await rerunRun(api, owner, repo, run.id, debug);
      else if (variant.kind === 'failed') await rerunFailedJobs(api, owner, repo, run.id, debug);
      else await rerunJob(api, owner, repo, variant.job.id, debug);
      onClose();
      onDone();
    } catch (e) {
      setError(e);
      setBusy(false);
    }
  };

  return (
    <Dialog
      title={title}
      subtitle={
        <>
          A new attempt of this workflow will be started, including <strong>{what}</strong>
          {variant.kind !== 'all' && ' and dependents'}:
        </>
      }
      width="large"
      onClose={onClose}
      footerButtons={[
        { content: 'Cancel', onClick: onClose },
        { content: busy ? 'Re-running...' : 'Re-run jobs', buttonType: 'primary', onClick: submit, disabled: busy },
      ]}
    >
      <div className="border rounded py-2 px-3">
        <ul className="list-style-none">
          {listed.map((j) => (
            <li key={j.id} className="pt-2 d-flex flex-items-center">
              <span className="mr-2 flex-shrink-0 d-flex">
                <StatusIcon status={j.status as CheckRunStatus} conclusion={(j.conclusion ?? null) as CheckRunConclusion} />
              </span>
              {j.name}
            </li>
          ))}
        </ul>
      </div>
      <FormControl className="mt-3">
        <Checkbox checked={debug} onChange={(e) => setDebug(e.target.checked)} />
        <FormControl.Label className="text-normal">
          Enable{' '}
          <Link inline href="https://docs.gitvault.com/actions/monitoring-and-troubleshooting-workflows/enabling-debug-logging" target="_blank" rel="noreferrer">
            debug logging
          </Link>
        </FormControl.Label>
      </FormControl>
      {error !== null && (
        <div className="mt-3">
          <ErrorBox error={error} />
        </div>
      )}
    </Dialog>
  );
}
