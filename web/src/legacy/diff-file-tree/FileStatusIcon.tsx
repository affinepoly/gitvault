// Imported from the legacy frontend: packages/diff-file-tree/FileStatusIcon.tsx (PatchStatus import made local).
import {FileSymlinkFileIcon, FileAddedIcon, FileDiffIcon, FileMovedIcon, FileRemovedIcon} from '@primer/octicons-react'

import type {PatchStatus} from '../diff-file-helpers/diff-file-helpers'

export function FileStatusIcon({status, isSymlink}: {status: PatchStatus; isSymlink?: boolean}): React.ReactElement {
  if (isSymlink) {
    return <FileSymlinkFileIcon size={16} className="fgColor-attention" />
  }

  switch (status) {
    case 'ADDED':
    case 'COPIED':
      return <FileAddedIcon size={16} className="fgColor-success" />
    case 'DELETED':
    case 'REMOVED':
      return <FileRemovedIcon size={16} className="fgColor-danger" />
    case 'RENAMED':
      return <FileMovedIcon size={16} className="fgColor-attention" />
    default:
      return <FileDiffIcon size={16} className="fgColor-muted" />
  }
}
