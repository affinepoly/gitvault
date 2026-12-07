// Legacy source: packages/repository-projects/components/projects/ProjectRow.tsx.
// Changed: list-view imports point at the local port (src/legacy/list-view).
import { Label } from '@primer/react'
import { RelativeTime } from '../../components/RelativeTime'
import {memo} from 'react'

import {ListItem} from '../list-view/ListItem/ListItem'
import {ListItemDescription} from '../list-view/ListItem/Description'
import {ListItemMainContent} from '../list-view/ListItem/MainContent'
import {ListItemTitle} from '../list-view/ListItem/Title'
import {ProjectRowActionMenu} from './ProjectRowActionMenu'
import styles from './RepositoryProjects.module.css'
import type {Project} from './types'

interface ProjectRowProps {
  project: Project
  onCopyProject: (project: Project) => void
  onCopyAsTemplate: (project: Project) => void
  onUnlinkProject: (project: Project) => void
}

function ProjectRowComponent({project, onCopyProject, onCopyAsTemplate, onUnlinkProject}: ProjectRowProps) {
  const title = (
    <ListItemTitle value={project.title} href={project.url}>
      {!project.public && (
        <Label size="small" variant="secondary" className={styles.privateLabel}>
          Private
        </Label>
      )}
    </ListItemTitle>
  )

  // Render the kebab whenever the viewer has at least one actionable item.
  const hasMenuItem = project.viewerCanWrite || project.viewerCanCopy || project.viewerCanCopyAsTemplate

  return (
    <ListItem
      title={title}
      className={styles.projectRow}
      secondaryActions={
        hasMenuItem ? (
          <ProjectRowActionMenu
            project={project}
            onCopyProject={onCopyProject}
            onCopyAsTemplate={onCopyAsTemplate}
            onUnlinkProject={onUnlinkProject}
          />
        ) : undefined
      }
    >
      <ListItemMainContent>
        <ListItemDescription className={styles.listItemContent}>
          {project.shortDescription && <p className={styles.projectDescription}>{project.shortDescription}</p>}
          <div className={styles.projectMeta}>
            <span>
              #{project.number}
              {project.updatedAt && (
                <>
                  {' '}
                  updated <RelativeTime date={new Date(project.updatedAt)} />
                </>
              )}
            </span>
          </div>
        </ListItemDescription>
      </ListItemMainContent>
    </ListItem>
  )
}

export const ProjectRow = memo(ProjectRowComponent)
