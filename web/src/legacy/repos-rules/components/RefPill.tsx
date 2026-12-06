// Ported from legacy packages/repos-rules/components/RefPill.tsx (and its CSS module).
// Changed: `unqualifyRef`/`mapRefType` from @gitvault-ui/ref-utils are inlined.
import type {FC} from 'react'
import {BranchName, Label, Truncate} from '@primer/react'
import {GitBranchIcon, TagIcon} from '@primer/octicons-react'

// From legacy @gitvault-ui/ref-utils.
const unqualifyRef = (ref: string) => ref.replace(/^refs\/(heads|tags)\//, '')
const mapRefType = (ref: string) =>
  ref.startsWith('refs/tags/') ? 'tag' : ref.startsWith('refs/heads/') ? 'branch' : undefined
import styles from './RefPill.module.css'

const RefIcon: FC<{target: string}> = ({target}) => {
  const refType = mapRefType(target)
  if (refType === 'tag') {
    return <TagIcon className={styles.RefPillOcticon} />
  }
  if (refType === 'branch') {
    return <GitBranchIcon className={styles.RefPillOcticon} />
  }
  return null
}

type RefPillProps = {
  param: string
  displayAsLabel?: boolean
  showIcon?: boolean
  showQualifiedRef?: boolean
}

export const RefPill: FC<RefPillProps> = ({param, displayAsLabel = false, showIcon, showQualifiedRef}) => {
  if (displayAsLabel) {
    return <Label variant="secondary">{param}</Label>
  }
  if (showQualifiedRef) {
    return (
      <BranchName as="span">
        <Truncate title={param} className={styles.RefPillTruncate}>
          <span className={styles.RefPillText}>
            {showIcon ? <RefIcon target={param} /> : null}
            {param}
          </span>
        </Truncate>
      </BranchName>
    )
  }
  return (
    <BranchName as="span">
      <Truncate title={unqualifyRef(param) || ''} className={styles.RefPillTruncate}>
        <span className={styles.RefPillText}>
          {showIcon ? <RefIcon target={param} /> : null}
          {unqualifyRef(param)}
        </span>
      </Truncate>
    </BranchName>
  )
}
