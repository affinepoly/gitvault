// Legacy sources: packages/memex/src/client/components/top-bar/index.tsx (TopBar frame) and
// top-bar/memex-title.tsx (MemexTitle, ClosedLabel); CSS modules copied unchanged.
// Changed: project state comes from props; the title is plain text (legacy rendered sanitised `titleHtml`);
// read-only: the edit-name button, status update, presence avatars, Insights / Workflows buttons and the
// settings overflow menu are not ported (no project write, insights or workflow endpoints). `actions` lets the
// caller put buttons in the action area.
import {GlobeIcon, LockIcon, ProjectTemplateIcon} from '@primer/octicons-react'
import {Label} from '@primer/react'
import {clsx} from 'clsx'
import type {ReactNode} from 'react'

import styles from './index.module.css'
import titleStyles from './memex-title.module.css'

export interface MemexTitleProps {
  title: string
  shortDescription?: string | null
  isPublicProject: boolean
  isClosed: boolean
  isTemplate: boolean
}

const ClosedLabel = () => (
  <Label variant="done" className={titleStyles.Label}>
    Closed
  </Label>
)

export const MemexTitle = ({title, shortDescription, isPublicProject, isClosed, isTemplate}: MemexTitleProps) => {
  const visibility = isPublicProject ? 'Public' : 'Private'

  const projectIcon = () => {
    if (isPublicProject && isTemplate) {
      return <ProjectTemplateIcon className={titleStyles.Octicon} />
    }

    if (!isPublicProject) {
      return <LockIcon className={titleStyles.Octicon} aria-label="Private project" />
    }

    return <GlobeIcon className={titleStyles.Octicon} aria-label="Public project" />
  }

  return (
    <div>
      <div className={titleStyles.Box}>
        <div className={titleStyles.Box_1}>
          {isClosed ? <ClosedLabel /> : null}

          {projectIcon()}

          <h1 className={titleStyles.SanitizedHtml}>{title}</h1>
        </div>

        {isTemplate ? <Label variant="secondary"> {visibility} template </Label> : null}
      </div>
      {isTemplate && shortDescription && (
        <div>
          <div className="fgColor-muted">{shortDescription}</div>
        </div>
      )}
    </div>
  )
}

export function TopBar({children, actions, withBorder = false}: {children: ReactNode; actions?: ReactNode; withBorder?: boolean}) {
  return (
    <div role="navigation" aria-label="Project" className={clsx(styles.topBar, {[styles.topBarWithBorder!]: withBorder})}>
      {children}
      <div style={{flex: 1}} />
      <div className={styles.topBarActions}>{actions}</div>
    </div>
  )
}
