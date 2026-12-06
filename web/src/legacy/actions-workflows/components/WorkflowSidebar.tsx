// Legacy source: packages/actions-workflows/components/WorkflowSidebar.tsx (imports rewritten; `SoftNavOnlyLink` is the router `Link`; the search/sort feature flag is off, as in legacy by default).
import {memo, useCallback, useId, useMemo, useRef, type ComponentProps, type MouseEvent, type Ref} from 'react'
import {CollapsibleNavList} from '../../layout-primitives/CollapsibleNavList/CollapsibleNavList'
import {useCollapsibleSidebarContext} from '../../layout-primitives/CollapsibleSidebar/CollapsibleSidebar'
import {useSidebarPageLayoutActions} from '../../layout-primitives/SidebarPageLayout/SidebarPageLayout'
import {isFeatureEnabled} from '../../shims/feature-flags'
import {Link, useSearchParams} from '../../shims/react-router'
import {
  ChevronUpIcon,
  PinIcon,
  PinSlashIcon,
  SearchIcon,
  SortDescIcon,
  type Icon,
  HomeIcon,
  WorkflowIcon,
} from '@primer/octicons-react'
import {ActionList, ActionMenu, asSlot, Button, Heading, IconButton} from '@primer/react'
import type {Workflow} from '../views/models'
import {removeWorkflowRunsQueryAndPageSearchParams} from '../queries/workflow-runs/workflow-runs-query'
import {SidebarNavItem} from './SidebarNavItem'
import {WorkflowListControls} from './WorkflowListControls'
import {useWorkflowPinning} from '../hooks/use-workflow-pinning'
import type {WorkflowSidebarState} from '../hooks/use-workflow-sidebar-state'
import {workflowRouteHref, workflowRouteMatchesPath} from '../workflow-path'
import styles from './WorkflowSidebar.module.css'

export type WorkflowSidebarSelection = {type: 'all-workflows'} | {type: 'workflow'; filename: string}

interface WorkflowSidebarProps {
  state: WorkflowSidebarState
  pinnedWorkflowIds: number[]
  allowPinning: boolean
  owner: string
  repo: string
  selection: WorkflowSidebarSelection
  refreshWorkflows: () => void
}

export function WorkflowSidebar({
  state,
  pinnedWorkflowIds: initialPinnedIds,
  allowPinning,
  owner,
  repo,
  selection,
  refreshWorkflows,
}: WorkflowSidebarProps) {
  const {isExpanded, visualIsExpanded} = useCollapsibleSidebarContext()
  const searchAndSortEnabled = isFeatureEnabled('actions_workflow_sidebar_search_and_sort')
  const [searchParams] = useSearchParams()
  const search = removeWorkflowRunsQueryAndPageSearchParams(searchParams).toString()
  const qs = search ? `?${search}` : ''
  const allWorkflowsHref = `/${owner}/${repo}/actions${qs}`
  const allWorkflowsLinkId = useId()

  const {
    filteredAndSortedWorkflows,
    searchMode,
    onSearchModeChange,
    searchFilter,
    onFilterChange,
    sortMode,
    onSortModeChange,
    hasMore,
    loading,
    loadError,
    loadMore: loadMoreWorkflows,
  } = state
  const workflowFilterId = useId()
  const workflowFilterRef = useRef<HTMLInputElement>(null)
  const searchToggleRef = useRef<HTMLButtonElement>(null)

  const pinnedIds = useMemo(() => new Set(initialPinnedIds), [initialPinnedIds])

  const pinned = useMemo(
    () => filteredAndSortedWorkflows.filter(workflow => pinnedIds.has(workflow.id)),
    [filteredAndSortedWorkflows, pinnedIds],
  )
  const unpinned = useMemo(
    () => filteredAndSortedWorkflows.filter(workflow => !pinnedIds.has(workflow.id)),
    [filteredAndSortedWorkflows, pinnedIds],
  )
  const orderedWorkflows = useMemo(() => [...pinned, ...unpinned], [pinned, unpinned])
  const selectedWorkflowIsRendered =
    selection.type === 'workflow' &&
    orderedWorkflows.some(workflow => workflowRouteMatchesPath(selection.filename, workflow))

  const {pinWorkflow, unpinWorkflow} = useWorkflowPinning({owner, repo, refreshWorkflows})

  const handleLoadMore = useCallback(
    async (trigger: HTMLButtonElement) => {
      if (loading) return
      const shouldRestoreFinalPageFocus = document.activeElement === trigger
      const {loadedFinalPage} = await loadMoreWorkflows(trigger)
      if (loadedFinalPage && shouldRestoreFinalPageFocus && document.hasFocus() && document.activeElement === trigger) {
        const focusTarget =
          workflowFilterRef.current ?? searchToggleRef.current ?? document.getElementById(allWorkflowsLinkId)
        focusTarget?.focus()
      }
    },
    [allWorkflowsLinkId, loading, loadMoreWorkflows],
  )

  const workflowFilter =
    searchAndSortEnabled && searchMode ? (
      <WorkflowListControls filter={searchFilter} onFilterChange={onFilterChange} inputRef={workflowFilterRef} />
    ) : null
  const workflowHeadingActions = searchAndSortEnabled ? (
    <WorkflowHeadingActions
      searchIcon={searchMode ? ChevronUpIcon : SearchIcon}
      searchLabel={searchMode ? 'Close workflow search' : 'Search workflows'}
      searchExpanded={searchMode}
      searchControlsId={workflowFilterId}
      searchToggleRef={searchToggleRef}
      sortMode={sortMode}
      onSortModeChange={onSortModeChange}
      onSearchToggle={event => {
        if (searchMode) {
          const closeButton = event.currentTarget
          onSearchModeChange(false)
          requestAnimationFrame(() => {
            const searchButton = searchToggleRef.current ?? closeButton
            onFilterChange('', searchButton)
            searchButton.focus()
          })
        } else {
          onSearchModeChange(true)
          requestAnimationFrame(() => workflowFilterRef.current?.focus())
        }
      }}
    />
  ) : undefined
  const loadMoreLabel = loading ? 'Loading workflows…' : loadError ? 'Try loading workflows again' : 'Show more'

  return (
    <>
      <div className={visualIsExpanded ? 'mt-1 mb-2 pl-3' : 'sr-only'}>
        <Heading as="h2" variant="medium">
          Actions
        </Heading>
      </div>
      <CollapsibleNavList aria-label="Actions workflows">
        <SidebarNavItem
          id={allWorkflowsLinkId}
          label="All workflows"
          href={allWorkflowsHref}
          icon={HomeIcon}
          isCurrent={selection.type === 'all-workflows'}
          spaEnabled
        />

        <CollapsibleNavList.Group
          title="Workflows"
          icon={isExpanded ? undefined : WorkflowIcon}
          expandedHeading={searchAndSortEnabled}
          headingLevel="h3"
          popoverWidth="medium"
          trailingAction={workflowHeadingActions}
        >
          {workflowFilter ? (
            <li id={workflowFilterId} className="list-style-none">
              {workflowFilter}
            </li>
          ) : null}
          {selection.type === 'workflow' && !selectedWorkflowIsRendered && (
            <CollapsibleNavList.Item aria-current="page" className="d-none">
              {selection.filename}
            </CollapsibleNavList.Item>
          )}
          {orderedWorkflows.map(workflow => (
            <WorkflowNavItem
              key={workflow.id}
              workflow={workflow}
              owner={owner}
              repo={repo}
              queryString={qs}
              aria-current={
                selection.type === 'workflow' && workflowRouteMatchesPath(selection.filename, workflow)
                  ? 'page'
                  : undefined
              }
              isPinned={pinnedIds.has(workflow.id)}
              allowPinning={allowPinning}
              onPin={pinWorkflow}
              onUnpin={unpinWorkflow}
            />
          ))}
          {filteredAndSortedWorkflows.length === 0 && (
            <li className="color-fg-muted text-small px-3 py-2">
              {searchFilter ? 'No matching workflows' : 'No workflows found'}
            </li>
          )}
          {hasMore && (
            <li className="list-style-none px-2">
              <Button
                type="button"
                variant="invisible"
                size="small"
                block
                alignContent="start"
                aria-disabled={loading}
                onClick={event => {
                  event.stopPropagation()
                  void handleLoadMore(event.currentTarget)
                }}
              >
                <span className="color-fg-muted f6">{loadMoreLabel}</span>
              </Button>
            </li>
          )}
        </CollapsibleNavList.Group>
      </CollapsibleNavList>
    </>
  )
}

interface WorkflowHeadingActionsProps {
  searchIcon: Icon
  searchLabel: string
  searchExpanded: boolean
  searchControlsId: string
  searchToggleRef: Ref<HTMLButtonElement>
  sortMode: WorkflowSidebarState['sortMode']
  onSortModeChange: WorkflowSidebarState['onSortModeChange']
  onSearchToggle: (event: MouseEvent<HTMLButtonElement>) => void
}

const WorkflowHeadingActions = asSlot(function WorkflowHeadingActionsComponent({
  searchToggleRef,
  searchIcon,
  searchLabel,
  searchExpanded,
  searchControlsId,
  sortMode,
  onSortModeChange,
  onSearchToggle,
}: WorkflowHeadingActionsProps) {
  return (
    <span className="d-inline-flex flex-items-center">
      <ActionMenu>
        <ActionMenu.Anchor>
          <IconButton type="button" aria-label="Sort workflows" icon={SortDescIcon} variant="invisible" size="small" />
        </ActionMenu.Anchor>
        <ActionMenu.Overlay>
          <ActionList selectionVariant="single">
            <ActionList.Item
              selected={sortMode === 'name-ascending'}
              onSelect={() => onSortModeChange('name-ascending')}
            >
              Name (A–Z)
            </ActionList.Item>
            <ActionList.Item
              selected={sortMode === 'name-descending'}
              onSelect={() => onSortModeChange('name-descending')}
            >
              Name (Z–A)
            </ActionList.Item>
            <ActionList.Item
              selected={sortMode === 'last-run-descending'}
              onSelect={() => onSortModeChange('last-run-descending')}
            >
              Last run (Newest first)
            </ActionList.Item>
            <ActionList.Item
              selected={sortMode === 'last-run-ascending'}
              onSelect={() => onSortModeChange('last-run-ascending')}
            >
              Last run (Oldest first)
            </ActionList.Item>
          </ActionList>
        </ActionMenu.Overlay>
      </ActionMenu>
      <IconButton
        type="button"
        ref={searchToggleRef}
        aria-label={searchLabel}
        aria-expanded={searchExpanded}
        aria-controls={searchExpanded ? searchControlsId : undefined}
        icon={searchIcon}
        variant="invisible"
        size="small"
        onClick={onSearchToggle}
      />
    </span>
  )
}, ActionList.GroupHeading.TrailingAction)

interface WorkflowNavItemProps {
  workflow: Workflow
  owner: string
  repo: string
  queryString: string
  'aria-current'?: 'page'
  isPinned: boolean
  allowPinning: boolean
  onPin: (workflowId: number) => void
  onUnpin: (workflowId: number) => void
}

const WorkflowNavItem = memo(function WorkflowNavItemComponent({
  workflow,
  owner,
  repo,
  queryString,
  'aria-current': ariaCurrent,
  isPinned,
  allowPinning,
  onPin,
  onUnpin,
}: WorkflowNavItemProps) {
  const href = workflowRouteHref(owner, repo, workflow, queryString)
  const {closeDialog} = useSidebarPageLayoutActions()
  const isDisabled = workflow.state !== 'active'

  return (
    <CollapsibleNavList.Item
      as={Link}
      {...({to: href} as unknown as ComponentProps<typeof CollapsibleNavList.Item>)}
      aria-current={ariaCurrent}
      className={styles.navItem}
      onClick={event => {
        if ((event.target as HTMLElement).closest('button')) return
        closeDialog()
      }}
    >
      {workflow.name}
      {isDisabled && (
        <CollapsibleNavList.TrailingVisual>
          <span className="color-fg-muted text-small">Disabled</span>
        </CollapsibleNavList.TrailingVisual>
      )}
      {allowPinning && !isDisabled && (
        <CollapsibleNavList.TrailingAction
          as="button"
          icon={isPinned ? PinSlashIcon : PinIcon}
          label={isPinned ? `Unpin ${workflow.name}` : `Pin ${workflow.name}`}
          className={isPinned ? styles.pinnedIcon : styles.pinButton}
          onClick={event => {
            event.stopPropagation()
            if (isPinned) {
              onUnpin(workflow.id)
            } else {
              onPin(workflow.id)
            }
          }}
        />
      )}
    </CollapsibleNavList.Item>
  )
})
