// Legacy source: packages/actions-workflows/components/workflow-runs/WorkflowRunDeleteDialog.tsx.
// Changed: the extra warning was server HTML (`warningUrl`, rendered with UnsafeHTMLDiv); REST has no
// such endpoint and API HTML is never rendered here, so only the fixed confirmation text remains.
import {announce} from '../../../shims/aria-live'
import {Banner, Dialog} from '@primer/react'
import {useEffect, useRef} from 'react'

interface WorkflowRunDeleteDialogProps {
  deleteUrl: string
  warningUrl?: string
  deleting: boolean
  errorMessage?: string
  onCancel: () => void
  onConfirm: (deleteUrl: string) => void
}

export function WorkflowRunDeleteDialog({
  deleteUrl,
  deleting,
  errorMessage,
  onCancel,
  onConfirm,
}: WorkflowRunDeleteDialogProps) {
  const dialogRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (!errorMessage) return

    announce(errorMessage, {assertive: true})
    const animationFrame = requestAnimationFrame(() => {
      dialogRef.current
        ?.querySelector<HTMLButtonElement>('[data-component="Dialog.FooterButton"][data-variant="danger"]')
        ?.focus()
    })
    return () => cancelAnimationFrame(animationFrame)
  }, [errorMessage])

  return (
    <Dialog
      ref={dialogRef}
      title="Delete workflow run"
      role="alertdialog"
      footerButtons={[
        {
          content: 'Cancel',
          autoFocus: true,
          onClick: onCancel,
        },
        {
          content: 'Yes, delete this workflow run',
          buttonType: 'danger',
          loading: deleting,
          onClick: () => {
            if (!deleting) onConfirm(deleteUrl)
          },
        },
      ]}
      onClose={onCancel}
      width="large"
    >
      <p>Are you sure you want to permanently delete this workflow run? This action cannot be undone.</p>
      {errorMessage && <Banner title={errorMessage} variant="critical" flush />}
    </Dialog>
  )
}
