// Ported from /work/frontend/packages/platform-patterns/src/components/DismissAlertModal/DismissAlertModal.tsx.
// Changed: `announce` comes from the local aria-live shim.
import { Banner, FormControl, Radio, RadioGroup, Stack, Textarea } from '@primer/react';
import { Dialog } from '@primer/react/experimental';
import { useEffect, useState } from 'react';

import { announce } from '../../shims/aria-live';

export interface DismissalReason {
  value: string;
  label: string;
  caption?: string;
}

export interface DismissAlertModalProps {
  onClose: () => void;
  /**
   * Called when the user confirms the dismissal. The modal does NOT close itself —
   * the consumer is responsible for calling `onClose` (typically after the dismissal
   * request succeeds) so that pending/error states can render in place.
   */
  onDismiss: (reason: string, comment: string) => void;
  /** The dismissal reasons the user can choose from. At least one is expected. */
  dismissalReasons: DismissalReason[];
  requireComment?: boolean;
  title?: string;
  /** Visible, required label for the reason radio group. Use this for pluralized copy. */
  reasonLabel?: string;
  /** Optional help text shown below the reason label and associated with the radio group. */
  reasonDescription?: string;
  submitLabel?: string;
  /** Visible label for the comment field. */
  commentLabel?: string;
  /** Placeholder text for the comment field. */
  commentPlaceholder?: string;
  /** Renders a CounterLabel after the submit label for batch dismissals (shown when > 1). */
  submitTrailingCount?: number;
  isPending?: boolean;
  error?: Error | null;
  commentMaxLength?: number;
}

export function DismissAlertModal({
  onClose,
  onDismiss,
  dismissalReasons,
  requireComment = false,
  title = 'Dismiss alert',
  reasonLabel = 'Select a reason to dismiss this alert.',
  reasonDescription,
  submitLabel = 'Dismiss',
  commentLabel = 'Dismissal comment',
  commentPlaceholder = 'Add a comment about this dismissal',
  submitTrailingCount,
  isPending = false,
  error = null,
  commentMaxLength,
}: DismissAlertModalProps) {
  const [selectedReason, setSelectedReason] = useState('');
  const [comment, setComment] = useState('');

  const isDismissDisabled = isPending || !selectedReason || (requireComment && !comment.trim());

  const handleDismiss = () => {
    if (!isDismissDisabled) {
      onDismiss(selectedReason, comment);
    }
  };

  // Announce server-side dismissal errors to assistive tech (WCAG 4.1.3): the
  // error arrives asynchronously via prop and the Banner has no live-region role.
  useEffect(() => {
    if (error) {
      announce(error.message, { assertive: true });
    }
  }, [error]);

  const submitCount = submitTrailingCount !== undefined && submitTrailingCount > 1 ? submitTrailingCount : undefined;

  return (
    <Dialog
      onClose={onClose}
      title={title}
      width="large"
      footerButtons={[
        { buttonType: 'default', content: 'Cancel', onClick: onClose },
        {
          buttonType: 'primary',
          content: submitLabel,
          count: submitCount,
          onClick: handleDismiss,
          // Avoid native `disabled` while pending so a focused button isn't kicked to <body>; loading's aria-disabled covers it.
          disabled: isDismissDisabled && !isPending,
          loading: isPending,
          loadingAnnouncement: 'Submitting your request',
        },
      ]}
    >
      <Stack gap="spacious">
        {error && <Banner variant="critical" title="Error" hideTitle description={error.message} />}
        <RadioGroup name="dismiss-reason" onChange={(value) => setSelectedReason(value ?? '')} disabled={isPending} required>
          <RadioGroup.Label>{reasonLabel}</RadioGroup.Label>
          {reasonDescription && <RadioGroup.Caption>{reasonDescription}</RadioGroup.Caption>}
          {dismissalReasons.map((reason) => (
            <FormControl key={reason.value}>
              <Radio value={reason.value} />
              <FormControl.Label>{reason.label}</FormControl.Label>
              {reason.caption && <FormControl.Caption>{reason.caption}</FormControl.Caption>}
            </FormControl>
          ))}
        </RadioGroup>
        <FormControl required={requireComment} disabled={isPending}>
          <FormControl.Label className="mb-1">{commentLabel}</FormControl.Label>
          <Textarea block placeholder={commentPlaceholder} value={comment} onChange={(e) => setComment(e.target.value)} rows={3} maxLength={commentMaxLength} />
          {commentMaxLength !== undefined && <FormControl.Caption>Max {commentMaxLength} characters</FormControl.Caption>}
        </FormControl>
      </Stack>
    </Dialog>
  );
}
