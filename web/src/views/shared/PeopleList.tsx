/**
 * People list (profile followers / following, organisation members), legacy
 * `follow-list` rows: 50px avatar, name in default colour, login muted.
 * Uses `ProfileReference` for the name/handle display.
 */
import { PeopleIcon } from '@primer/octicons-react';
import { Blankslate } from '@primer/react/experimental';

import type { SimpleUser } from '../../api/users';
import { ProfileReference } from '../../legacy/profile-reference/ProfileReference';
import { GitVaultAvatar } from '../../legacy/shims/avatar';
import { userPath } from '../../legacy/shims/paths';
import styles from './PeopleList.module.css';

export function PeopleList({ people, empty, trailing }: { people: SimpleUser[]; empty: string; trailing?: (u: SimpleUser) => React.ReactNode }) {
  if (people.length === 0) {
    return (
      <Blankslate>
        <Blankslate.Visual>
          <PeopleIcon size={24} />
        </Blankslate.Visual>
        <Blankslate.Heading>{empty}</Blankslate.Heading>
      </Blankslate>
    );
  }
  return (
    <ul className={styles.list}>
      {people.map((u) => (
        <li key={u.id} className={styles.row}>
          <a href={userPath({ login: u.login })} aria-hidden="true" tabIndex={-1}>
            <GitVaultAvatar src={u.avatar_url} size={48} square={u.type === 'Organization'} alt="" />
          </a>
          <div className={styles.text}>
            <a className={styles.name} href={userPath({ login: u.login })}>
              {u.name ? <span className={styles.fullName}>{u.name}</span> : null}
              <span className={u.name ? styles.login : styles.fullName}>
                <ProfileReference login={u.login} profileName={null} isAgent={u.type === 'Bot'} />
              </span>
            </a>
          </div>
          {trailing ? <div className={styles.trailing}>{trailing(u)}</div> : null}
        </li>
      ))}
    </ul>
  );
}
