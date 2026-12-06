import { ToolsIcon } from '@primer/octicons-react';
import { Blankslate } from '@primer/react/experimental';
import { Link } from 'react-router-dom';
import { repoPath } from '../app/paths';
import { useCurrentRepo } from './RepoContext';

/** Page for repository tabs that have no implementation yet (rendered so the tab bar is complete). */
export function RepoPlaceholder() {
  const { loc } = useCurrentRepo();
  return (
    <div className="container-xl px-3 px-md-4 px-lg-5 py-5">
      <Blankslate border spacious>
        <Blankslate.Visual>
          <ToolsIcon size="medium" />
        </Blankslate.Visual>
        <Blankslate.Heading>Not available yet</Blankslate.Heading>
        <Blankslate.Description>This part of the repository is not served by this GitVault build yet.</Blankslate.Description>
        <Blankslate.SecondaryAction href={`#${repoPath(loc)}`}>Back to the code</Blankslate.SecondaryAction>
      </Blankslate>
      <p className="sr-only">
        <Link to={repoPath(loc)}>Back to the code</Link>
      </p>
    </div>
  );
}
