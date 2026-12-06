// Ported from legacy packages/repos-rules/components/UpsellBanner.tsx (and its CSS module): the
// empty-state banner of the ruleset list. Changed: plans do not exist here, so the upgrade text and
// FlashUpsellBanner are dropped (the CTA was never visible without an upsell payload) along with
// analytics; the global `branch-action-item-icon completeness-indicator` icon circle (app CSS that
// is not shipped) -> `styles.UpsellBannerIcon`, added to the copied module; `tmp-*` -> utilities.
import type {FC} from 'react'
import {Heading, Link} from '@primer/react'
import {GitBranchIcon} from '@primer/octicons-react'
import {NewRulesetButton} from '../components/NewRulesetButton'
import {useRelativeNavigation} from '../hooks/use-relative-navigation'
import styles from './UpsellBanner.module.css'
import {useRuleStrings} from '../hooks/use-rule-strings'
import {capitalize} from '../helpers/string'

export const UpsellBanner: FC<{
  headingText: string
  withBorder: boolean
  showNewRulesetButton: boolean
  infoVariant: 'one' | 'two'
}> = ({headingText, withBorder, showNewRulesetButton, infoVariant}) => {
  const borderProps = 'd-md-flex border rounded-2 color-border-default p-3 mb-3'
  const noBorderProps = 'd-flex'
  const {resolvePath} = useRelativeNavigation()

  return (
    <div className={withBorder ? borderProps : noBorderProps}>
      <div className="mr-3">
        <span className={styles.UpsellBannerIcon}>
          <GitBranchIcon />
        </span>
      </div>
      <div>
        <Heading as="h2" className={styles.UpsellBannerHeading}>
          {headingText}
        </Heading>
        <InfoVariants infoVariant={infoVariant} />
        {showNewRulesetButton && <NewRulesetButton rulesetsUrl={resolvePath('./')} />}
      </div>
    </div>
  )
}

function InfoVariants({infoVariant}: {infoVariant: 'one' | 'two'}) {
  const documentationHref = `https://docs.gitvault.com/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/about-rulesets`

  const {upsellInfoMessage, rulesetsOrPolicies} = useRuleStrings()
  const message = infoVariant === 'one' ? ` define ${upsellInfoMessage}` : `Define ${upsellInfoMessage} `

  return (
    <p className={'color-fg-muted'}>
      {infoVariant === 'one' ? (
        <>
          <Link href={documentationHref} inline>
            {capitalize(rulesetsOrPolicies)}
          </Link>
          {message}
        </>
      ) : (
        <>
          {message}
          <Link href={documentationHref} inline>
            Learn more about {rulesetsOrPolicies}.
          </Link>
        </>
      )}
    </p>
  )
}
