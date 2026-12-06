// Ported from legacy packages/repos-rules/routes/OverviewPage.tsx (and its CSS module), repository
// scope. Changed: the route payload (`useRoutePayload<HomeRoutePayload>`) -> props filled by the
// calling view from REST; DismissibleFlashOrToast -> a dismissible Primer Flash.
// Dropped: the branch filter (BranchSelector + server `matchingRulesets`), the classic-protection
// conversion banner (ImportBranchProtectionDialog, feature-flagged), RuleConfigList (feature-flagged),
// the plan upsell flash, analytics and hpc attributes.
import {Fragment, useEffect, useRef} from 'react'
import type {ReactNode} from 'react'
import type {FlashMessage, Ruleset, SourceType} from '../../repos-rules-types/rules-types'
import {Blankslate} from '../components/Blankslate'
import {BorderBox} from '../components/BorderBox'
import {Subhead} from '../components/Subhead'
import {RulesetList} from '../components/RulesetList'
import {UpsellBanner} from '../components/UpsellBanner'
import {useRelativeNavigation} from '../hooks/use-relative-navigation'
import {NewRulesetButton} from '../components/NewRulesetButton'
import {capitalize} from '../helpers/string'
import {sortSourceTypes} from '../helpers/utils'
import {useRuleStrings} from '../hooks/use-rule-strings'
/* eslint-disable-next-line primer-react/no-deprecated-flash -- Existing Flash usage should be migrated to Banner. */
import {Flash, IconButton, Link} from '@primer/react'
import {XIcon} from '@primer/octicons-react'

import styles from './OverviewPage.module.css'

export type FlashAlert = {message: string; variant: 'default' | 'success' | 'warning' | 'danger'}

// Matches the canonical `Learn more: <url>` tail on the flash message so the URL
// can be rendered as an anchor while the rest of the message passes through the backtick tokenizer.
const TRAILING_LEARN_MORE_REGEX = /^([\s\S]*?)\s+Learn more:\s+(\S+)\s*$/
const BACKTICK_REGEX = /`([^`]+)`/g

function renderFlashMessage(message: string): ReactNode {
  const trailingMatch = message.match(TRAILING_LEARN_MORE_REGEX)
  // eslint-disable-next-line @typescript-eslint/no-non-null-assertion
  const messageBody = trailingMatch ? trailingMatch[1]! : message
  const learnMoreUrl = trailingMatch?.[2]

  const messageParts = messageBody.split(BACKTICK_REGEX).map((part, index) =>
    // The split result is positionally stable: even indexes are plain text,
    // odd indexes are the backtick-wrapped tokens. Index is a valid key here.
    // eslint-disable-next-line @eslint-react/no-array-index-key
    index % 2 === 1 ? <code key={index}>{part}</code> : part,
  )

  if (!learnMoreUrl) {
    return <>{messageParts}</>
  }

  return (
    <>
      {messageParts}{' '}
      <Link
        href={learnMoreUrl}
        aria-label="Learn more about pull_request_target restrictions"
      >
        Learn more
      </Link>
    </>
  )
}

export function OverviewPage({
  rulesets,
  readOnly,
  flashMessages = [],
  flashAlert,
  setFlashAlert,
}: {
  rulesets: Ruleset[]
  readOnly?: boolean
  flashMessages?: FlashMessage[]
  flashAlert: FlashAlert
  setFlashAlert: (flashAlert: FlashAlert) => void
}) {
  const sourceType: SourceType = 'repository'
  const {resolvePath} = useRelativeNavigation()
  const flashRef = useRef<HTMLDivElement | null>(null)
  const headingRef = useRef<HTMLHeadingElement | null>(null)

  const {heading, alphaOrBeta, headingText, rulesetOrPolicy, rulesetsOrPolicies} = useRuleStrings()

  useEffect(() => {
    flashRef.current?.focus()
  }, [flashAlert, flashRef])

  const rulesetsBySource = rulesets.reduce<Record<string, Ruleset[]>>((map, item) => {
    const key = item.source.type
    if (!map[key]) {
      map[key] = []
    }

    map[key].push(item)
    return map
  }, {})

  const inheritedSourceTypes = Object.keys(rulesetsBySource).sort(sortSourceTypes)

  const hasFilteredRulesets = rulesets.length > 0 && inheritedSourceTypes.length === 0

  return (
    <div className="position-relative">
      <Subhead
        heading={heading}
        alphaOrBeta={alphaOrBeta}
        headingRef={headingRef}
        renderAction={() => {
          return readOnly ? null : rulesets.length > 0 ? (
            <NewRulesetButton rulesetsUrl={resolvePath('./')} className={styles.NewRulesetButton} />
          ) : null
        }}
      />
      {flashAlert.message ? (
        <Flash ref={flashRef} tabIndex={-1} variant={flashAlert.variant} className="mb-3 d-flex flex-items-center">
          <span className="flex-1">{flashAlert.message}</span>
          <IconButton
            icon={XIcon}
            variant="invisible"
            size="small"
            aria-label="Dismiss"
            onClick={() => setFlashAlert({message: '', variant: 'default'})}
          />
        </Flash>
      ) : null}
      <div className="d-flex flex-column gap-3">
        {flashMessages.map(flashMessage =>
          flashMessage.message ? (
            <Flash key={flashMessage.message} variant="default">
              {renderFlashMessage(flashMessage.message)}
            </Flash>
          ) : null,
        )}
        {inheritedSourceTypes.length > 0 ? (
          inheritedSourceTypes.map(key => (
            <Fragment key={key}>
              <BorderBox
                name={`${capitalize(key)} ${rulesetsOrPolicies}`}
                showHeader={inheritedSourceTypes.length > 1 || !inheritedSourceTypes.includes(capitalize(sourceType))}
                renderCreateButton={() => {
                  // Don't show managed by if the source type is the same as the group's type
                  if (sourceType === key.toLowerCase()) {
                    return null
                  }

                  // eslint-disable-next-line @typescript-eslint/no-non-null-assertion
                  const ownedByName = rulesetsBySource[key]![0]!.source.name
                  return <div className="text-small color-fg-muted mt-1">Managed by {ownedByName}</div>
                }}
              >
                <RulesetList
                  // eslint-disable-next-line @typescript-eslint/no-non-null-assertion
                  rulesets={rulesetsBySource[key]!}
                  sourceType={sourceType}
                  readOnly={readOnly}
                />
              </BorderBox>
            </Fragment>
          ))
        ) : (
          <>
            {hasFilteredRulesets ? (
              <Blankslate heading={`No ${rulesetsOrPolicies} matched your search`}>
                {`Try expanding your search or creating a new ${rulesetOrPolicy}`}
              </Blankslate>
            ) : (
              <UpsellBanner headingText={headingText} withBorder={false} showNewRulesetButton={!readOnly} infoVariant="two" />
            )}
          </>
        )}
      </div>
    </div>
  )
}
