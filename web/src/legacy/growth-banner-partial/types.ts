// Reconstructed in the port: legacy packages/growth-banner-partial/types.ts did not survive; these
// are the shapes GrowthBannerPartial.tsx and its components use.
import type {Icon} from '@primer/octicons-react'
import type {FC} from 'react'
import type {GrowthBannerProps} from '../growth-banner/GrowthBanner'

export type BannerType =
  | 'tag_protection_deprecation_header'
  | 'branch_protection_deprecation_blankslate'
  | 'branch_protection_deprecation_header'

export type RegisteredComponentChildren = {
  helpUrl?: string
  rulesetsPath?: string
  newBranchRulesetPath?: string
  newClassicBranchProtectionPath?: string
}

export type RegisteredComponent = {
  Children: FC<RegisteredComponentChildren>
  icon: Icon
  title: string
  variant: GrowthBannerProps['variant']
}
