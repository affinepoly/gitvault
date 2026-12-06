// Ported from legacy packages/growth-banner-partial/GrowthBannerPartial.tsx (and its CSS module).
// Changed: rendered as a React component by the settings views instead of a Rails React partial;
// GrowthBanner comes from the ported ../growth-banner.
import {TagIcon, RepoPushIcon} from '@primer/octicons-react'
import {GrowthBanner} from '../growth-banner/GrowthBanner'
import {TagProtectionDeprecationHeader} from './components/TagProtectionDeprecationHeader'
import styles from './GrowthBannerPartial.module.css'
import {BranchProtectionDeprecationBlankslate} from './components/BranchProtectionDeprecationBlankslate'
import {BranchProtectionDeprecationHeader} from './components/BranchProtectionDeprecationHeader'
import type {BannerType, RegisteredComponent, RegisteredComponentChildren} from './types'

const componentRegistry: Record<BannerType, RegisteredComponent> = {
  tag_protection_deprecation_header: {
    Children: props => <TagProtectionDeprecationHeader {...props} />,
    icon: TagIcon,
    title: 'Level up your tag protections with Repository Rules',
    variant: 'warning',
  },
  branch_protection_deprecation_blankslate: {
    Children: props => <BranchProtectionDeprecationBlankslate {...props} />,
    icon: RepoPushIcon,
    title: 'Classic branch protections have not been configured',
    variant: 'information',
  },
  branch_protection_deprecation_header: {
    Children: props => <BranchProtectionDeprecationHeader {...props} />,
    icon: RepoPushIcon,
    title: 'Level up your branch protections with Repository Rules',
    variant: 'information',
  },
}

interface GrowthBannerPartialProps {
  bannerType: BannerType
  childrenProps?: RegisteredComponentChildren
}

export function GrowthBannerPartial({bannerType, childrenProps}: GrowthBannerPartialProps) {
  const {Children, icon, title, variant} = componentRegistry[bannerType]

  return (
    <GrowthBanner
      icon={icon}
      showCloseButton={false}
      className={styles.banner}
      title={title}
      variant={variant}
      data-testid="growth-banner-partial"
    >
      <Children {...childrenProps} />
    </GrowthBanner>
  )
}
