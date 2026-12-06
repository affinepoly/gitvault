/**
 * Error boundary: an uncaught render error shows a calm error panel (legacy "something went
 * wrong" blankslate look) instead of unmounting the whole app into a white page. `resetKey`
 * (the route path) clears the error on navigation.
 */
import { AlertIcon } from '@primer/octicons-react';
import { Blankslate } from '@primer/react/experimental';
import { Component, type ErrorInfo, type ReactNode } from 'react';
import { caughtState, resetState, type BoundaryState } from './error-state';

interface Props {
  children: ReactNode;
  /** When it changes, the boundary renders its children again. */
  resetKey?: string;
  /** Where the panel sits: the page area, or the whole app (no navigation available). */
  scope?: 'page' | 'app';
}

type State = BoundaryState;

export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null, key: this.props.resetKey };

  static getDerivedStateFromError(error: unknown): Partial<State> {
    return caughtState(error);
  }

  static getDerivedStateFromProps(props: Props, state: State): Partial<State> | null {
    return resetState(props.resetKey, state);
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error('GitVault: render error', error, info.componentStack);
  }

  render() {
    const { error } = this.state;
    if (!error) return this.props.children;
    return <ErrorPanel error={error} scope={this.props.scope ?? 'page'} onRetry={() => this.setState({ error: null })} />;
  }
}

export function ErrorPanel({ error, scope, onRetry }: { error: Error; scope: 'page' | 'app'; onRetry: () => void }) {
  return (
    <div className="container-lg px-3 py-6" role="alert">
      <Blankslate border spacious>
        <Blankslate.Visual>
          <AlertIcon size="medium" />
        </Blankslate.Visual>
        <Blankslate.Heading>Something went wrong</Blankslate.Heading>
        <Blankslate.Description>
          {scope === 'app' ? 'GitVault could not show this page.' : 'This part of the page could not be shown.'} The error was:{' '}
          <code>{error.message || error.name}</code>
        </Blankslate.Description>
        <Blankslate.PrimaryAction onClick={onRetry}>Try again</Blankslate.PrimaryAction>
        <Blankslate.SecondaryAction href="/">Go to the dashboard</Blankslate.SecondaryAction>
      </Blankslate>
    </div>
  );
}
