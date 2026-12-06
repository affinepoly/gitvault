/**
 * Local stand-in for the legacy `@gitvault-ui/react-router` wrapper: the
 * react-router-dom hooks, and a `Link` that also accepts the `#/...` hrefs
 * returned by `shims/paths.ts`.
 */
import { Link as RouterLink, type LinkProps } from 'react-router-dom';

export { useLocation, useNavigate, useParams, useSearchParams, type Location } from 'react-router-dom';

export function Link({ to, ...rest }: LinkProps) {
  const target = typeof to === 'string' && to.startsWith('#') ? to.slice(1) : to;
  return <RouterLink to={target} {...rest} />;
}
