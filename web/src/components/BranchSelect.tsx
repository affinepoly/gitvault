import type { ShortBranch } from '../api';
import { Icon } from './Icon';

/** Branch picker: a native select styled as the legacy ReposHeaderRefSelector button. */
export function BranchSelect({ id, name, branches, value, onPick }: { id: string; name: string; branches: ShortBranch[]; value: string; onPick?: (v: string) => void }) {
  const names = branches.map((b) => b.name);
  if (value && !names.includes(value)) names.unshift(value);
  return (
    <span className="select-wrap">
      <Icon name="git-branch" />
      <select id={id} name={name} defaultValue={value} key={value} onChange={onPick ? (e) => onPick(e.target.value) : undefined}>
        {names.map((n) => (
          <option key={n} value={n}>{n}</option>
        ))}
      </select>
    </span>
  );
}
