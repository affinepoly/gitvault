/**
 * Hooks::DestroyConfirmationComponent (/work/decoded/app/components/hooks/
 * destroy_confirmation_component.html.erb): "Delete webhook?", warning banner naming the URL,
 * "Yes, delete webhook".
 */
import { useApi } from '../../../app/ApiContext';
import { deleteHook, type Hook } from '../../../api/settings/hooks';
import { useCurrentRepo } from '../../../repos/RepoContext';
import { ConfirmDialog } from './ConfirmDialog';

export function DeleteHookDialog({ hook, onClose, onDeleted }: { hook: Hook; onClose: () => void; onDeleted: () => void }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  return (
    <ConfirmDialog
      title="Delete webhook?"
      banner={
        <>
          This action cannot be undone. Future events will no longer be delivered to this webhook <em>({hook.config.url})</em>.
        </>
      }
      confirmLabel="Yes, delete webhook"
      onConfirm={async () => {
        await deleteHook(api, loc, hook.id);
        onDeleted();
      }}
      onClose={onClose}
    />
  );
}
