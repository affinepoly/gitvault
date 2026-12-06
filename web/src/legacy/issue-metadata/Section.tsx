/*
 * Sidebar section shell. Legacy sources: packages/issue-metadata/components/Section.tsx,
 * SectionHeader.tsx, ReadonlySectionHeader.tsx and constants/labels.ts (`editFieldValueLabel`,
 * `errorUpdatingIssueField`). Unchanged apart from the inlined labels.
 */
import {AlertIcon, GearIcon} from '@primer/octicons-react'
import {Button, Heading, Tooltip, type ButtonProps} from '@primer/react'
import {clsx} from 'clsx'

import styles from './Section.module.css'
import headerStyles from './SectionHeader.module.css'

export type SectionProps = {
  children?: React.ReactNode
  emptyText?: string | React.ReactElement
  sectionHeader: React.ReactElement
  sectionFooter?: React.ReactElement
  hideDivider?: boolean
  id?: string
  className?: string
}

export function Section({children, emptyText, sectionHeader, sectionFooter, hideDivider, id, className}: SectionProps) {
  return (
    <div data-testid={id ?? 'sidebar-section'} className={clsx(styles.SectionContainer, hideDivider && styles.hideDivider, className)}>
      <div className={styles.headerContentWrapper}>
        {sectionHeader}
        {emptyText && (
          <>
            <span className={styles.emptyText}>{emptyText}</span>
            <div className={styles.hiddenChildrenContainer}>{children}</div>
          </>
        )}
      </div>
      {!emptyText && <div className={styles.childrenContainer}>{children}</div>}
      {sectionFooter}
    </div>
  )
}

export type SectionHeaderProps = {
  id?: string
  title: string
  buttonProps?: ButtonProps
  headingAs?: 'h1' | 'h2' | 'h3' | 'h4' | 'h5' | 'h6'
  readonly?: boolean
  errorPresent?: boolean
  ref?: React.Ref<HTMLButtonElement>
}

export const SectionHeader = ({ref, id, title, buttonProps, headingAs: Component = 'h3', readonly, errorPresent}: SectionHeaderProps) => {
  const content = (
    <div className={clsx(readonly ? headerStyles.containerReadonly : headerStyles.containerEditable)}>
      <Heading as={Component} id={id} className={clsx(headerStyles.SectionHeaderTitle, readonly ? headerStyles.headingReadonly : headerStyles.headingEditable)}>
        {title}
      </Heading>
      {!readonly && (
        <Button
          ref={ref}
          {...buttonProps}
          variant="invisible"
          size="small"
          trailingAction={() => (errorPresent ? <AlertIcon className="fgColor-danger" /> : <GearIcon />)}
          block
          className={headerStyles.editButton}
          aria-describedby={errorPresent ? `error-message-${id}` : undefined}
        >
          <span className={clsx('sr-only', headerStyles.screenReaderText)}>{`Edit ${title}`}</span>
          {errorPresent && (
            <span id={`error-message-${id}`} className="sr-only">
              Error updating issue field
            </span>
          )}
        </Button>
      )}
    </div>
  )
  return errorPresent && !readonly ? <Tooltip text="Error updating issue field">{content}</Tooltip> : content
}
SectionHeader.displayName = 'SectionHeader'

export function ReadonlySectionHeader({title}: {title: string}) {
  return <SectionHeader title={title} readonly />
}
