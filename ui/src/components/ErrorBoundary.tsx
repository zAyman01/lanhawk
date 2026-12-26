import { Component } from "react";
import { Button } from "./Button";
import { Notice } from "./Notice";

/** Keeps the rest of the window usable when one page fails to draw. */
export class ErrorBoundary extends Component<{ children: React.ReactNode }, { failed: boolean }> {
  override state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  override render() {
    if (!this.state.failed) return this.props.children;
    return (
      <Notice>
        <p role="alert">This page ran into a problem. Your recorded data is not affected.</p>
        <Button onClick={() => window.location.reload()}>Reload Lanhawk</Button>
      </Notice>
    );
  }
}
