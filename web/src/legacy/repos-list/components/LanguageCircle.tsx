// Legacy source: packages/repos-list/components/LanguageCircle.tsx (internal imports rewritten to local paths).
import styles from './LanguageCircle.module.css'

export function LanguageCircle({color}: {color?: string}) {
  return (
    <span
      style={{backgroundColor: color || 'var(--bgColor-attention-emphasis)'}}
      className={styles.LanguageCircleIndicator}
    />
  )
}
