// Legacy source: packages/gitvault-avatar/gitvaultAvatar.tsx. Changed: `ssrSafeLocation` is `window.location`,
// and the `size` query parameter is only added to http(s) URLs (not to `data:` avatars of the dev mock).
import {Avatar, type AvatarProps, type ResponsiveValue} from '@primer/react'
import {useMemo} from 'react'

export interface GitVaultAvatarProps extends AvatarProps {
  /** Sets the width and height of the avatar. */
  size?: number | ResponsiveValue<number>
  /** Sets the shape of the avatar to a square if true. If false, the avatar will be circular. */
  square?: boolean
  /** URL of the avatar image. */
  src: string
  /** Provide alt text when the Avatar is used without the user's name next to it. */
  alt?: string
  /** Additional class name. */
  className?: string
  ref?: React.Ref<HTMLImageElement>
}

export function GitVaultAvatar({ref, src, size = 20, ...otherProps}: GitVaultAvatarProps) {
  const avatarUrl = useMemo(() => {
    if (!src) return src
    let url: URL
    try {
      url = new URL(src, window.location.origin)
    } catch {
      // A malformed avatar URL from the server must not take the page down.
      return ''
    }
    // Only http(s) images and inline image data (identicons); never `javascript:` or other schemes.
    if (url.protocol === 'data:') return /^data:image\//i.test(src) ? src : ''
    if (url.protocol !== 'http:' && url.protocol !== 'https:') return ''
    // do not override size if it's already set as query parameter
    if (!url.searchParams.has('size') && !url.searchParams.has('s')) {
      // we double size for better rendering on high density pixel screens
      url.searchParams.set('size', String(Number(size) * 2))
    }
    return url.toString()
  }, [src, size])

  return <Avatar src={avatarUrl} size={size} data-testid="gitvault-avatar" {...otherProps} ref={ref} />
}
