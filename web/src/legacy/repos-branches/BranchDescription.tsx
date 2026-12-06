// Ported from legacy packages/repos-branches/components/BranchDescription.tsx. Changed: the
// internal `CopyToClipboardIconButton` is replaced by a Primer `IconButton` that writes the name
// with `navigator.clipboard` and shows a check icon for a moment (same size and label).
import {IconButton, type TooltipProps} from '@primer/react'
import {CheckIcon, CopyIcon} from '@primer/octicons-react'
import {clsx} from 'clsx'
import {useEffect, useState} from 'react'

import type {Branch} from './types'
import BranchProtectionShield from './BranchProtectionShield'
import TruncatedBranchName from './TruncatedBranchName'

import styles from './BranchDescription.module.css'

interface BranchDescriptionProps extends Pick<
  Branch,
  'name' | 'path' | 'rulesetsPath' | 'protectedByBranchProtections'
> {
  className?: string
  isLarge?: boolean
}

export default function BranchDescription({className, isLarge = false, ...branch}: BranchDescriptionProps) {
  const direction: TooltipProps['direction'] = !isLarge && branch.name.length < 3 ? 'ne' : undefined
  return (
    <div className={clsx(className, styles.Container)}>
      <TruncatedBranchName {...branch} />
      <div className={styles.ActionGroup}>
        <CopyBranchNameButton textToCopy={branch.name} direction={direction} />
        <BranchProtectionShield {...branch} isLarge={isLarge} />
      </div>
    </div>
  )
}

function CopyBranchNameButton({textToCopy, direction}: {textToCopy: string; direction: TooltipProps['direction']}) {
  const [copied, setCopied] = useState(false)
  useEffect(() => {
    if (!copied) return
    const t = window.setTimeout(() => setCopied(false), 2000)
    return () => window.clearTimeout(t)
  }, [copied])
  return (
    <IconButton
      className="d-flex flex-justify-center"
      style={{width: BranchDescriptionHeight}}
      icon={copied ? CheckIcon : CopyIcon}
      variant="invisible"
      size="small"
      aria-label={copied ? 'Copied!' : 'Copy branch name to clipboard'}
      tooltipDirection={direction}
      onClick={() => {
        void navigator.clipboard?.writeText(textToCopy).then(() => setCopied(true))
      }}
    />
  )
}

const BranchDescriptionHeight = 32
