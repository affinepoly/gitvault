// Legacy source: packages/label-token/LabelToken.tsx (color2k replaced by the local ./color helper; CSS custom properties cast to CSSProperties).
import {IssueLabelToken} from '@primer/react'
import type {IssueLabelTokenProps} from '@primer/react'
import {ArchiveIcon} from '@primer/octicons-react'
import {parseToRgba, parseToHsla, safeHexColor} from './color'
import type React from 'react'
import {useMemo} from 'react'
import {clsx} from 'clsx'

import styles from './LabelToken.module.css'

export interface LabelTokenProps extends IssueLabelTokenProps {
  /**
   * standardize href as a prop on all possible 'as' types, since otherwise we can't destructure it properly
   */
  href?: string

  /**
   * allows the font weight to be overriden by the parent component
   */
  fontWeight?: number

  /**
   * Override the default token interaction styles
   */
  interactive?: boolean

  /**
   * Renders the archived treatment: a leading archive icon. The icon carries an
   * accessible name so the state is not communicated by color alone.
   */
  isArchived?: boolean
}

const LabelToken = ({
  ref,
  fontWeight,
  interactive,
  isArchived,
  style,
  className,
  text,
  fillColor: rawFillColor = '#999',
  ...rest
}: LabelTokenProps) => {
  const fillColor = safeHexColor(rawFillColor)
  // Primer's IssueLabelToken sets color CSS custom properties via an internal
  // style prop, but spreads {...rest} after it. Any external style prop
  // (including an empty object) overrides those variables and the label
  // falls back to grey. We pre-compute the same CSS vars here and merge
  // them with consumer styles so colors are preserved.
  const mergedStyle = useMemo((): React.CSSProperties => {
    const [r, g, b] = parseToRgba(fillColor)
    const [h, s, l] = parseToHsla(fillColor)
    return {
      '--label-r': String(r),
      '--label-g': String(g),
      '--label-b': String(b),
      '--label-h': String(Math.round(h)),
      '--label-s': String(Math.round(s * 100)),
      '--label-l': String(Math.round(l * 100)),
      ...(fontWeight ? {fontWeight} : {}),
      ...(interactive ? {cursor: 'pointer'} : {}),
      ...style,
    } as React.CSSProperties
  }, [fillColor, fontWeight, interactive, style])

  const tokenText = useMemo(() => {
    if (!isArchived) return text
    return (
      <>
        <span className={styles.archivedIcon}>
          <ArchiveIcon size={12} className={styles.archivedIconGlyph} aria-label="Archived" />
        </span>
        {text}
      </>
    )
  }, [isArchived, text])

  return (
    <IssueLabelToken
      ref={ref}
      style={mergedStyle}
      fillColor={fillColor}
      text={tokenText}
      className={clsx(className, styles.IssueLabelToken)}
      {...rest}
    />
  )
}

LabelToken.displayName = 'IssueLabelToken'

export {LabelToken}
