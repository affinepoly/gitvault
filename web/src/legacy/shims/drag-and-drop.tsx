/**
 * Local stand-in for the legacy `drag-and-drop` package. The ported lists are
 * not reorderable, so the drag trigger renders nothing.
 */
export const DragAndDrop = {
  DragTrigger(_props: { className?: string }) {
    return null;
  },
};
