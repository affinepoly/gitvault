// Legacy source: packages/list-view/src/ListItem/UnreadIndicator.tsx (internal imports rewritten to local paths).
import {testIdProps} from '../../shims/test-id-props'

import styles from './UnreadIndicator.module.css'

export const ListItemUnreadIndicator = () => {
  return (
    <div className={styles.container}>
      <span className="sr-only" {...testIdProps('list-view-item-unread-indicator')}>
        New activity.
      </span>
    </div>
  )
}
