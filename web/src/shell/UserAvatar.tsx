import { Avatar } from '@primer/react';
import { useState } from 'react';

/**
 * Primer Avatar with a local fallback: the API's `avatar_url` host may not be served, so a failed
 * image (or none) shows a deterministic identicon built from the login. Never fetches third parties.
 */
export function UserAvatar({ login, src, size = 20, square = false }: { login?: string; src?: string; size?: number; square?: boolean }) {
  const [failed, setFailed] = useState(false);
  const url = src && !failed ? src : identicon(login ?? '?');
  return <Avatar src={url} size={size} square={square} alt={login ? `@${login}` : ''} onError={() => setFailed(true)} />;
}

/** 5x5 mirrored identicon as an SVG data URL. */
export function identicon(seed: string): string {
  let h = 2166136261;
  for (let i = 0; i < seed.length; i++) h = Math.imul(h ^ seed.charCodeAt(i), 16777619) >>> 0;
  const hue = h % 360;
  let cells = '';
  for (let y = 0; y < 5; y++) {
    for (let x = 0; x < 3; x++) {
      if ((h >> (y * 3 + x)) & 1) {
        cells += `<rect x="${x + 1}" y="${y + 1}" width="1" height="1"/>`;
        if (x < 2) cells += `<rect x="${5 - x}" y="${y + 1}" width="1" height="1"/>`;
      }
    }
  }
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 7 7" shape-rendering="crispEdges"><rect width="7" height="7" fill="#f0f0f0"/><g fill="hsl(${hue} 55% 55%)">${cells}</g></svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}
