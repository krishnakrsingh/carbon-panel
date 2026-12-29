import React from 'react';

interface State {
  hasError: boolean;
  message: string;
}

export class ErrorBoundary extends React.Component<{ children: React.ReactNode; resetKey?: string }, State> {
  state: State = { hasError: false, message: '' };

  static getDerivedStateFromError(error: Error): State {
    return { hasError: true, message: error?.message || 'Unexpected UI error' };
  }

  componentDidUpdate(prevProps: { resetKey?: string }) {
    if (this.state.hasError && prevProps.resetKey !== this.props.resetKey) {
      this.setState({ hasError: false, message: '' });
    }
  }

  render() {
    if (this.state.hasError) {
      return (
        <div className="mx-auto my-12 max-w-md rounded-[10px] border border-[#fbd5d5] bg-[#fff5f5] p-6 text-center text-[#c50000]">
          <div className="text-[14px] font-semibold">This view crashed while rendering</div>
          <p className="mt-1.5 font-mono text-[11.5px] opacity-80">{this.state.message}</p>
          <button
            type="button"
            onClick={() => this.setState({ hasError: false, message: '' })}
            className="mt-4 rounded-[6px] border border-[#fbd5d5] bg-white px-3 py-1.5 text-[12px] font-medium text-[#171717] hover:bg-[#f2f2f2]"
          >
            Try again
          </button>
        </div>
      );
    }
    return this.props.children;
  }
}
