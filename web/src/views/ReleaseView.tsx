/*
 * One release (`/{owner}/{repo}/releases/tag/{tag}`). Legacy rendered it on the server
 * (`releases/show`): the Releases / Tags header, a "Releases / {tag}" breadcrumb, then the same
 * release entry as on the list (date, tag and commit on the left, the card with title, labels
 * and notes). Data: `GET /releases/tags/{tag}`, and `GET /releases/latest` for the Latest label.
 */
import { TagIcon } from '@primer/octicons-react';
import { Breadcrumbs } from '@primer/react';
import { Blankslate } from '@primer/react/experimental';
import { useEffect } from 'react';
import { Link, useParams } from 'react-router-dom';

import { ApiError } from '../api';
import { useApi } from '../app/ApiContext';
import { releaseTagPath, releasesPath } from '../app/paths';
import { Async, useAsync } from '../components/common';
import { useCurrentRepo } from '../repos/RepoContext';
import { ReleaseEntry, ReleasesHead } from './ReleasesView';

export function ReleaseView() {
  const { loc } = useCurrentRepo();
  const { api } = useApi();
  const tag = useParams()['*'] ?? '';
  useEffect(() => {
    document.title = `Release ${tag} · ${loc.owner}/${loc.repo}`;
  }, [tag, loc]);
  const state = useAsync(async () => {
    try {
      const [release, latest] = await Promise.all([api.releaseByTag(loc, tag), api.latestRelease(loc).catch(() => null)]);
      return { release, latest: latest?.id === release.id };
    } catch (e) {
      if (e instanceof ApiError && e.status === 404) return null;
      throw e;
    }
  }, [api, loc, tag]);
  return (
    <div className="container-xl px-3 px-md-4 px-lg-5 py-4">
      <ReleasesHead loc={loc} />
      <Breadcrumbs className="mb-3">
        <Breadcrumbs.Item as={Link} to={releasesPath(loc)}>
          Releases
        </Breadcrumbs.Item>
        <Breadcrumbs.Item as={Link} to={releaseTagPath(loc, tag)} selected>
          {tag}
        </Breadcrumbs.Item>
      </Breadcrumbs>
      <Async state={state} label="Loading release…">
        {(data) =>
          data ? (
            <ReleaseEntry loc={loc} release={data.release} latest={data.latest} />
          ) : (
            <Blankslate border spacious>
              <Blankslate.Visual>
                <TagIcon size="medium" />
              </Blankslate.Visual>
              <Blankslate.Heading>There is no release for {tag}</Blankslate.Heading>
              <Blankslate.Description>The tag may exist without a published release.</Blankslate.Description>
              <Blankslate.SecondaryAction href={releasesPath(loc)}>All releases</Blankslate.SecondaryAction>
            </Blankslate>
          )
        }
      </Async>
    </div>
  );
}
