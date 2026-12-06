// Legacy source: packages/actions-workflows/routes/workflows-layout.tsx.
// Changed: only the presentational parts are kept (WorkflowsLayoutView, WorkflowPageHeader). The
// route container `WorkflowsLayout` (Rails route queries, banners, title manager) is replaced by
// src/views/actions/ActionsLayout.tsx, which loads the same data from REST.
import {FilteredListPageLayout} from '../../layout-primitives/FilteredListPageLayout/FilteredListPageLayout'
import {type ComponentProps, type ReactNode} from 'react'
import {ActionsPageHeader} from '../components/ActionsPageHeader'
import {WorkflowSidebar} from '../components/WorkflowSidebar'
import {WorkflowSidebarFooter} from '../components/WorkflowSidebarFooter'
import {useWorkflowDisable} from '../hooks/use-workflow-disable'
import type {WorkflowSidebarState} from '../hooks/use-workflow-sidebar-state'

export interface WorkflowsLayoutViewProps extends Omit<ComponentProps<typeof WorkflowSidebar>, 'state'> {
  header?: ReactNode
  title: string
  state: WorkflowSidebarState
  canCreateWorkflow: boolean
  showDeployments: boolean
  showAttestations: boolean
  showRunners: boolean
  showUsageMetrics: boolean
  children: ReactNode
  storageKey?: string
  initialExpanded?: boolean
  defaultExpanded?: boolean
  bannerProviderProps?: ComponentProps<typeof FilteredListPageLayout>['bannerProviderProps']
}

interface WorkflowPageHeaderProps extends ComponentProps<typeof ActionsPageHeader> {
  onWorkflowDisabled: () => void
}

export function WorkflowPageHeader({owner, repo, onWorkflowDisabled, ...props}: WorkflowPageHeaderProps) {
  const {disableWorkflow} = useWorkflowDisable({owner, repo, onDisabled: onWorkflowDisabled})
  return <ActionsPageHeader owner={owner} repo={repo} onDisableWorkflow={disableWorkflow} {...props} />
}

export function WorkflowsLayoutView({
  header,
  title,
  state,
  canCreateWorkflow,
  showDeployments,
  showAttestations,
  showRunners,
  showUsageMetrics,
  children,
  storageKey,
  initialExpanded,
  defaultExpanded,
  bannerProviderProps,
  ...sidebarProps
}: WorkflowsLayoutViewProps) {
  return (
    <FilteredListPageLayout
      storageKey={storageKey}
      initialExpanded={initialExpanded}
      defaultExpanded={defaultExpanded}
      fitViewport
      bannerProviderProps={bannerProviderProps}
    >
      <FilteredListPageLayout.Header>
        {header ?? (
          <FilteredListPageLayout.PageHeader>
            <FilteredListPageLayout.PageHeader.TitleArea>
              <FilteredListPageLayout.PageHeader.Title as="h1">{title}</FilteredListPageLayout.PageHeader.Title>
            </FilteredListPageLayout.PageHeader.TitleArea>
            {canCreateWorkflow ? (
              <FilteredListPageLayout.PageHeader.Actions>
                <FilteredListPageLayout.HeaderActions
                  actions={[
                    {
                      key: 'new-workflow',
                      label: 'New workflow',
                      primary: false,
                      href: `/${sidebarProps.owner}/${sidebarProps.repo}/actions/new`,
                    },
                  ]}
                />
              </FilteredListPageLayout.PageHeader.Actions>
            ) : null}
          </FilteredListPageLayout.PageHeader>
        )}
      </FilteredListPageLayout.Header>
      <FilteredListPageLayout.Sidebar
        aria-label="Actions"
        dialogTitle="Actions"
        scrollable
        expandedWidth="large"
        dialogWidth="large"
        footer={
          <WorkflowSidebarFooter
            owner={sidebarProps.owner}
            repo={sidebarProps.repo}
            showDeployments={showDeployments}
            showAttestations={showAttestations}
            showRunners={showRunners}
            showUsageMetrics={showUsageMetrics}
          />
        }
      >
        <WorkflowSidebar {...sidebarProps} state={state} />
      </FilteredListPageLayout.Sidebar>
      <FilteredListPageLayout.Content as="div">{children}</FilteredListPageLayout.Content>
    </FilteredListPageLayout>
  )
}

