/**
 * Repository card of the profile and organisation overviews (legacy
 * `pinned-item-list-item`; rules from `app/assets/stylesheets/bundles/profile/
 * pinned-items.scss` survived and are in RepoCard.module.css).
 */
import { RepoForkedIcon, RepoIcon, StarIcon } from '@primer/octicons-react';
import { Label } from '@primer/react';

import type { Repository } from '../../api/users';
import { LanguageCircle } from '../../legacy/repos-list/components/LanguageCircle';
import { forksListPath, repositoryPath, repoStargazersPath } from '../../legacy/shims/paths';
import { languageColor } from './languages';
import { repoTypeLabel } from './repository-item';
import styles from './RepoCard.module.css';

export function RepoCard({ repo: r, showOwner = false }: { repo: Repository; showOwner?: boolean }) {
  const loc = { owner: r.owner.login, repo: r.name };
  return (
    <li className={styles.item}>
      <div className={styles.content}>
        <div className={styles.header}>
          <RepoIcon className={styles.icon} />
          <a className={styles.name} href={repositoryPath(loc)}>
            {showOwner ? <span className={styles.owner}>{r.owner.login}/</span> : null}
            {r.name}
          </a>
          <Label variant="secondary" className={styles.label}>
            {repoTypeLabel(r)}
          </Label>
        </div>
        {r.fork ? <p className={styles.forkNote}>Forked repository</p> : null}
        <p className={styles.desc}>{r.description}</p>
        <p className={styles.metaRow}>
          {r.language ? (
            <span className={styles.meta}>
              <LanguageCircle color={languageColor(r.language)} />
              <span>{r.language}</span>
            </span>
          ) : null}
          {r.stargazers_count > 0 ? (
            <a className={`${styles.meta} ${styles.metaLink}`} href={repoStargazersPath(loc.owner, loc.repo)} aria-label={`${r.stargazers_count} stars`}>
              <StarIcon size={16} />
              {r.stargazers_count.toLocaleString()}
            </a>
          ) : null}
          {r.forks_count > 0 ? (
            <a className={`${styles.meta} ${styles.metaLink}`} href={forksListPath(loc)} aria-label={`${r.forks_count} forks`}>
              <RepoForkedIcon size={16} />
              {r.forks_count.toLocaleString()}
            </a>
          ) : null}
        </p>
      </div>
    </li>
  );
}

export function RepoCardGrid({ repos, showOwner }: { repos: Repository[]; showOwner?: boolean }) {
  return (
    <ol className={styles.grid}>
      {repos.map((r) => (
        <RepoCard key={r.id} repo={r} showOwner={showOwner} />
      ))}
    </ol>
  );
}
