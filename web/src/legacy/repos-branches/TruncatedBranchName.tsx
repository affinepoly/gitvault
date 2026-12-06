// Ported from legacy packages/repos-branches/components/TruncatedBranchName.tsx. Changed: the
// branch link is a react-router `Link` rendered through Primer `BranchName` (hash routes), and the
// screen size comes from the local screen-size hook.
import {BranchName, Truncate} from '@primer/react'
import {Link} from 'react-router-dom'

import {ScreenSize, useScreenSize} from './screen-size'
import type {Branch} from './types'
import useIsBranchProtected from './use-is-branch-protected'

interface TruncatedBranchNameProps extends Pick<
  Branch,
  'name' | 'path' | 'rulesetsPath' | 'protectedByBranchProtections'
> {}

const TRUNCATION_SIZE_MAP: Record<ScreenSize, number> = {
  [ScreenSize.small]: 200,
  [ScreenSize.medium]: 200,
  [ScreenSize.large]: 225,
  [ScreenSize.xlarge]: 250,
  [ScreenSize.xxlarge]: 460,
  [ScreenSize.xxxlarge]: 530,
  [ScreenSize.xxxxlarge]: 540,
}

const getMaxWidth = (screenSize: ScreenSize) => {
  return TRUNCATION_SIZE_MAP[screenSize] ?? TRUNCATION_SIZE_MAP[ScreenSize.small]
}

export default function TruncatedBranchName(branch: TruncatedBranchNameProps) {
  const {screenSize} = useScreenSize()
  const {isProtected} = useIsBranchProtected(branch)
  const modifier = isProtected ? -32 : 0

  return (
    <BranchName as={Link} to={branch.path}>
      <Truncate title={branch.name} maxWidth={getMaxWidth(screenSize) + modifier}>
        {branch.name}
      </Truncate>
    </BranchName>
  )
}
