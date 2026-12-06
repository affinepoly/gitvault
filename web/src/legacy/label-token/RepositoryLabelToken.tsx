// Legacy source: packages/label-token/RepositoryLabelToken.tsx. Changed: the
// sanitized `nameHTML` is not rendered (REST labels carry only `name`).
import {LabelToken, type LabelTokenProps} from './LabelToken'

/** The subset of a repository label needed to render a token. */
export interface RepositoryLabel {
  readonly name: string
  /** Hex color without the leading `#`, as stored on the label. */
  readonly color: string
  readonly archivedAt?: string | null
}

export interface RepositoryLabelTokenProps extends Omit<LabelTokenProps, 'text' | 'fillColor' | 'isArchived' | 'label'> {
  label: RepositoryLabel
}

export function isLabelArchived(label: Pick<RepositoryLabel, 'archivedAt'>): boolean {
  return label.archivedAt != null
}

export function labelAccessibleName(label: Pick<RepositoryLabel, 'name' | 'archivedAt'>): string {
  return isLabelArchived(label) ? `Archived ${label.name}` : label.name
}

/** Renders a repository label record as a token. */
export function RepositoryLabelToken({label, ...tokenProps}: RepositoryLabelTokenProps) {
  return (
    <LabelToken text={label.name} fillColor={`#${label.color}`} isArchived={isLabelArchived(label)} {...tokenProps} />
  )
}

RepositoryLabelToken.displayName = 'RepositoryLabelToken'
