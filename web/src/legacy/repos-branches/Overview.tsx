// Ported from legacy packages/repos-branches/routes/Overview.tsx. Changed: the `OverviewPayload`
// is built by the caller from our REST data (see data.ts) instead of the route payload; the
// `ProtectThisBranchBanner` footer is dropped (it needs the dismissal endpoint and branch
// protection settings); react-router `Link`; local screen-size hook. Sections, titles, the
// "View more branches" footer and the CSS module are unchanged.
import {ChevronRightIcon} from '@primer/octicons-react'
import {Link} from 'react-router-dom'
import {Table} from '@primer/react/experimental'
import {clsx} from 'clsx'
import {useMemo} from 'react'
import type {ReactNode} from 'react'
import Layout from './Layout'
import BranchesTable from './BranchesTable'
import useBranchTabPath from './use-branch-tab-path'
import useDeferredMetadata from './use-deferred-metadata'
import type {Branch, BranchMetadata} from './types'
import {ScreenSize, useScreenSize} from './screen-size'

import styles from './Overview.module.css'

export interface OverviewPayload {
  branches: {
    default?: Branch
    yours: Branch[]
    active: Branch[]
  }
  hasMore: {
    yours: boolean
    active: boolean
  }
}

function BranchSection({
  id,
  title,
  viewMorePath,
  branches,
  deferredMetadata,
  showMergeQueueHeader,
  showFooter,
}: {
  id: string
  title: string
  viewMorePath?: string
  branches: Branch[]
  deferredMetadata?: Map<string, BranchMetadata>
  showMergeQueueHeader?: boolean
  showFooter?: boolean
}) {
  const {screenSize} = useScreenSize()
  const isLarge = screenSize >= ScreenSize.xxxlarge

  if (!branches.length) {
    return null
  }

  return (
    <div className={styles.SectionContainer}>
      <Table.Container className={clsx(showFooter && styles.TableContainerWithFooter)}>
        <Table.Title as="h2" id={id}>
          {title}
        </Table.Title>

        <BranchesTable
          labelId={id}
          branches={branches}
          deferredMetadata={deferredMetadata}
          showMergeQueueHeader={showMergeQueueHeader}
          isLarge={isLarge}
        />
      </Table.Container>
      {viewMorePath && showFooter ? (
        <FooterRow>
          <span>
            <Link to={viewMorePath}>
              View more branches <ChevronRightIcon />
            </Link>
          </span>
        </FooterRow>
      ) : null}
    </div>
  )
}

export function Overview({payload}: {payload: OverviewPayload}) {
  const getViewMorePath = useBranchTabPath()

  const branches = useMemo(() => {
    const allBranches = payload.branches.default ? [payload.branches.default] : []

    return allBranches
      .concat(payload.branches.yours)
      .concat(payload.branches.active)
      .map(branch => branch.name)
  }, [payload.branches.active, payload.branches.default, payload.branches.yours])

  const deferredMetadata = useDeferredMetadata(branches)

  return (
    <Layout selectedPage="overview">
      {payload.branches.default && (
        <BranchSection
          id="default"
          title="Default"
          branches={[payload.branches.default]}
          deferredMetadata={deferredMetadata}
          showMergeQueueHeader={payload.branches.default.mergeQueueEnabled}
        />
      )}
      <BranchSection
        id="yours"
        title="Your branches"
        branches={payload.branches.yours}
        deferredMetadata={deferredMetadata}
        viewMorePath={getViewMorePath('yours')}
        showFooter={payload.hasMore.yours}
      />
      <BranchSection
        id="Active"
        title="Active branches"
        branches={payload.branches.active}
        deferredMetadata={deferredMetadata}
        viewMorePath={getViewMorePath('active')}
        showFooter={payload.hasMore.active}
      />
    </Layout>
  )
}

function FooterRow({children}: {children: ReactNode}) {
  return <div className={styles.TableFooter}>{children}</div>
}
