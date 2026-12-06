// Ported from legacy packages/repos-branches/components/Layout.tsx. Changed: Primer `PageLayout`
// -> the repository page container used by the other repo pages (`container-xl px-3 px-md-4
// px-lg-5`), keeping the Header/Content order and the legacy CSS module; react-router `Link` for
// the tabs; `hpcAttrs` dropped; pagination numbers are passed in. `CreateBranchButton` ("New
// branch") is shown to users who can push, like legacy, and reloads the list after creating.
import {Heading, UnderlineNav} from '@primer/react'
import {Link} from 'react-router-dom'
import type {PropsWithChildren} from 'react'
import type {BranchPageType} from './types'
import {BRANCH_PAGES} from './constants'
import SearchInput from './SearchInput'
import BranchPagination from './BranchPagination'
import useBranchTabPath from './use-branch-tab-path'
import {useCurrentUserCanPush, useReloadBranches} from './App'
import {CreateBranchButton} from './CreateBranchButton'

import styles from './Layout.module.css'

export default function Layout({
  selectedPage,
  pagination,
  children,
}: PropsWithChildren<{
  selectedPage: BranchPageType
  pagination?: {currentPage: number; hasMore: boolean}
}>) {
  const currentUserCanPush = useCurrentUserCanPush()
  const getBranchTabPath = useBranchTabPath()
  const reloadBranches = useReloadBranches()

  return (
    <div className="container-xl px-3 px-md-4 px-lg-5 py-4">
      <div className="mb-3">
        <div className={styles.HeaderContainer}>
          <Heading as="h1" className={styles.Heading}>
            Branches
          </Heading>
          <div className={styles.HeaderActions}>
            {currentUserCanPush && (
              <CreateBranchButton onCreated={reloadBranches} />
            )}
          </div>
        </div>
      </div>
      <div>
        <div className={styles.ContentContainer}>
          <UnderlineNav aria-label="Branches">
            {BRANCH_PAGES.filter(({onlyShowForPushUsers}) => currentUserCanPush || !onlyShowForPushUsers).map(page => {
              const tabPath = getBranchTabPath(page.type) ?? ''
              return (
                <UnderlineNav.Item
                  key={page.type}
                  as={Link}
                  to={tabPath}
                  aria-current={page.type === selectedPage ? 'page' : undefined}
                >
                  {page.title}
                </UnderlineNav.Item>
              )
            })}
          </UnderlineNav>

          <SearchInput selectedPage={selectedPage} />

          <div>{children}</div>

          {selectedPage !== 'overview' && pagination ? <BranchPagination {...pagination} /> : null}
        </div>
      </div>
    </div>
  )
}
