// Legacy source: packages/shared-single-select-components/SingleSelectToken.tsx.
// Changed: the option name is rendered as plain text (`name`), never as HTML (the legacy version sanitised
// `nameHtml` with DOMPurify); use-named-color import points at the local port.
import {Token, type TokenProps} from '@primer/react'
import {clsx} from 'clsx'
import type {MouseEventHandler} from 'react'

import {type ColorName, useNamedColor} from '../use-named-color/use-named-color'
import {testIdProps} from '../shims/test-id-props'
import styles from './SingleSelectToken.module.css'

export interface SingleSelectTokenOption {
  name: string
  color: ColorName
}

interface SingleSelectTokenProps extends Omit<TokenProps, 'text'> {
  option: SingleSelectTokenOption
  disabled?: boolean
}

export const SingleSelectToken = ({
  ref,
  option,
  onClick: externalOnClick,
  disabled,
  ...tokenProps
}: SingleSelectTokenProps & {ref?: React.Ref<HTMLElement>}) => {
  const onClick: MouseEventHandler<HTMLSpanElement | HTMLButtonElement | HTMLAnchorElement> = event => {
    if (event.target instanceof HTMLAnchorElement) event.stopPropagation()
    else externalOnClick?.(event)
  }

  const isInteractive = !!externalOnClick
  const color = useNamedColor(option.color)

  return (
    <Token
      className={clsx(styles.SingleSelectToken, {
        [styles.Interactive!]: isInteractive,
        [styles.NonInteractive!]: !isInteractive,
      })}
      style={{
        backgroundColor: color.bg,
        color: color.fg,
        borderColor: color.border,
        cursor: disabled ? 'not-allowed' : undefined,
      }}
      ref={ref}
      onClick={onClick}
      text={option.name}
      {...testIdProps('single-select-token')}
      {...tokenProps}
    />
  )
}
SingleSelectToken.displayName = 'SingleSelectToken'
