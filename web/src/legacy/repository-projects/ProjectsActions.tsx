// Legacy source: packages/repository-projects/components/projects/ProjectsActions.tsx.
// Changed: the issues sidebar layout (SidebarPageLayout trigger, `useRepoIssuesSidebarLayoutEnabled`)
// does not exist here, so the heading row always renders.
import {Heading} from '@primer/react'
import type {ReactNode} from 'react'

import styles from './RepositoryProjects.module.css'

interface ProjectsActionsProps {
  heading: string
  trailing?: ReactNode
}

export function ProjectsActions({heading, trailing}: ProjectsActionsProps) {
  return (
    <div className={styles.buttonGrp}>
      <div className={styles.titleGroup}>
        <Heading as="h1" className={styles.heading}>
          {heading}
        </Heading>
      </div>
      {trailing}
    </div>
  )
}
