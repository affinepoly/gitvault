import { useEffect, useRef, type ReactNode } from 'react';
import { useLocation, useNavigate, useRoutes } from 'react-router-dom';
import { BaseStyles } from '@primer/react';
import { ApiProvider, useApi } from './ApiContext';
import { AppThemeProvider } from './theme';
import { appRoutes } from './routes';
import { PageSuspense } from '../components/lazy';
import { ErrorBoundary } from '../components/ErrorBoundary';
import { ShellProvider } from '../shell/ShellContext';
import { GlobalNavBar } from '../shell/global-navigation/bar/GlobalNavBar';
import { hasDotSegment, isPlainClick, routablePath } from './navigation';
import { NotFound } from '../views/NotFound';

/** App frame: legacy global navigation bar, routed page, rate-limit footer. */
export function App() {
  return (
    <AppThemeProvider>
      <BaseStyles className="app-root">
        <ApiProvider>
          <ShellProvider>
            <AppErrorBoundary>
              <a className="skip-link" href="#main" onClick={(e) => { e.preventDefault(); document.getElementById('main')?.focus(); }}>
                Skip to content
              </a>
              <Header />
              <Main />
              <RateLimitFooter />
            </AppErrorBoundary>
          </ShellProvider>
        </ApiProvider>
      </BaseStyles>
    </AppThemeProvider>
  );
}

/** Last resort: a render error anywhere (header, menus, footer) shows a calm panel, not a white page. */
function AppErrorBoundary({ children }: { children: ReactNode }) {
  const { pathname } = useLocation();
  return (
    <ErrorBoundary scope="app" resetKey={pathname}>
      {children}
    </ErrorBoundary>
  );
}

function Header() {
  const { signedIn, user, signOut } = useApi();
  const owner = signedIn ? { login: user?.login, name: user?.name ?? null, avatarUrl: user?.avatar_url } : null;
  return <GlobalNavBar owner={owner} onSignOut={() => void signOut()} />;
}

function Main() {
  const ref = useRef<HTMLElement>(null);
  const location = useLocation();
  const element = useRoutes(appRoutes);
  useRoutedAnchors();
  // Move focus to the main region on navigation, as the old router did.
  useEffect(() => {
    ref.current?.focus({ preventScroll: true });
  }, [location.pathname]);
  return (
    <main id="main" tabIndex={-1} ref={ref} className="app-main">
      <ErrorBoundary resetKey={location.pathname}>
        <PageSuspense>{hasDotSegment(location.pathname) ? <NotFound /> : element}</PageSuspense>
      </ErrorBoundary>
    </main>
  );
}

/**
 * Plain anchors (`<a href="/dev/hello">`, Primer `Link href`, legacy components) navigate through
 * the router instead of reloading the page, as router `Link`s do.
 */
function useRoutedAnchors() {
  const navigate = useNavigate();
  useEffect(() => {
    const onClick = (e: MouseEvent) => {
      const a = e.target instanceof Element ? e.target.closest('a[href]') : null;
      if (!(a instanceof HTMLAnchorElement) || !isPlainClick(e, a)) return;
      const path = routablePath(a.getAttribute('href') ?? '', window.location);
      if (path === null) return;
      e.preventDefault();
      void navigate(path);
    };
    document.addEventListener('click', onClick);
    return () => document.removeEventListener('click', onClick);
  }, [navigate]);
}

function RateLimitFooter() {
  const { rateLimit: r } = useApi();
  let text = 'Rate limit: not reported yet';
  if (r) {
    const reset = r.reset ? new Date(r.reset * 1000).toLocaleTimeString() : 'unknown';
    text = `Rate limit${r.resource ? ` (${r.resource})` : ''}: ${r.remaining ?? '?'} of ${r.limit ?? '?'} remaining, ${r.used ?? '?'} used, resets ${reset}`;
  }
  return (
    <footer className="app-footer" aria-live="polite">
      <div className="container-xl px-3 px-md-4 px-lg-5">
        <span id="ratelimit">{text}</span>
      </div>
    </footer>
  );
}
