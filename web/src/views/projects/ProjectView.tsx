/**
 * Project page under a repository (`#/{owner}/{repo}/projects/{n}[/views/{v}]`): the repository owner's
 * project `n`, laid out like the legacy memex app (packages/memex): top bar with the title, view tabs, then
 * the selected view as a table or a board (src/legacy/memex). Roadmap and list views fall back to the table.
 *
 * Data (crates/api/gitvault-api-projects, not mounted yet; mocked in dev): `GET {base}/{n}`, `/fields`,
 * `/views` (no server route; on 404 `defaultViews` synthesises a table and a Status board), and
 * `/views/{v}/items` (or `/items` for synthesised views) with every field's values. Moving a card to another
 * column PATCHes the item's group field.
 */
import { TableIcon } from '@primer/octicons-react';
import { Flash } from '@primer/react';
import { useCallback, useMemo, useState } from 'react';
import { useParams } from 'react-router-dom';

import { useApi } from '../../app/ApiContext';
import {
  boardGroupField,
  defaultViews,
  getProject,
  groupItemsByField,
  itemRepo,
  listFields,
  listItems,
  listViewItems,
  listViews,
  NO_VALUE_GROUP,
  projectsBase,
  updateItemField,
  visibleFieldsFor,
  type ProjectField,
  type ProjectItem,
  type ProjectV2,
  type ProjectView as View,
} from '../../api/projects';
import type { Client } from '../../api/client';
import { useAsync } from '../../components/common';
import { Board } from '../../legacy/memex/components/board/board';
import type { CardMoveTarget } from '../../legacy/memex/components/board/card/card';
import { Table } from '../../legacy/memex/components/table/table';
import { MemexTitle, TopBar } from '../../legacy/memex/components/top-bar/top-bar';
import { ViewNavigation } from '../../legacy/memex/components/view-navigation';
import { useCurrentRepo } from '../../repos/RepoContext';
import { TabAsync, isNotServed, NotAvailableYet } from '../repo-tabs/Unavailable';
import { projectPath } from './paths';
import styles from './ProjectView.module.css';

interface Loaded {
  base: string;
  project: ProjectV2;
  fields: ProjectField[];
  views: View[];
  /** False when the server has no view list and the views are synthesised (items come from `/items`). */
  savedViews: boolean;
}

async function loadProject(api: Client, base: string, number: number): Promise<Loaded> {
  const [project, fields, views] = await Promise.all([
    getProject(api, base, number),
    listFields(api, base, number),
    listViews(api, base, number).catch((e: unknown) => {
      if (isNotServed(e)) return null;
      throw e;
    }),
  ]);
  return { base, project, fields, views: views?.length ? views : defaultViews(fields), savedViews: !!views?.length };
}

export function ProjectView() {
  const { api } = useApi();
  const { loc, repo } = useCurrentRepo();
  const params = useParams<{ number: string; view?: string }>();
  const number = Number(params.number);
  const base = projectsBase(repo.owner.login, repo.owner.type);
  const state = useAsync(() => loadProject(api, base, number), [api, base, number]);

  if (!Number.isInteger(number) || number <= 0 || state.status !== 'ok')
    return (
      <div className="container-xl px-3 px-md-4 px-lg-5 py-4">
        {Number.isInteger(number) && number > 0 ? (
          <TabAsync state={state} what="This project" icon={TableIcon} label="Loading project…">
            {() => null}
          </TabAsync>
        ) : (
          <NotAvailableYet what="This project" icon={TableIcon} />
        )}
      </div>
    );

  return (
    <TabAsync state={state} what="Projects" icon={TableIcon} label="Loading project…">
      {(data) => <ProjectBody data={data} viewParam={params.view} loc={loc} />}
    </TabAsync>
  );
}

function ProjectBody({ data, viewParam, loc }: { data: Loaded; viewParam?: string; loc: { owner: string; repo: string } }) {
  const { api } = useApi();
  const { project, fields, views, base, savedViews } = data;
  const view = views.find((v) => String(v.number) === viewParam) ?? views[0] ?? null;
  const [reload, setReload] = useState(0);
  const [moveError, setMoveError] = useState<unknown>(null);
  const fieldIds = useMemo(() => fields.map((f) => f.id), [fields]);
  const items = useAsync(
    () => (view && savedViews ? listViewItems(api, base, project.number, view.number, fieldIds) : listItems(api, base, project.number, fieldIds)),
    [api, base, project.number, view?.number, savedViews, fieldIds, reload],
  );

  const visible = useMemo(() => visibleFieldsFor(view, fields), [view, fields]);
  const groupField = view?.layout === 'board' ? boardGroupField(fields, view) : undefined;

  const routeFor = useCallback((item: ProjectItem): string | null => {
    const r = itemRepo(item);
    const n = item.content?.number;
    if (!r || !n || item.content_type === 'DraftIssue') return null;
    return `/${encodeURIComponent(r.owner)}/${encodeURIComponent(r.name)}/${item.content_type === 'PullRequest' ? 'pull' : 'issues'}/${n}`;
  }, []);

  const onMove = useCallback(
    (item: ProjectItem, target: CardMoveTarget) => {
      if (!groupField) return;
      setMoveError(null);
      updateItemField(api, base, project.number, item.id, groupField.id, target.id === NO_VALUE_GROUP ? null : target.id).then(
        () => setReload((n) => n + 1),
        (e: unknown) => setMoveError(e),
      );
    },
    [api, base, project.number, groupField],
  );

  const viewId = `project-view-${view?.number ?? 0}`;
  return (
    <div className={styles.memexRoot}>
      <TopBar withBorder={false}>
        <MemexTitle
          title={project.title ?? 'Untitled project'}
          shortDescription={project.short_description}
          isPublicProject={project.public}
          isClosed={project.state === 'closed'}
          isTemplate={project.is_template}
        />
      </TopBar>
      <ViewNavigation views={views} selectedNumber={view?.number ?? 0} hrefFor={(v) => `#${projectPath(loc, project.number, v.number)}`} projectViewId={viewId} />
      {moveError ? (
        <Flash variant="danger" className="m-3">
          Could not move the item: {moveError instanceof Error ? moveError.message : String(moveError)}
        </Flash>
      ) : null}
      {view && view.layout !== 'table' && view.layout !== 'board' ? (
        <Flash className="mx-3 mt-3">The {view.layout} layout is shown as a table.</Flash>
      ) : null}
      <div className={styles.viewArea}>
        <TabAsync state={items} what="Project items" icon={TableIcon} label="Loading items…">
          {(rows) =>
            groupField ? (
              <div className={styles.boardArea}>
                <Board id={viewId} columns={groupItemsByField(rows, groupField)} visibleFields={visible} groupField={groupField} routeFor={routeFor} onMove={onMove} />
              </div>
            ) : (
              <Table id={viewId} items={rows} fields={visible} routeFor={routeFor} />
            )
          }
        </TabAsync>
      </div>
    </div>
  );
}
