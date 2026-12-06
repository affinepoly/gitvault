import { useApi } from '../app/ApiContext';
import { Async, Sha, useAsync } from '../components/common';
import { useCurrentRepo } from '../repos/RepoContext';

export function RefsView() {
  const { loc: id } = useCurrentRepo();
  const { api } = useApi();
  const state = useAsync(() => api.refs(id), [api, id]);
  return (
    <div className="container-xl px-3 px-md-4 px-lg-5 py-4">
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
    </div>
  );
}
