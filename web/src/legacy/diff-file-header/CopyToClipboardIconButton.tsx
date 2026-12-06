/*
 * Reduced port of the legacy packages/copy-to-clipboard/CopyToClipboardIconButton.tsx (with its
 * use-copy-to-clipboard hook folded in), kept next to DiffFileHeader, its only user here.
 * Kept: the props used by the header, the "Copied!" tooltip text and check icon for 2 seconds.
 * Changed: copying goes through src/components/copy.ts (clipboard API, execCommand fallback);
 * `Announce` from @primer/react/experimental replaced by a polite live region.
 */
import { CheckIcon, CopyIcon } from '@primer/octicons-react';
import { IconButton, Tooltip, type TooltipProps } from '@primer/react';
import { clsx } from 'clsx';
import { useId } from 'react';

import { useCopyToClipboard } from '../../components/copy';

export interface CopyToClipboardIconButtonProps {
  textToCopy: string;
  ariaLabel?: string;
  onCopy?: () => void;
  size?: 'small' | 'medium' | 'large';
  className?: string;
  tooltipProps?: { direction?: TooltipProps['direction'] };
}

export function CopyToClipboardIconButton({ textToCopy, ariaLabel, onCopy, size = 'medium', className, tooltipProps }: CopyToClipboardIconButtonProps) {
  const { copied, copy: copyToClipboard } = useCopyToClipboard(textToCopy);
  const tooltipId = useId();

  const label = ariaLabel ?? `Copy "${textToCopy}" to clipboard`;
  const copy = () => {
    void copyToClipboard().then((ok) => ok && onCopy?.());
  };

  return (
    <>
      <span className="sr-only" aria-live="polite">
        {copied ? 'Copied!' : ''}
      </span>
      <Tooltip text={copied ? 'Copied!' : label} type="label" id={tooltipId} aria-hidden direction={tooltipProps?.direction}>
        <IconButton
          size={size}
          variant="invisible"
          onClick={copy}
          icon={copied ? CheckIcon : CopyIcon}
          className={clsx(copied ? 'color-fg-success' : undefined, className)}
          aria-labelledby={tooltipId}
        />
      </Tooltip>
    </>
  );
}
