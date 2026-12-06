import { useEffect, useRef } from 'react';
import { Link, Route, Routes, useLocation, useNavigate } from 'react-router-dom';
import { ApiProvider, useApi } from './ApiContext';
import { ThemeToggle } from './theme';
import { SignIn } from '../views/SignIn';
import { Home } from '../views/Home';
import { RepoPage } from '../views/RepoPage';

export function App() {
  return (
    <ApiProvider>
      <a className="skip" href="#main" onClick={(e) => { e.preventDefault(); document.getElementById('main')?.focus(); }}>
        Skip to content
      </a>
      <header className="top">
        <Link className="brand" to="/">GitVault</Link>
        <TopNav />
      </header>
      <Main />
      <RateLimitFooter />
    </ApiProvider>
  );
}

function TopNav() {
  const { token, signOut } = useApi();
  const navigate = useNavigate();
  return (
    <nav id="topnav" aria-label="Session">
      <ThemeToggle />
      {token ? (
        <button type="button" className="quiet" onClick={() => { signOut(); void navigate('/signin'); }}>
          Sign out
        </button>
      ) : (
        <Link to="/signin">Sign in</Link>
      )}
    </nav>
  );
}

function Main() {
  const ref = useRef<HTMLElement>(null);
  const location = useLocation();
  // Move focus to the main region on navigation, as the old router did.
  useEffect(() => {
    ref.current?.focus({ preventScroll: true });
  }, [location.pathname]);
  return (
    <main id="main" tabIndex={-1} ref={ref}>
      <Routes>
        <Route path="/signin" element={<SignIn />} />
        <Route path="/repo/:id/:tab?" element={<RepoPage />} />
        <Route path="*" element={<Home />} />
      </Routes>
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
    <footer className="foot" aria-live="polite">
      <span id="ratelimit">{text}</span>
    </footer>
  );
}
