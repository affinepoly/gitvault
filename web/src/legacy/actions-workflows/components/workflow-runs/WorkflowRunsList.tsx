// Legacy source: packages/actions-workflows/components/workflow-runs/WorkflowRunsList.tsx.
// Changed: imports rewritten; `queryKey` replaced by `onRunsChanged`; the actions illustration
// (assets/actions-icon-actions.svg, not in the dump) is replaced by the Octicon it depicts.
import {announce} from '../../../shims/aria-live'
import {PlayIcon} from '@primer/octicons-react'

import {ListView} from '../../../list-view/ListView/ListView'
import {ListItem} from '../../../list-view/ListItem/ListItem'
import {ListItemDescription} from '../../../list-view/ListItem/Description'
import {ListItemLeadingContent} from '../../../list-view/ListItem/LeadingContent'
import {ListItemLeadingVisual} from '../../../list-view/ListItem/LeadingVisual'
import {ListItemMainContent} from '../../../list-view/ListItem/MainContent'
import {ListItemMetadata} from '../../../list-view/ListItem/Metadata'
import {ListItemTitle} from '../../../list-view/ListItem/Title'
import {ListViewMetadata} from '../../../list-view/ListView/Metadata'
import type {WorkflowRun} from '../../workflow-runs-route'
import {Link as RouterLink} from '../../../shims/react-router'
import {Link, SkeletonBox, VisuallyHidden} from '@primer/react'
import {Blankslate} from '@primer/react/experimental'
import {useEffect, useRef, type ReactNode} from 'react'
import {WorkflowRunListItem} from './WorkflowRunListItem'
import styles from './WorkflowRunsList.module.css'

const SKELETON_ROW_COUNT = 10
interface WorkflowRunsListProps {
  workflowRuns: WorkflowRun[]
  accessibleName: string
  onRunsChanged: () => void
  allRunsPath: string
  selectedWorkflow: boolean
  query?: string
  totalCount: number
  countIsCapped: boolean
  pageLimitReached: boolean
  pageLimitHeadingId?: string
  loading?: boolean
  actionsEnabled?: boolean
}

export function WorkflowRunsList({
  workflowRuns,
  accessibleName,
  onRunsChanged,
  allRunsPath,
  selectedWorkflow,
  query,
  totalCount,
  countIsCapped,
  pageLimitReached,
  pageLimitHeadingId,
  loading = false,
  actionsEnabled = true,
}: WorkflowRunsListProps) {
  const isInitialRenderRef = useRef(true)
  const showLoadingState = loading && workflowRuns.length === 0
  const resultCount = `${totalCount}${countIsCapped ? '+' : ''}`
  const resultUnit = query?.trim() ? 'workflow run result' : 'workflow run'
  const resultCountLabel = `${resultCount} ${resultUnit}${totalCount === 1 ? '' : 's'}`

  useEffect(() => {
    if (isInitialRenderRef.current) {
      isInitialRenderRef.current = false
      // eslint-disable-next-line react-you-might-not-need-an-effect/no-event-handler -- Announce the initial rendered loading state.
      if (showLoadingState) {
        announce('Loading workflow runs')
      }
      return
    }

    if (loading) {
      announce('Loading workflow runs')
    } else if (pageLimitReached) {
      const pageLimitHeadingHasFocus =
        pageLimitHeadingId !== undefined && document.activeElement?.id === pageLimitHeadingId
      // eslint-disable-next-line react-you-might-not-need-an-effect/no-event-handler -- Announce page-limit transitions that do not receive focus.
      if (!pageLimitHeadingHasFocus) {
        announce('You have hit the limit of pages.')
      }
    } else if (workflowRuns.length === 0) {
      announce('No workflow runs found')
    } else {
      announce(workflowRuns.length === 1 ? '1 workflow run loaded' : `${workflowRuns.length} workflow runs loaded`)
    }
  }, [loading, pageLimitHeadingId, pageLimitReached, showLoadingState, workflowRuns.length])

  if (pageLimitReached) {
    return (
      <WorkflowRunsListEmptyState accessibleName={accessibleName}>
        <WorkflowRunsPageLimit headingId={pageLimitHeadingId} />
      </WorkflowRunsListEmptyState>
    )
  }

  return (
    <div className={styles.Container}>
      <ListView
        title={accessibleName}
        titleHeaderTag="h2"
        totalCount={totalCount}
        metadata={
          showLoadingState ? undefined : <ListViewMetadata className={styles.Metadata} title={resultCountLabel} />
        }
        itemsListClassName={styles.Items}
        emptyState={
          <WorkflowRunsEmptyState allRunsPath={allRunsPath} query={query} selectedWorkflow={selectedWorkflow} />
        }
      >
        {showLoadingState
          ? Array.from({length: SKELETON_ROW_COUNT}, (_, index) => <WorkflowRunSkeleton key={index} />)
          : workflowRuns.map(run => (
              <WorkflowRunListItem
                key={run.id.toString()}
                run={run}
                onRunsChanged={onRunsChanged}
                actionsEnabled={actionsEnabled}
              />
            ))}
      </ListView>
      {showLoadingState && <VisuallyHidden>Loading workflow runs</VisuallyHidden>}
    </div>
  )
}

/** Renders a workflow-runs recovery state inside the standard ListView surface. */
export function WorkflowRunsListEmptyState({accessibleName, children}: {accessibleName: string; children: ReactNode}) {
  return (
    <div className={styles.Container}>
      <ListView
        title={accessibleName}
        titleHeaderTag="h2"
        totalCount={0}
        emptyState={<div className={styles.EmptyState}>{children}</div>}
      />
    </div>
  )
}

function WorkflowRunSkeleton() {
  return (
    <ListItem
      inert
      aria-hidden="true"
      className={styles.SkeletonListItem}
      metadataContainerClassName={styles.SkeletonMetadataContainer}
      title={
        <ListItemTitle value={<SkeletonBox height="var(--text-body-size-large)" className={styles.SkeletonTitle} />} />
      }
      metadata={
        <>
          <ListItemMetadata className={styles.SkeletonMetadata}>
            <SkeletonBox height="var(--text-body-size-medium)" className={styles.SkeletonBranch} />
          </ListItemMetadata>
          <ListItemMetadata className={styles.SkeletonTimingMetadata}>
            <SkeletonBox height="var(--text-body-size-medium)" className={styles.SkeletonDate} />
            <SkeletonBox height="var(--text-body-size-medium)" className={styles.SkeletonDuration} />
          </ListItemMetadata>
        </>
      }
    >
      <ListItemLeadingContent>
        <ListItemLeadingVisual>
          <SkeletonBox width="16px" height="16px" className={styles.SkeletonIcon} />
        </ListItemLeadingVisual>
      </ListItemLeadingContent>
      <ListItemMainContent>
        <ListItemDescription className={styles.SkeletonDescription}>
          <SkeletonBox height="var(--text-body-size-medium)" className={styles.SkeletonWorkflowName} />
          <SkeletonBox height="var(--text-body-size-medium)" className={styles.SkeletonRunNumber} />
        </ListItemDescription>
      </ListItemMainContent>
    </ListItem>
  )
}

function WorkflowRunsEmptyState({
  allRunsPath,
  query,
  selectedWorkflow,
}: {
  allRunsPath: string
  query?: string
  selectedWorkflow: boolean
}) {
  if (query?.trim()) {
    return (
      <Blankslate className={styles.EmptyState}>
        <Blankslate.Visual>
          <PlayIcon size={48} className="color-fg-muted" />
        </Blankslate.Visual>
        <Blankslate.Heading as="h2">No results matched your search.</Blankslate.Heading>
        <Blankslate.Description>
          You could search{' '}
          <Link as={RouterLink} inline to={allRunsPath}>
            all workflow runs
          </Link>{' '}
          or try different filters.
        </Blankslate.Description>
      </Blankslate>
    )
  }

  return (
    <Blankslate className={styles.EmptyState}>
      <Blankslate.Visual>
        <PlayIcon size={48} className="color-fg-muted" />
      </Blankslate.Visual>
      <Blankslate.Heading as="h2">
        {selectedWorkflow ? 'This workflow has no runs yet.' : 'There are no workflow runs yet.'}
      </Blankslate.Heading>
    </Blankslate>
  )
}

function WorkflowRunsPageLimit({headingId}: {headingId?: string}) {
  return (
    <Blankslate>
      <Blankslate.Visual>
        <PlayIcon size={48} className="color-fg-muted" />
      </Blankslate.Visual>
      <Blankslate.Heading as="h2" id={headingId} tabIndex={-1}>
        You have hit the limit of pages.
      </Blankslate.Heading>
    </Blankslate>
  )
}
