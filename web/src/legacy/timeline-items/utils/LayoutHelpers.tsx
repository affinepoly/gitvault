// Legacy source: packages/timeline-items/utils/LayoutHelpers.tsx (`issue_inline_avatars` off).
import styles from './LayoutHelpers.module.css'

export function wrapElement(
  wrappedElement: React.ReactNode,
  // In case of a timeline item, this is the avatar of an issue comment
  leadingElement?: React.ReactNode,
  key?: string,
) {
  return (
    <div
      className={`${styles.timelineElement} ${leadingElement ? '' : styles.nonLeadingElement}`}
      key={key}
      data-wrapper-timeline-id={key}
    >
      {leadingElement}
      {wrappedElement}
    </div>
  )
}
