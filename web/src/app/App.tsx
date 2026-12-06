import { useEffect, useRef } from 'react';
import { useLocation, useRoutes } from 'react-router-dom';
import { BaseStyles } from '@primer/react';
import { ApiProvider, useApi } from './ApiContext';
import { AppThemeProvider } from './theme';
import { appRoutes } from './routes';
import { PageSuspense } from '../components/lazy';
import { ShellProvider } from '../shell/ShellContext';
import { GlobalNavBar } from '../shell/global-navigation/bar/GlobalNavBar';

/** App frame: legacy global navigation bar, routed page, rate-limit footer. */
export function App() {
  return (
    <AppThemeProvider>
      <BaseStyles className="app-root">
        <ApiProvider>
          <ShellProvider>
            <a className="skip-link" href="#main" onClick={(e) => { e.preventDefault(); document.getElementById('main')?.focus(); }}>
              Skip to content
            </a>
            <Header />
            <Main />
            <RateLimitFooter />
          </ShellProvider>
        </ApiProvider>
      </BaseStyles>
    </AppThemeProvider>
  );
}

function Header() {
  const { token, user, signOut } = useApi();
  const owner = token ? { login: user?.login, name: user?.name ?? null, avatarUrl: user?.avatar_url } : null;
  return <GlobalNavBar owner={owner} onSignOut={signOut} />;
}

function Main() {
  const ref = useRef<HTMLElement>(null);
  const location = useLocation();
  const element = useRoutes(appRoutes);
  // Move focus to the main region on navigation, as the old router did.
  useEffect(() => {
    ref.current?.focus({ preventScroll: true });
  }, [location.pathname]);
  return (
    <main id="main" tabIndex={-1} ref={ref} className="app-main">
      <PageSuspense>{element}</PageSuspense>
    </main>
  );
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
