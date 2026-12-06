import { useApi } from '../app/ApiContext';
import { Async, Sha, useAsync } from '../components/common';
import type { ViewProps } from './RepoPage';

export function RefsView({ id }: ViewProps) {
  const { api } = useApi();
  const state = useAsync(() => api.refs(id), [api, id]);
  return (
    <Async state={state}>
      {(refs) => (
        <>
          <h2 className="Heading">Refs ({refs.length})</h2>
          <table className="Box">
            <thead>
              <tr>
                <th scope="col">Ref</th>
                <th scope="col">Type</th>
                <th scope="col">Object</th>
              </tr>
            </thead>
            <tbody>
              {refs.map((r) => (
                <tr key={r.ref}>
                  <td className="mono">{r.ref}</td>
                  <td>{r.object.type}</td>
                  <td><Sha sha={r.object.sha} len={10} /></td>
                </tr>
              ))}
            </tbody>
          </table>
        </>
      )}
    </Async>
  );
}
