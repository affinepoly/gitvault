import { useLocation } from 'react-router-dom';
import { loginPath } from './navigation';

/** Sign-in path that returns to the current page afterwards. */
export function useLoginPath(): string {
  const { pathname, search } = useLocation();
  return loginPath(`${pathname}${search}`);
}
