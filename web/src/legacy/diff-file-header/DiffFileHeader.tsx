/*
 * Reduced port of the legacy packages/diff-file-header/DiffFileHeader.tsx.
 * The legacy component (416 lines) wires Primer menus, copy buttons, file
 * viewed state, analytics and code-owner data from Rails payloads; none of that
 * has a backend here. Kept: the header structure, CSS module classes
 * (DiffFileHeader.module.css, imported unchanged), the collapse chevron, the
 * rename "old → new" path, and the LinesChangedCounterLabel addition/deletion
 * counters (imported unchanged). Rendered as a <summary> so the native
 * <details> element handles collapsing.
 */
import { Icon } from '../../components/Icon';
import type { FileChange } from '../../api';
import { LinesChangedCounterLabel } from './LinesChangedCounterLabel';
import styles from './DiffFileHeader.module.css';

export function DiffFileHeader({ file }: { file: FileChange }) {
  const path = file.previous_filename ? `${file.previous_filename} → ${file.filename}` : file.filename;
  return (
    <summary className={`${styles['diff-file-header']} diff-file-header`}>
      <Icon name="chevron-right" />
      <span className={`${styles['file-path-section']} file-path-section`}>
        <span className={`${styles['file-name']} file-name`}>{path}</span>
      </span>
      <span className="Label">{file.status}</span>
      <span className="diffstat diffstat-pair hide-on-mobile">
        <LinesChangedCounterLabel isAddition>+{file.additions}</LinesChangedCounterLabel>
        <LinesChangedCounterLabel isAddition={false}>−{file.deletions}</LinesChangedCounterLabel>
      </span>
    </summary>
  );
}
