/*
 * Ported from the legacy frontend: packages/repos-file-tree-view/components/ExpandFileTreeButton.tsx
 * (+ ExpandFileTreeButton.module.css, unchanged) with packages/expand-button/ExpandButton.tsx inlined.
 * Changed: no SSR branch (client only); the `code-view:toggle-tree` GlobalCommands binding is
 * dropped (we have no command registry).
 */
import { ArrowLeftIcon, SidebarCollapseIcon, SidebarExpandIcon } from '@primer/octicons-react';
import { Button, IconButton, type ButtonProps, type IconButtonProps, type TooltipProps } from '@primer/react';
import { clsx } from 'clsx';
import type React from 'react';

import styles from './ExpandFileTreeButton.module.css';

export interface ExpandFileTreeButtonProps extends Pick<ButtonProps, 'variant'> {
  expanded?: boolean;
  onToggleExpanded: () => void;
  className?: string;
  ariaControls: string;
  useFilesButtonBreakpoint?: boolean;
  getTooltipDirection?: (expanded?: boolean) => TooltipProps['direction'];
  ref?: React.Ref<HTMLButtonElement>;
}

export const ExpandFileTreeButton = ({
  ref,
  expanded,
  onToggleExpanded,
  className,
  ariaControls,
  useFilesButtonBreakpoint = true,
  variant,
  getTooltipDirection,
}: ExpandFileTreeButtonProps) => {
  const tooltipDirection = getTooltipDirection?.(expanded) ?? 'se';

  return (
    <>
      {useFilesButtonBreakpoint && !expanded && (
        <Button
          aria-label="Expand file tree"
          leadingVisual={ArrowLeftIcon}
          data-testid="expand-file-tree-button-mobile"
          ref={ref}
          onClick={onToggleExpanded}
          variant={variant ?? 'invisible'}
          className={styles.Button_1}
        >
          Files
        </Button>
      )}
      <ExpandButton
        className={clsx(className, 'position-relative', styles.expandButton, useFilesButtonBreakpoint && !expanded && styles.filesButtonBreakpoint)}
        expanded={expanded}
        alignment="left"
        ariaLabel={expanded ? 'Collapse file tree' : 'Expand file tree'}
        tooltipDirection={tooltipDirection}
        testid="file-tree-button"
        ariaControls={ariaControls}
        ref={ref}
        variant={variant}
        onToggleExpanded={onToggleExpanded}
      />
    </>
  );
};

ExpandFileTreeButton.displayName = 'ExpandFileTreeButton';

interface ExpandButtonProps extends Pick<ButtonProps, 'variant'> {
  expanded?: boolean;
  onToggleExpanded: React.MouseEventHandler<HTMLButtonElement>;
  testid: string;
  alignment: 'left' | 'right';
  ariaLabel: string;
  ariaControls: string;
  className?: string;
  size?: ButtonProps['size'];
  tooltipDirection?: IconButtonProps['tooltipDirection'];
  ref?: React.Ref<HTMLButtonElement>;
}

/** Legacy packages/expand-button/ExpandButton.tsx (unchanged apart from dropping `dataHotkey`). */
const ExpandButton = ({ ref, expanded, testid, ariaLabel, ariaControls, onToggleExpanded, alignment, className, size, tooltipDirection, variant }: ExpandButtonProps) => (
  <IconButton
    aria-label={ariaLabel}
    tooltipDirection={tooltipDirection}
    ref={ref}
    data-testid={expanded ? `collapse-${testid}` : `expand-${testid}`}
    aria-expanded={expanded}
    aria-controls={ariaControls}
    icon={expanded ? (alignment === 'left' ? SidebarExpandIcon : SidebarCollapseIcon) : alignment === 'left' ? SidebarCollapseIcon : SidebarExpandIcon}
    onClick={(e) => {
      onToggleExpanded(e);
    }}
    variant={variant ?? 'invisible'}
    size={size}
    className={clsx(className, 'fgColor-muted')}
  />
);
