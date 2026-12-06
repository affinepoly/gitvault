/**
 * Organisation teams list (legacy orgs/teams/index: a bordered table with
 * team name, description, visibility and member / repository counts; child
 * teams are indented under their parent). Team names link to the team page.
 */
import { LockIcon, PeopleIcon } from '@primer/octicons-react';
import { Label } from '@primer/react';
import { Blankslate } from '@primer/react/experimental';

import { Link } from 'react-router-dom';

import type { Team } from '../../api/orgs';
import { teamPath } from '../../legacy/shims/paths';
import styles from './TeamsList.module.css';

function ordered(teams: Team[]): { team: Team; depth: number }[] {
  const children = new Map<number | null, Team[]>();
  for (const t of teams) {
    const key = t.parent && teams.some((p) => p.id === t.parent?.id) ? t.parent.id : null;
    children.set(key, [...(children.get(key) ?? []), t]);
  }
  const out: { team: Team; depth: number }[] = [];
  const walk = (key: number | null, depth: number) => {
    for (const t of (children.get(key) ?? []).sort((a, b) => a.name.localeCompare(b.name))) {
      out.push({ team: t, depth });
      walk(t.id, depth + 1);
    }
  };
  walk(null, 0);
  return out;
}

export function TeamsList({ org, teams }: { org: string; teams: Team[] }) {
  if (teams.length === 0) {
    return (
      <Blankslate>
        <Blankslate.Visual>
          <PeopleIcon size={24} />
        </Blankslate.Visual>
        <Blankslate.Heading>No teams in {org}</Blankslate.Heading>
        <Blankslate.Description>Teams are groups of members that reflect your company or group&apos;s structure.</Blankslate.Description>
      </Blankslate>
    );
  }
  return (
    <div className={styles.box}>
      <div className={styles.header}>
        {teams.length} {teams.length === 1 ? 'team' : 'teams'} in the {org} organization
      </div>
      <ul className={styles.list}>
        {ordered(teams).map(({ team: t, depth }) => (
          <li key={t.id} className={styles.row} style={{ paddingLeft: `calc(var(--base-size-16) + ${depth} * var(--base-size-24))` }}>
            <div className={styles.main}>
              <Link to={teamPath({ org, slug: t.slug })} className={styles.name}>
                {t.name}
              </Link>
              {t.privacy === 'secret' ? (
                <Label variant="secondary" className={styles.label}>
                  <LockIcon size={12} /> Secret
                </Label>
              ) : null}
              {t.description ? <p className={styles.desc}>{t.description}</p> : null}
            </div>
            <div className={styles.counts}>
              {t.members_count != null ? <span>{t.members_count} members</span> : null}
              {t.repos_count != null ? <span>{t.repos_count} repositories</span> : null}
            </div>
          </li>
        ))}
      </ul>
    </div>
  );
}
