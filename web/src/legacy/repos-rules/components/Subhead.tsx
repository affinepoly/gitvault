// Ported from legacy packages/repos-rules/components/Subhead.tsx (and its CSS module).
// Changed: the removed global `Subhead`, `Subhead-heading` and `Subhead-description` classes ->
// rules added to the copied module (values of @primer/css-legacy subhead.scss, with tokens).
import type {FC} from 'react'
import {BetaLabel} from '../shims/lifecycle-labels'
import {AlphaLabel} from '../shims/lifecycle-labels'
import {Label} from '@primer/react'
import {isFeatureEnabled} from '../../shims/feature-flags'
import styles from './Subhead.module.css'

type SubheadProps = {
  heading: string
  description?: string
  className?: string
  alphaOrBeta?: string
  renderAction?: () => React.ReactElement | null
  headingRef?: React.Ref<HTMLHeadingElement>
}

type SubheadLabelProps = {
  alphaOrBeta?: string
}

const SubheadLabel: FC<SubheadLabelProps> = ({alphaOrBeta}) => {
  const lifecycleLabelNameEnabled = isFeatureEnabled('lifecycle_label_name_updates')
  if (!alphaOrBeta) {
    return null
  }
  if (lifecycleLabelNameEnabled) {
    if (alphaOrBeta === 'beta') {
      return <BetaLabel className="mr-2" />
    }
    if (alphaOrBeta === 'alpha') {
      return <AlphaLabel className="mr-2" />
    }
  }
  return (
    <Label variant="success" className={styles.Label}>
      {alphaOrBeta === 'beta' ? 'Beta' : 'Alpha'}
    </Label>
  )
}

export const Subhead: FC<SubheadProps> = ({heading, description, className, alphaOrBeta, renderAction, headingRef}) => {
  const labelVisible = !!alphaOrBeta
  return (
    <div className={`${styles.Subhead} d-flex flex-justify-between flex-items-center ${className || ''}`}>
      <div className={'d-flex flex-items-center gap-2'}>
        <h1 ref={headingRef} tabIndex={-1} className={`${styles.SubheadHeading} f2`}>
          {heading}
        </h1>
        {labelVisible && <SubheadLabel alphaOrBeta={alphaOrBeta} />}
        {description ? <p className={`${styles.SubheadDescription} mb-2`}>{description}</p> : null}
      </div>

      {renderAction && renderAction()}
    </div>
  )
}
