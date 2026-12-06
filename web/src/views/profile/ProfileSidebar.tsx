/**
 * Legacy profile vcard (users/_vcard): large avatar, full name and login,
 * Follow / Edit profile button, bio, follower counts, details list and
 * organisation avatars. Follow writes (`PUT /user/following/{login}`) are not
 * wired: the button links to the sign-in-free followers tab instead.
 */
import { num } from '../../api/shape';
import { websiteUrl } from '../../components/safe-url';
import { LinkIcon, LocationIcon, MailIcon, OrganizationIcon, PeopleIcon } from '@primer/octicons-react';
import { Button } from '@primer/react';

import { userOrgs, type User } from '../../api/users';
import { useApi } from '../../app/ApiContext';
import { useAsync } from '../../components/common';
import { GitVaultAvatar } from '../../legacy/shims/avatar';
import { orgPath, userTabPath } from '../../legacy/shims/paths';
import styles from './ProfileSidebar.module.css';

export function ProfileSidebar({ user, isViewer }: { user: User; isViewer: boolean }) {
  const { api } = useApi();
  const orgs = useAsync(() => userOrgs(api, user.login), [api, user.login]);
  return (
    <aside className={styles.sidebar} aria-label="User profile">
      <div className={styles.vcardHeader}>
        <GitVaultAvatar src={user.avatar_url} size={296} className={styles.avatar} alt={`View ${user.login}'s full-sized avatar`} />
        <h1 className={styles.names}>
          {user.name ? <span className={styles.fullName}>{user.name}</span> : null}
          <span className={styles.username}>{user.login}</span>
        </h1>
      </div>

      {isViewer ? (
        <Button block className={styles.action} disabled>
          Edit profile
        </Button>
      ) : (
        <Button block className={styles.action} disabled>
          Follow
        </Button>
      )}

      {user.bio ? <div className={styles.bio}>{user.bio}</div> : null}

      <div className={styles.follow}>
        <PeopleIcon size={16} className={styles.followIcon} />
        <a className={styles.followLink} href={userTabPath({ login: user.login, tab: 'followers' })}>
          <span className={styles.count}>{num(user.followers).toLocaleString()}</span> {user.followers === 1 ? 'follower' : 'followers'}
        </a>
        <span aria-hidden="true"> · </span>
        <a className={styles.followLink} href={userTabPath({ login: user.login, tab: 'following' })}>
          <span className={styles.count}>{num(user.following).toLocaleString()}</span> following
        </a>
      </div>

      <ul className={styles.details}>
        {user.company ? (
          <li>
            <OrganizationIcon className={styles.detailIcon} />
            <span>{user.company}</span>
          </li>
        ) : null}
        {user.location ? (
          <li>
            <LocationIcon className={styles.detailIcon} />
            <span>{user.location}</span>
          </li>
        ) : null}
        {user.email ? (
          <li>
            <MailIcon className={styles.detailIcon} />
            <a href={`mailto:${user.email}`}>{user.email}</a>
          </li>
        ) : null}
        {user.blog ? (
          <li>
            <LinkIcon className={styles.detailIcon} />
            {websiteUrl(user.blog) ? (
              <a href={websiteUrl(user.blog) ?? undefined} rel="nofollow me noreferrer" target="_blank">
                {user.blog}
              </a>
            ) : (
              <span>{user.blog}</span>
            )}
          </li>
        ) : null}
      </ul>

      {orgs.status === 'ok' && orgs.data.length ? (
        <div className={styles.section}>
          <h2 className={styles.sectionTitle}>Organizations</h2>
          <div className={styles.orgs}>
            {orgs.data.map((o) => (
              <a key={o.id} href={orgPath({ org: o.login })} aria-label={o.login} title={o.login}>
                <GitVaultAvatar src={o.avatar_url} size={32} square alt={`@${o.login}`} />
              </a>
            ))}
          </div>
        </div>
      ) : null}
    </aside>
  );
}
