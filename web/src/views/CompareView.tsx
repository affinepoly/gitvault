import { useNavigate, useParams } from 'react-router-dom';
import { useApi } from '../app/ApiContext';
import { comparePath, parseCompareSpec } from '../app/paths';
import { useCurrentRepo } from '../repos/RepoContext';
import { Async, CommitRow, useAsync } from '../components/common';
import { BranchSelect } from '../components/BranchSelect';
import { Icon } from '../components/Icon';
import { DiffFileHeader } from '../legacy/diff-file-header/DiffFileHeader';
import type { Comparison, ShortBranch } from '../api';

const diffClass = (line: string) => (line.startsWith('@@') ? 'hunk' : line.startsWith('+') ? 'a' : line.startsWith('-') ? 'd' : undefined);

export function CompareView() {
  const { loc: id, repo } = useCurrentRepo();
  const { api } = useApi();
  const navigate = useNavigate();
  const spec = parseCompareSpec(useParams()['*']);
  const base = spec.base || repo.default_branch;
  const head = spec.head || '';
  const state = useAsync<{ branches: ShortBranch[]; cmp: Comparison | null }>(async () => {
    const branches = await api.branches(id);
    return { branches, cmp: head ? await api.compare(id, base, head) : null };
  }, [api, id, base, head]);

  return (
    <div className="container-xl px-3 px-md-4 px-lg-5 py-4">
    <Async state={state}>
      {({ branches, cmp }) => (
        <>
          <h2 className="Heading">Comparing changes</h2>
          {cmp ? null : <p className="muted">Choose two branches to see what changed.</p>}
          <form
            className="toolbar"
            aria-label="Choose branches"
            onSubmit={(ev) => {
              ev.preventDefault();
              const f = new FormData(ev.currentTarget);
              void navigate(comparePath(id, String(f.get('base')), String(f.get('head'))));
            }}
          >
            <label htmlFor="cmp-base" className="muted">base:</label>
            <BranchSelect id="cmp-base" name="base" branches={branches} value={base} />
            <span className="muted" aria-hidden="true">←</span>
            <label htmlFor="cmp-head" className="muted">compare:</label>
            <BranchSelect id="cmp-head" name="head" branches={branches} value={head || (branches.find((b) => b.name !== base)?.name ?? base)} />
            <button type="submit" className="btn-primary">Compare</button>
          </form>
          {cmp ? <CompareResult cmp={cmp} base={base} head={head} /> : null}
        </>
      )}
    </Async>
    </div>
  );
}

function CompareResult({ cmp, base, head }: { cmp: Comparison; base: string; head: string }) {
  const files = cmp.files ?? [];
  const adds = files.reduce((n, f) => n + f.additions, 0);
  const dels = files.reduce((n, f) => n + f.deletions, 0);
  return (
    <>
      <div className="compare-summary" role="status">
        <Icon name="git-compare" />
        <span>
          <strong>{head}</strong> is {cmp.status}: {cmp.ahead_by} ahead and {cmp.behind_by} behind <strong>{base}</strong>.
        </span>
        <span className="muted">{cmp.total_commits} commits · {files.length} files changed</span>
        <span className="diffstat">
          <span className="plus">+{adds}</span> <span className="minus">−{dels}</span>
        </span>
      </div>
      <h2>Commits ({cmp.total_commits})</h2>
      <ul className="Box" role="list">
        {cmp.commits.length ? cmp.commits.map((c) => <CommitRow key={c.sha} commit={c} />) : <li className="Box-row muted">No commits.</li>}
      </ul>
      <h2>Files changed ({files.length})</h2>
      {files.map((f) => (
        <details key={`${f.previous_filename ?? ''}:${f.filename}`} className="diff-file" open={files.length <= 20}>
          <DiffFileHeader file={f} />
          {f.patch ? (
            <pre className="code diff" tabIndex={0} aria-label={`Diff of ${f.filename}`}>
              {f.patch.split('\n').map((l, i) => (
                <span key={i} className={diffClass(l)}>{l}</span>
              ))}
            </pre>
          ) : (
            <p className="blankslate">No textual diff.</p>
          )}
        </details>
      ))}
    </>
  );
}
