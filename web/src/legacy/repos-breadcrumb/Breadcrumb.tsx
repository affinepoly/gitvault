/*
 * Imported from the legacy frontend: packages/repos-breadcrumb/Breadcrumb.tsx.
 * Changes: `@gitvault-ui/react-router` Link -> react-router-dom Link,
 * `@gitvault-ui/paths` -> ../../app/paths, `@gitvault-ui/screen-reader-heading`
 * -> local ScreenReaderHeading, Primer `Heading`/`Link` -> plain elements,
 * `Repository` -> {id, name}. Copy-path button dropped (needs the internal
 * copy-to-clipboard package). The CSS module rules were lost in the dump and
 * are re-written in Breadcrumb.module.css.
 */
import { useMemo } from 'react';
import { Link } from 'react-router-dom';
import { repositoryTreePath } from '../../app/paths';
import { ScreenReaderHeading } from '../shims/ScreenReaderHeading';
import styles from './Breadcrumb.module.css';

const separatorCharacter = '/';
type BreadcrumbSize = 'lg' | 'md';

interface BreadcrumbRepo {
  id: string;
  name: string;
}

interface BreadcrumbProps {
  id?: string;
  fileNameId?: string;
  commitish: string;
  path: string;
  repo: BreadcrumbRepo;
  isFolder: boolean;
  size?: BreadcrumbSize;
}

export function Breadcrumb({ id = 'breadcrumb', fileNameId, path, repo, commitish, isFolder, size = 'lg' }: BreadcrumbProps) {
  const { fileName, segments } = useMemo(() => getPathSegmentData(path), [path]);
  const isRoot = !path;
  const sizeClass = size === 'md' ? styles.md : styles.lg;

  return (
    <div className={`${styles.container} ${sizeClass}`}>
      <nav data-testid="breadcrumbs" aria-labelledby={`${id}-heading`} id={id} className={styles.nav}>
        <ScreenReaderHeading id={`${id}-heading`} as="h2" text="Breadcrumbs" />
        <ol className={styles.list}>
          <li className={styles.listItem}>
            <RepoLink repo={repo} commitish={commitish} />
          </li>
          {segments.map(({ directoryName, directoryPath }) => (
            <li className={styles.listItem} key={directoryPath}>
              <Separator size={size} />
              {directoryName ? <DirectoryLink path={directoryPath} directoryName={directoryName} repo={repo} commitish={commitish} /> : null}
            </li>
          ))}
        </ol>
      </nav>
      {fileName && (
        <div data-testid="breadcrumbs-filename" className={styles.filename} key={fileName}>
          <Separator size={size} />
          <FileName value={fileName} id={fileNameId} size={size} />
          {!isRoot && isFolder && <Separator size={size} />}
        </div>
      )}
    </div>
  );
}

function RepoLink({ repo, commitish }: { repo: BreadcrumbRepo; commitish: string }) {
  return (
    <Link className={styles.repoLink} to={repositoryTreePath({ repoId: repo.id, commitish })} data-testid="breadcrumbs-repo-link">
      {repo.name}
    </Link>
  );
}

interface DirectoryLinkProps {
  commitish: string;
  directoryName: string;
  path: string;
  repo: BreadcrumbRepo;
}

function DirectoryLink({ directoryName, path, repo, commitish }: DirectoryLinkProps) {
  return (
    <Link to={repositoryTreePath({ repoId: repo.id, commitish, path })} className={styles.directoryLink}>
      {directoryName}
    </Link>
  );
}

export function Separator({ size = 'lg' }: { size?: BreadcrumbSize }) {
  const sizeClass = size === 'md' ? styles.md : styles.lg;
  return (
    <span className={`${styles.separator} ${sizeClass}`} aria-hidden="true">
      /
    </span>
  );
}

function FileName({ value, id, size = 'lg' }: { value: string; id?: string; size?: BreadcrumbSize }) {
  const sizeClass = size === 'md' ? styles.md : styles.lg;
  return (
    <h1 tabIndex={-1} className={`${styles.filenameHeading} ${sizeClass}`} id={id} aria-current="page">
      {value}
    </h1>
  );
}

function getPathSegmentData(path: string) {
  const segments = path.split(separatorCharacter);
  const fileName = segments.pop() || '';
  return {
    fileName,
    segments: segments.map((segment, i) => ({
      directoryName: segment,
      directoryPath: segments.slice(0, i + 1).join(separatorCharacter),
    })),
  };
}
