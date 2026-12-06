// Legacy source: packages/blackbird-search/components/search-result/Result.tsx (internal imports rewritten to local paths).
import type {PropsWithChildren} from 'react'

import styles from './Result.module.css'

export default function Result({children}: PropsWithChildren) {
  return <div className={styles.Result}>{children}</div>
}
