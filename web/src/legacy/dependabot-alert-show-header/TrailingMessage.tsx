// Ported from /work/frontend/packages/dependabot-alert-show-header/TrailingMessage.tsx.
// Changed: the dismisser links to the in-app profile.
import { Label, Link } from '@primer/react';
import { RelativeTime } from '../../components/RelativeTime';
import { Link as RouterLink } from 'react-router-dom';

type AlertDismisser = {
  url: string;
  name: string;
  label: 'bot' | 'AI' | 'mannequin' | null;
};

export type TrailingMessageProps = {
  showDismissMetadata: boolean;
  alertDismisser: AlertDismisser | null;
  alertDismissedAt: string | null;
  showAutoDismissMetadata: boolean;
  alertLastStateChangeAt: string | null;
  showFixedMetadata: boolean;
  alertFixedAt: string | null;
};

export const TrailingMessage = ({ showDismissMetadata, alertDismisser, alertDismissedAt, showAutoDismissMetadata, alertLastStateChangeAt, showFixedMetadata, alertFixedAt }: TrailingMessageProps) => {
  if (showDismissMetadata) {
    return (
      <>
        {alertDismisser ? (
          <>
            <span>dismissed by</span>{' '}
            <Link as={RouterLink} className="text-bold" to={alertDismisser.url} inline muted>
              {alertDismisser.name}
            </Link>
            {alertDismisser.label && (
              <>
                {' '}
                <Label variant="secondary">{alertDismisser.label}</Label>
              </>
            )}
          </>
        ) : (
          'Dismissed'
        )}
        <SpacedRelativeTime date={alertDismissedAt} />
      </>
    );
  }

  if (showAutoDismissMetadata) {
    return (
      <>
        auto-dismissed by <span className="text-bold">dependabot</span> <Label variant="secondary">bot</Label>
        <SpacedRelativeTime date={alertLastStateChangeAt} />
      </>
    );
  }

  if (showFixedMetadata) {
    return (
      <>
        Fixed
        <SpacedRelativeTime date={alertFixedAt} />
      </>
    );
  }

  return null;
};

const SpacedRelativeTime = ({ date }: { date: string | null }) => {
  if (!date) return null;

  return (
    <>
      {' '}
      <RelativeTime date={new Date(date)} />
    </>
  );
};
