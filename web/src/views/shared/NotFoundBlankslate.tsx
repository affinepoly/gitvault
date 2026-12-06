/** Blankslate for an owner (user or organisation) that could not be loaded. */
import { PersonIcon } from '@primer/octicons-react';
import { Blankslate } from '@primer/react/experimental';

import { ApiError } from '../../api/client';
import { ErrorBox } from '../../components/common';

export function NotFoundBlankslate({ error, what }: { error: unknown; what: string }) {
  if (!(error instanceof ApiError) || error.status !== 404) return <ErrorBox error={error} />;
  return (
    <Blankslate spacious>
      <Blankslate.Visual>
        <PersonIcon size={24} />
      </Blankslate.Visual>
      <Blankslate.Heading>{what} was not found</Blankslate.Heading>
      <Blankslate.Description>No user or organization with this name exists, or this server does not serve account pages yet.</Blankslate.Description>
    </Blankslate>
  );
}
