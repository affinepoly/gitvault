// Legacy source: packages/blackbird-search/components/LanguageCircle.tsx (internal imports rewritten to local paths).
import styles from './LanguageCircle.module.css'

export default function LanguageCircle({color}: {color: string | undefined}) {
  return (
    <div className={styles.languageCircle} style={{backgroundColor: color || 'var(--bgColor-attention-emphasis)'}} />
  )
}
