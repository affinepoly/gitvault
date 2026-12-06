// Legacy source: packages/blackbird-search/components/results/StarButton.tsx (internal imports rewritten to local paths).
import {Button, type ButtonProps} from '@primer/react'
import {useCallback, useState} from 'react'
import {StarFillIcon, StarIcon} from '@primer/octicons-react'
import {starRepo, unstarRepo} from '../../../../api/users'
import {useApi} from '../../../../app/ApiContext'

interface StarButtonProps extends Omit<ButtonProps, 'onClick' | 'leadingIcon' | 'children'> {
  path: string
  starred: boolean
  onToggleCallback?: (starred: boolean) => void
  signInPath?: string
}

export function StarButton({path, starred, onToggleCallback, signInPath, ...buttonProps}: StarButtonProps) {
  const [currentlyStarred, setCurrentlyStarred] = useState(starred)
  const {api} = useApi()

  const onToggle = useCallback(async () => {
    // Ported: `path` is the app repository path (`#/owner/repo`); the Rails star/unstar form
    // posts become `PUT` / `DELETE /user/starred/{owner}/{repo}`.
    const [owner = '', repo = ''] = path.replace(/^#?\//, '').split('/').map(decodeURIComponent)
    setCurrentlyStarred(!currentlyStarred)
    try {
      await (currentlyStarred ? unstarRepo(api, owner, repo) : starRepo(api, owner, repo))
    } catch {
      // Starring failed, so revert back to the previous state
      setCurrentlyStarred(currentlyStarred)
      return
    }
    onToggleCallback?.(!currentlyStarred)
  }, [api, currentlyStarred, onToggleCallback, path])

  return signInPath ? (
    <Button size="small" leadingVisual={StarIcon} {...buttonProps} as="a" href={signInPath}>
      {currentlyStarred ? 'Unstar' : 'Star'}
    </Button>
  ) : (
    <Button size="small" onClick={onToggle} leadingVisual={currentlyStarred ? StarFillIcon : StarIcon} {...buttonProps}>
      {currentlyStarred ? 'Unstar' : 'Star'}
    </Button>
  )
}
