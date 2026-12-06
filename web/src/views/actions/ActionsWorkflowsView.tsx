/**
 * Actions → "All workflows" and per-workflow runs (`#/{o}/{r}/actions[/workflows/{file}]`).
 *
 * Replaces the legacy route containers `packages/actions-workflows/routes/workflows-layout.tsx`
 * (`WorkflowsLayout`) and `routes/workflow-runs.tsx`, which read Rails route payloads. The
 * presentational parts are the ported legacy components (src/legacy/actions-workflows):
 * WorkflowsLayoutView (FilteredListPageLayout + WorkflowSidebar + footer), WorkflowPageHeader,
 * WorkflowRunsPage (filter, list, pagination). Data comes from REST:
 * `GET .../actions/workflows`, `GET .../actions/runs` or `.../workflows/{file}/runs` with the
 * filter qualifiers mapped to REST parameters (src/api/actions.ts `parseRunsQuery`).
 */
import { PlayIcon } from '@primer/octicons-react';
import { useCallback, useMemo, useState } from 'react';
import { useParams, useSearchParams } from 'react-router-dom';
import { useApi } from '../../app/ApiContext';
import { listRuns, listWorkflows, parseRunsQuery, runsQueryParams } from '../../api/actions';
import { useCurrentRepo } from '../../repos/RepoContext';
import { WorkflowRunsPage } from '../../legacy/actions-workflows/components/workflow-runs/WorkflowRunsPage';
import { useWorkflowSidebarState } from '../../legacy/actions-workflows/hooks/use-workflow-sidebar-state';
import { usePinnedWorkflowIds, useWorkflowPinning } from '../../legacy/actions-workflows/hooks/use-workflow-pinning';
import { WorkflowPageHeader, WorkflowsLayoutView } from '../../legacy/actions-workflows/routes/workflows-layout';
import { workflowRouteMatchesPath, workflowRouteParam } from '../../legacy/actions-workflows/workflow-path';
import type { Workflow } from '../../legacy/actions-workflows/views/models';
import { isNotServed, NotAvailableYet } from '../repo-tabs/Unavailable';
import { ErrorBox } from '../../components/common';
import { toRunViewModel, toWorkflow } from './map';
import { useLoad } from './use-load';

const RUNS_PER_PAGE = 25;
/** Legacy caps deep pagination at 1000 results (`pageLimitReached`). */
const MAX_RESULTS = 1000;

export function ActionsWorkflowsView() {
  const { api } = useApi();
  const { loc, repo } = useCurrentRepo();
  const { owner, repo: name } = loc;
  const params = useParams();
  const workflowFile = workflowRouteParam(params);
  const [reloadKey, setReloadKey] = useState(0);
  const refresh = useCallback(() => setReloadKey((k) => k + 1), []);

  const workflows = useLoad(async () => {
    const r = await listWorkflows(api, owner, name, 1, 100);
    return { total: r.total_count, workflows: r.workflows.map(toWorkflow) };
  }, [api, owner, name, reloadKey]);

  if (workflows.status === 'error') {
    return isNotServed(workflows.error) ? (
      <NotAvailableYet what="GitVault Actions" icon={PlayIcon}>
        This GitVault server does not serve workflow runs yet.
      </NotAvailableYet>
    ) : (
      <ErrorBox error={workflows.error} />
    );
  }
  const data = workflows.data ?? { total: 0, workflows: [] as Workflow[] };
  return (
    <ActionsLayout
      key={`${owner}/${name}`}
      owner={owner}
      repo={name}
      canWrite={Boolean(repo.permissions?.push)}
      workflows={data.workflows}
      totalWorkflows={data.total}
      workflowFile={workflowFile}
      refresh={refresh}
      reloadKey={reloadKey}
    />
  );
}

interface LayoutProps {
  owner: string;
  repo: string;
  canWrite: boolean;
  workflows: Workflow[];
  totalWorkflows: number;
  workflowFile: string;
  refresh: () => void;
  reloadKey: number;
}

function ActionsLayout({ owner, repo, canWrite, workflows, totalWorkflows, workflowFile, refresh, reloadKey }: LayoutProps) {
  const state = useWorkflowSidebarState({ initialWorkflows: workflows, totalCount: totalWorkflows, owner, repo });
  const pinnedWorkflowIds = usePinnedWorkflowIds(owner, repo);
  const { pinWorkflow, unpinWorkflow } = useWorkflowPinning({ owner, repo, refreshWorkflows: refresh });
  const selected = workflowFile ? state.filteredAndSortedWorkflows.find((w) => workflowRouteMatchesPath(workflowFile, w)) ?? workflows.find((w) => workflowRouteMatchesPath(workflowFile, w)) : undefined;
  const title = workflowFile ? (selected?.name ?? workflowFile) : 'All workflows';

  const header = (
    <WorkflowPageHeader
      owner={owner}
      repo={repo}
      header={
        selected
          ? {
              title: selected.name,
              descriptionText: selected.state === 'active' ? undefined : 'This workflow was disabled manually.',
              descriptionLinkText: selected.path,
              descriptionLinkUrl: `/${owner}/${repo}/blob/HEAD/${selected.path}`,
              workflowId: BigInt(selected.id),
              workflowActive: selected.state === 'active',
            }
          : { title }
      }
      canCreateWorkflow={false}
      allowPinning={canWrite}
      workflowFilename={workflowFile || undefined}
      pinnedWorkflowIds={pinnedWorkflowIds}
      onPinWorkflow={(id) => pinWorkflow(id)}
      onUnpinWorkflow={(id) => unpinWorkflow(id)}
      onWorkflowDisabled={refresh}
    />
  );

  return (
    <WorkflowsLayoutView
      header={header}
      title={title}
      state={state}
      canCreateWorkflow={false}
      showDeployments
      showAttestations={false}
      showRunners={canWrite}
      showUsageMetrics={false}
      storageKey="actions-workflows"
      pinnedWorkflowIds={pinnedWorkflowIds}
      allowPinning={canWrite}
      owner={owner}
      repo={repo}
      selection={workflowFile ? { type: 'workflow', filename: workflowFile } : { type: 'all-workflows' }}
      refreshWorkflows={refresh}
    >
      <RunsContent owner={owner} repo={repo} canWrite={canWrite} workflowFile={workflowFile} workflowId={selected?.id} reloadKey={reloadKey} title={title} />
    </WorkflowsLayoutView>
  );
}

function RunsContent({ owner, repo, canWrite, workflowFile, workflowId, reloadKey, title }: { owner: string; repo: string; canWrite: boolean; workflowFile: string; workflowId?: number; reloadKey: number; title: string }) {
  const { api } = useApi();
  const [searchParams] = useSearchParams();
  const rawQuery = searchParams.get('query')?.trim() ?? '';
  const pageParam = Number(searchParams.get('page'));
  const page = Number.isInteger(pageParam) && pageParam > 0 ? pageParam : 1;
  const [changed, setChanged] = useState(0);
  const onRunsChanged = useCallback(() => setChanged((n) => n + 1), []);
  const query = useMemo(() => parseRunsQuery(rawQuery), [rawQuery]);
  const workflow = workflowFile ? (workflowId ?? workflowFile.split('/').pop()) : query.workflow;

  const runs = useLoad(async () => {
    const r = await listRuns(api, owner, repo, { ...runsQueryParams(query), workflow, page, per_page: RUNS_PER_PAGE });
    const text = query.text.toLowerCase();
    const list = text ? r.workflow_runs.filter((run) => run.display_title.toLowerCase().includes(text) || run.name.toLowerCase().includes(text)) : r.workflow_runs;
    return { total: text ? list.length : r.total_count, runs: list.map((run) => toRunViewModel(run, owner, repo, { canWrite })) };
  }, [api, owner, repo, workflow, page, query, canWrite, reloadKey, changed]);

  if (runs.status === 'error' && !isNotServed(runs.error)) return <ErrorBox error={runs.error} />;
  const total = runs.data?.total ?? 0;
  const capped = Math.min(total, MAX_RESULTS);
  return (
    <WorkflowRunsPage
      owner={owner}
      repo={repo}
      onRunsChanged={onRunsChanged}
      resultsLabel={title === 'All workflows' ? 'Workflow runs' : `${title} runs`}
      workflowRuns={runs.data?.runs}
      totalCount={total}
      countIsCapped={total > MAX_RESULTS}
      totalPages={Math.ceil(capped / RUNS_PER_PAGE)}
      pageLimitReached={page * RUNS_PER_PAGE > MAX_RESULTS}
      loading={runs.status === 'loading'}
      selectedWorkflow={Boolean(workflowFile)}
      workflowRunActionsEnabled={canWrite}
    />
  );
}
