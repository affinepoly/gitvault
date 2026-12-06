import { Avatar } from '@primer/react';
import { useState } from 'react';
import { identiconDataUrl } from '../brand/identicon';

/**
 * Primer Avatar with a local fallback: the API's `avatar_url` host may not be served, so a failed
 * image (or none) shows the deterministic identicon for the login (src/brand/identicon.ts).
 * Never fetches third parties.
 */
export function UserAvatar({ login, src, size = 20, square = false }: { login?: string; src?: string; size?: number; square?: boolean }) {
  const [failed, setFailed] = useState(false);
  const url = src && !failed ? src : identiconDataUrl(login ?? '?');
  return <Avatar src={url} size={size} square={square} alt={login ? `@${login}` : ''} onError={() => setFailed(true)} />;
}
