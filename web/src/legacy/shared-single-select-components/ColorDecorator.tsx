// Legacy source: packages/shared-single-select-components/ColorDecorator.tsx (use-named-color import points at the local port).
import {clsx} from 'clsx'

import {type ColorName, useNamedColor} from '../use-named-color/use-named-color'
import styles from './ColorDecorator.module.css'

interface ColorDecoratorProps {
  color: ColorName
  className?: string
}

export const ColorDecorator = ({color, className}: ColorDecoratorProps) => {
  const {bg, accent} = useNamedColor(color)
  return (
    <div
      className={clsx(styles.ColorDecoratorMain, className)}
      style={{
        backgroundColor: bg,
        borderColor: accent,
      }}
    />
  )
}
