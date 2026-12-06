import { AlertIcon } from '@primer/octicons-react';
import { Blankslate } from '@primer/react/experimental';

export function NotFound() {
  return (
    <div className="container-lg px-3 py-6">
      <Blankslate border spacious>
        <Blankslate.Visual>
          <AlertIcon size="medium" />
        </Blankslate.Visual>
        <Blankslate.Heading>Page not found</Blankslate.Heading>
        <Blankslate.Description>There is no page at this address.</Blankslate.Description>
        <Blankslate.SecondaryAction href="#/">Go home</Blankslate.SecondaryAction>
      </Blankslate>
    </div>
  );
}
