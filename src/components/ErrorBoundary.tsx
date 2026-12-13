import { Component, type ErrorInfo, type ReactNode } from "react";
import { api } from "../lib/tauri";

interface ErrorBoundaryState {
  hasError: boolean;
  errorMessage: string;
}

export class ErrorBoundary extends Component<
  { children: ReactNode },
  ErrorBoundaryState
> {
  state: ErrorBoundaryState = { hasError: false, errorMessage: "" };

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return {
      hasError: true,
      errorMessage: error?.message || String(error),
    };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("Yozora UI ErrorBoundary caught:", error, info);
    void api.logFrontendError(`${error?.message ?? error}\n${info?.componentStack ?? ""}`);
  }

  render() {
    if (this.state.hasError) {
      return (
        <div className="flex min-h-screen flex-col items-center justify-center bg-[#060811] p-6 text-center text-[#F8F9FC]">
          <div className="max-w-lg rounded-2xl border border-[#FF2E63]/40 bg-[#0D1222] p-6 shadow-2xl">
            <h2 className="font-display text-lg font-bold text-white">
              Ocorreu um erro inesperado na tela
            </h2>
            <p className="mt-2 break-words font-mono text-xs text-[#FCA5A5]">
              {this.state.errorMessage}
            </p>
            <button
              type="button"
              onClick={() => this.setState({ hasError: false, errorMessage: "" })}
              className="mt-4 cursor-pointer rounded-xl bg-[#FF2E63] px-5 py-2.5 font-display text-xs font-bold text-white hover:brightness-110"
            >
              Recuperar tela
            </button>
          </div>
        </div>
      );
    }
    return this.props.children;
  }
}
