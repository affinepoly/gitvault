// Legacy source: packages/gitvault-avatar/gitvaultAvatar.tsx (ported; `data:` URLs are left untouched).
import { Avatar, type AvatarProps, type ResponsiveValue } from '@primer/react';
import { useMemo } from 'react';

export interface GitVaultAvatarProps extends AvatarProps {
  /** Sets the width and height of the avatar. */
  size?: number | ResponsiveValue<number>;
  /** Sets the shape of the avatar to a square if true. If false, the avatar will be circular. */
  square?: boolean;
  /** URL of the avatar image. */
  src: string;
  /** Provide alt text when the Avatar is used without the user's name next to it. */
  alt?: string;
  /** Additional class name. */
  className?: string;
  ref?: React.Ref<HTMLImageElement>;
}

export function GitVaultAvatar({ ref, src, size = 20, ...otherProps }: GitVaultAvatarProps) {
  const avatarUrl = useMemo(() => {
    if (!src || src.startsWith('data:')) return src;
    try {
      const url = new URL(src, window.location.origin);
      // Double the size for high density screens, unless the URL already sets it.
      if (!url.searchParams.has('size') && !url.searchParams.has('s')) url.searchParams.set('size', String(Number(size) * 2));
      return url.toString();
    } catch {
      return src;
    }
  }, [src, size]);

  return <Avatar src={avatarUrl} size={size} data-testid="gitvault-avatar" {...otherProps} ref={ref} />;
}
