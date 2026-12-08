import { Component, type ErrorInfo, type ReactNode } from "react";
import { RotateCcw, TriangleAlert } from "lucide-react";

import { Button } from "@/components/ui/button";

interface Props {
  children: ReactNode;
}

interface State {
  error: Error | null;
}

export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("OFD Manager UI crashed:", error, info.componentStack);
  }

  render() {
    if (this.state.error) {
      return (
        <div className="grid h-dvh w-full place-items-center bg-background p-8 text-foreground">
          <div className="w-full max-w-md rounded-2xl border bg-card p-6 text-center shadow-xl">
            <TriangleAlert className="mx-auto mb-3 size-8 text-destructive" />
            <h1 className="text-base font-semibold">界面发生意外异常</h1>
            <p className="mt-2 break-words text-xs leading-5 text-muted-foreground">
              {this.state.error.message || "未知渲染错误"}
            </p>
            <Button
              size="sm"
              className="mt-5"
              onClick={() => this.setState({ error: null })}
            >
              <RotateCcw />
              恢复界面
            </Button>
          </div>
        </div>
      );
    }
    return this.props.children;
  }
}
