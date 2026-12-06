/**
 * Security policy (`#/{owner}/{repo}/security/policy`), after
 * /work/decoded/app/components/repos/security/policy_component.html.erb: a
 * condensed Box with the policy path in the header and the rendered SECURITY.md,
 * or the "No security policy detected" blankslate with the legacy copy.
 * Data: the served contents endpoint at SECURITY.md, .github/SECURITY.md, docs/SECURITY.md.
 */
import { LawIcon } from '@primer/octicons-react';
import { Link } from '@primer/react';
import { Blankslate } from '@primer/react/experimental';
import { Link as RouterLink } from 'react-router-dom';

import { useApi } from '../../app/ApiContext';
import { securityPolicy } from '../../api/security';
import { Async, useAsync } from '../../components/common';
import { useCurrentRepo } from '../../repos/RepoContext';
import { blobPath } from './paths';
import { SecurityMarkdown } from './SecurityMarkdown';
import styles from './Security.module.css';

export function PolicyView() {
  const { api } = useApi();
  const { loc, repo } = useCurrentRepo();
  const state = useAsync(() => securityPolicy(api, loc.owner, loc.repo), [api, loc.owner, loc.repo]);

  return (
    <Async state={state} label="Loading security policy…">
      {(policy) =>
        policy ? (
          <div className={`${styles.Box} ${styles.Condensed}`}>
            <div className={`${styles.BoxHeader} d-flex flex-items-center`}>
              <h3 className={`${styles.BoxTitle} flex-auto`}>
                <Link as={RouterLink} to={blobPath(loc, repo.default_branch, policy.path)} muted>
                  {policy.path}
                </Link>
              </h3>
            </div>
            <div className={`${styles.BoxBody} p-4`}>
              <SecurityMarkdown source={policy.text} />
            </div>
          </div>
        ) : (
          <Blankslate border spacious>
            <Blankslate.Visual>
              <LawIcon size="medium" />
            </Blankslate.Visual>
            <Blankslate.Heading>No security policy detected</Blankslate.Heading>
            <Blankslate.Description>
              This project has not set up a <span className="text-mono">SECURITY.md</span> file yet.
            </Blankslate.Description>
          </Blankslate>
        )
      }
    </Async>
  );
}
