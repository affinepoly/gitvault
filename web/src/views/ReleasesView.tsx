import { useApi } from '../app/ApiContext';
import { Async, day, useAsync } from '../components/common';
import { Icon } from '../components/Icon';
import type { Release } from '../api';
import { useCurrentRepo } from '../repos/RepoContext';

/** Release list: the legacy SidebarReleases entry (tag icon, name, Latest label, date) expanded to cards. */
export function ReleasesView() {
  const { loc: id } = useCurrentRepo();
  const { api } = useApi();
  const state = useAsync(() => api.releases(id), [api, id]);
  return (
    <div className="container-xl px-3 px-md-4 px-lg-5 py-4">
    <Async state={state}>
      {(rels) => {
        if (!rels.length) {
          return (
            <>
              <h2 className="Heading">Releases</h2>
              <div className="Box blankslate">
                <Icon name="tag" />
                <p>There aren’t any releases here yet.</p>
              </div>
            </>
          );
        }
        // The newest published, non-draft, non-prerelease entry is labelled Latest.
        const latest = rels.find((r) => !r.draft && !r.prerelease);
        return (
          <>
            <h2 className="Heading">Releases</h2>
            {rels.map((r) => (
              <ReleaseEntry key={r.id} release={r} latest={r === latest} />
            ))}
          </>
        );
      }}
    </Async>
    </div>
  );
}

function ReleaseEntry({ release: r, latest }: { release: Release; latest: boolean }) {
  return (
    <section className="release" aria-label={r.name || r.tag_name}>
      <div className="release-side">
        <span className="row"><Icon name="history" />{r.published_at ? day(r.published_at) : `Created ${day(r.created_at)}`}</span>
        <span className="row mono"><Icon name="tag" />{r.tag_name}</span>
        <span className="row mono"><Icon name="git-commit" />{r.target_commitish}</span>
      </div>
      <div className="release-card">
        <h3 className="release-name">
          {r.name || r.tag_name}
          {latest ? <span className="Label Label--success">Latest</span> : null}
          {r.prerelease ? <span className="Label Label--attention">Pre-release</span> : null}
          {r.draft ? <span className="Label">Draft</span> : null}
        </h3>
        {r.body ? <pre className="release-body">{r.body}</pre> : <p className="muted">No release notes.</p>}
      </div>
    </section>
  );
}
