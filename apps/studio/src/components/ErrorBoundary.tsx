import { Button } from '@fanout/ui/components/button';
import { CircleAlert, RefreshCw } from 'lucide-react';
import { Component, type ErrorInfo, type ReactNode } from 'react';

type Props = { children: ReactNode; onReset?: () => void };
type State = { error: Error | null };

/** Keeps a rendering error in one screen from blanking the whole window. */
export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error('Fanout Studio: Fehler in der Ansicht', error, info.componentStack);
  }

  reset = () => {
    this.setState({ error: null });
    this.props.onReset?.();
  };

  render() {
    if (!this.state.error) return this.props.children;
    return (
      <div role="alert" className="grid min-w-0 flex-1 place-items-center p-6">
        <div className="flex max-w-md flex-col items-center gap-2 text-center">
          <CircleAlert aria-hidden="true" className="size-8 text-danger" />
          <p className="text-[15px] font-semibold">Diese Ansicht ist abgestürzt</p>
          <p className="text-xs break-words text-muted">{this.state.error.message}</p>
          <Button className="mt-2" onClick={this.reset}>
            <RefreshCw />
            Zur Bibliothek
          </Button>
        </div>
      </div>
    );
  }
}
