// Reconstructed: packages/list-view/src/ListItem/LeadingBadge.tsx is missing from the dump (only its type is
// imported by Title.tsx). Modelled on packages/nested-list-view/src/NestedListItem/LeadingBadge.tsx without
// named colours.
import { Label, type LabelProps, Link } from '@primer/react';

export type ListItemLeadingBadgeProps = Pick<LabelProps, 'variant' | 'size'> & {
  /** Text shown as a visible Primer Label. */
  title: string;
  /** The link that will be opened when the badge is clicked. */
  href?: string;
  className?: string;
};

export function ListItemLeadingBadge({ title, href, className, ...props }: ListItemLeadingBadgeProps) {
  const label = (
    <Label className={className} {...props}>
      {title}
    </Label>
  );
  return href ? <Link href={href}>{label}</Link> : label;
}
