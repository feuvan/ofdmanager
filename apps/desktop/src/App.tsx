import { useEffect, useRef, useState } from "react";
import {
  CheckCircle2,
  CircleAlert,
  Copy,
  ExternalLink,
  FileDown,
  FolderOpen,
  Layers,
  LoaderCircle,
  Square,
  X,
} from "lucide-react";

import { BatchQueueModal } from "@/components/viewer/batch-queue-modal";
import { DocumentHeader } from "@/components/viewer/document-header";
import { DocumentInspector } from "@/components/viewer/document-inspector";
import { DocumentSidebar } from "@/components/viewer/document-sidebar";
import { DocumentTabs } from "@/components/viewer/document-tabs";
import { DocumentViewport } from "@/components/viewer/document-viewport";
import { EmptyState } from "@/components/viewer/empty-state";
import { ExportDialog } from "@/components/viewer/export-dialog";
import { SearchBar } from "@/components/viewer/search-bar";
import { StatusBar } from "@/components/viewer/status-bar";
import { TrustStoreModal } from "@/components/viewer/trust-store-modal";
import { ViewerToolbar } from "@/components/viewer/viewer-toolbar";
import { Button } from "@/components/ui/button";
import {
  isTauriRuntime,
  listenForBatchItemUpdated,
  listenForExportProgress,
  listenForFileDrop,
  listenForMenuAction,
  listenForOpenDocumentRequest,
  listenForTrustStoreSynced,
  openExportedFile,
  revealExportedFile,
} from "@/lib/tauri";
import { formatFileSize } from "@/lib/utils";
import { useTauriListener } from "@/hooks/use-tauri-listener";
import { useViewerStore } from "@/stores/viewer-store";

export default function App() {
  const document = useViewerStore((state) => state.document);
  const sidebarOpen = useViewerStore((state) => state.sidebarOpen);
  const inspectorOpen = useViewerStore((state) => state.inspectorOpen);
  const loading = useViewerStore((state) => state.loading);
  const draggingFiles = useViewerStore((state) => state.draggingFiles);
  const exporting = useViewerStore((state) => state.exporting);
  const exportProgress = useViewerStore((state) => state.exportProgress);
  const exportResult = useViewerStore((state) => state.exportResult);
  const error = useViewerStore((state) => state.error);
  const cancelCurrentExport = useViewerStore(
    (state) => state.cancelCurrentExport,
  );
  const clearExportResult = useViewerStore(
    (state) => state.clearExportResult,
  );
  const clearError = useViewerStore((state) => state.clearError);
  const setError = useViewerStore((state) => state.setError);
  const [copiedError, setCopiedError] = useState(false);
  const initialized = useRef(false);
  const exportDialogRef = useRef<HTMLDivElement>(null);
  const tauriRuntime = isTauriRuntime();

  useEffect(() => {
    if (!isTauriRuntime() || initialized.current) {
      return;
    }
    initialized.current = true;
    void useViewerStore.getState().initialize();
  }, []);

  useTauriListener(
    listenForOpenDocumentRequest,
    (path) => void useViewerStore.getState().openPath(path),
    setError,
    tauriRuntime,
  );
  useTauriListener(
    listenForExportProgress,
    (progress) => useViewerStore.getState().setExportProgress(progress),
    setError,
    tauriRuntime,
  );
  useTauriListener(
    listenForBatchItemUpdated,
    (update) => useViewerStore.getState().applyBatchItemUpdate(update),
    setError,
    tauriRuntime,
  );
  useTauriListener(
    listenForTrustStoreSynced,
    (summary) => useViewerStore.getState().applyTrustSyncSummary(summary),
    setError,
    tauriRuntime,
  );
  useTauriListener(
    (cb: (paths: string[]) => void) =>
      listenForFileDrop(cb, (dragging) =>
        useViewerStore.getState().setDraggingFiles(dragging),
      ),
    (paths) => void useViewerStore.getState().handleDroppedFiles(paths),
    setError,
    tauriRuntime,
  );
  useTauriListener(
    listenForMenuAction,
    (id) => {
      const s = useViewerStore.getState();
      switch (id) {
        case "file-open":
          void s.openSelectedDocument();
          break;
        case "file-export":
          s.openExportDialog();
          break;
        case "file-batch":
          s.openBatchQueue();
          break;
        case "file-print":
          void s.printCurrentDocument();
          break;
        case "file-close":
          void s.closeDocument();
          break;
        case "edit-find":
          s.openSearch();
          break;
        case "view-zoom-in":
          s.zoomIn();
          break;
        case "view-zoom-out":
          s.zoomOut();
          break;
        case "view-actual-size":
          s.setZoom(1);
          break;
        case "view-fit-page":
          s.setFitMode("page");
          break;
        case "view-fit-width":
          s.setFitMode("width");
          break;
        case "view-toggle-sidebar":
          s.toggleSidebar();
          break;
        case "view-toggle-inspector":
          s.toggleInspector();
          break;
      }
    },
    setError,
    tauriRuntime,
  );

  useEffect(() => {
    if (!exporting) {
      return;
    }
    const frame = requestAnimationFrame(() => exportDialogRef.current?.focus());
    return () => cancelAnimationFrame(frame);
  }, [exporting]);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      const state = useViewerStore.getState();
      const command = event.metaKey || event.ctrlKey;
      const key = event.key.toLocaleLowerCase();
      const inInput =
        event.target instanceof HTMLInputElement ||
        event.target instanceof HTMLTextAreaElement ||
        event.target instanceof HTMLSelectElement;

      if (state.exporting) {
        if (event.key === "Escape") {
          event.preventDefault();
          void state.cancelCurrentExport();
        }
        return;
      }

      if (event.key === "Escape" && state.error) {
        state.clearError();
        return;
      }

      if (command && key === "o") {
        event.preventDefault();
        void state.openSelectedDocument();
        return;
      }
      if (command && event.shiftKey && key === "b") {
        event.preventDefault();
        state.openBatchQueue();
        return;
      }

      if (!state.document) {
        return;
      }

      if (command && key === "f") {
        event.preventDefault();
        state.openSearch();
      } else if (command && key === "p") {
        event.preventDefault();
        void state.printCurrentDocument();
      } else if (command && key === "e") {
        event.preventDefault();
        state.openExportDialog();
      } else if (command && key === "w") {
        event.preventDefault();
        void state.closeDocument();
      } else if (command && (event.key === "=" || event.key === "+")) {
        event.preventDefault();
        state.zoomIn();
      } else if (command && event.key === "-") {
        event.preventDefault();
        state.zoomOut();
      } else if (command && event.key === "0") {
        event.preventDefault();
        state.setZoom(1);
      } else if (command && event.key === "9") {
        event.preventDefault();
        state.setFitMode("page");
      } else if (
        !inInput &&
        (event.key === "PageDown" || event.key === "ArrowRight")
      ) {
        event.preventDefault();
        state.nextPage();
      } else if (
        !inInput &&
        (event.key === "PageUp" || event.key === "ArrowLeft")
      ) {
        event.preventDefault();
        state.previousPage();
      }
    };

    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, []);

  return (
    <div className="flex h-dvh min-h-[540px] w-full min-w-[760px] flex-col overflow-hidden bg-background text-foreground">
      <DocumentHeader />
      <DocumentTabs />

      <div className="relative flex min-h-0 flex-1">
        {document && sidebarOpen && <DocumentSidebar />}

        <div className="relative flex min-h-0 min-w-0 flex-1">
          {document ? (
            <>
              <DocumentViewport />
              <ViewerToolbar />
              <SearchBar />
            </>
          ) : (
            <EmptyState />
          )}
        </div>

        {document && inspectorOpen && <DocumentInspector />}

        {loading && (
          <div className="absolute inset-x-0 top-0 z-50 h-0.5 overflow-hidden bg-primary/10">
            <div className="loading-bar h-full w-1/3 bg-primary" />
          </div>
        )}

        {loading && !document && (
          <div className="absolute inset-0 z-40 grid place-items-center bg-background/65 backdrop-blur-sm">
            <div className="flex items-center gap-2 rounded-xl border bg-background px-4 py-3 text-sm shadow-xl">
              <LoaderCircle className="size-4 animate-spin text-primary" />
              正在解析文档
            </div>
          </div>
        )}

        {draggingFiles && (
          <div className="pointer-events-none absolute inset-3 z-50 grid place-items-center rounded-2xl border-2 border-dashed border-primary bg-primary/[0.08] backdrop-blur-[2px]">
            <div className="flex items-center gap-3 rounded-xl border bg-background/95 px-5 py-3.5 text-sm font-medium shadow-xl">
              <Layers className="size-5 text-primary" />
              松开以打开单个 OFD，或将多个 OFD 加入批量转换队列
            </div>
          </div>
        )}

        <ExportDialog />
        <BatchQueueModal />
        <TrustStoreModal />

        {exporting && (
          <div
            ref={exportDialogRef}
            role="dialog"
            aria-modal="true"
            aria-labelledby="export-dialog-title"
            aria-describedby="export-dialog-description"
            tabIndex={-1}
            className="absolute inset-0 z-50 grid place-items-center bg-background/70 p-6 outline-none backdrop-blur-sm"
          >
            <div className="w-full max-w-sm rounded-2xl border bg-background p-5 shadow-2xl">
              <div className="flex items-start gap-3">
                <div className="grid size-10 shrink-0 place-items-center rounded-xl bg-primary/10 text-primary">
                  <FileDown className="size-5" />
                </div>
                <div className="min-w-0 flex-1">
                  <p id="export-dialog-title" className="text-sm font-semibold">
                    正在流式导出文档
                  </p>
                  <p
                    id="export-dialog-description"
                    className="mt-1 text-xs text-muted-foreground"
                  >
                    逐页渲染并写入输出文件，可随时取消。
                  </p>
                </div>
              </div>
              <div className="mt-5 h-2 overflow-hidden rounded-full bg-muted">
                <div
                  role="progressbar"
                  aria-label="导出进度"
                  aria-live="polite"
                  aria-valuemin={0}
                  aria-valuemax={Math.max(1, exportProgress?.total ?? 1)}
                  aria-valuenow={exportProgress?.current ?? 0}
                  className="h-full rounded-full bg-primary transition-[width] duration-300"
                  style={{
                    width: `${
                      exportProgress && exportProgress.total > 0
                        ? Math.max(
                            4,
                            (exportProgress.current / exportProgress.total) *
                              100,
                          )
                        : 4
                    }%`,
                  }}
                />
              </div>
              <div className="mt-2 flex items-center justify-between gap-3 text-xs text-muted-foreground tabular-nums">
                <span>
                  {exportProgress?.current
                    ? `已处理第 ${exportProgress.current} 页`
                    : "正在准备文档"}
                </span>
                <span>
                  {exportProgress?.total
                    ? `${exportProgress.current} / ${exportProgress.total}`
                    : ""}
                </span>
              </div>
              <div className="mt-4 flex justify-end">
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => void cancelCurrentExport()}
                >
                  <Square />
                  取消导出
                </Button>
              </div>
            </div>
          </div>
        )}

        {error && (
          <div
            role="alert"
            aria-live="assertive"
            className="absolute bottom-5 left-1/2 z-50 flex max-w-xl -translate-x-1/2 items-start gap-3 rounded-xl border border-red-200 bg-background px-4 py-3 shadow-2xl dark:border-red-900/60"
          >
            <CircleAlert className="mt-0.5 size-4 shrink-0 text-destructive" />
            <div className="min-w-0 flex-1">
              <p className="text-xs font-semibold">操作失败</p>
              <p className="mt-1 line-clamp-3 text-xs leading-5 text-muted-foreground">
                {error}
              </p>
            </div>
            <Button
              variant="ghost"
              size="icon-sm"
              onClick={() => {
                void navigator.clipboard?.writeText(error).then(() => {
                  setCopiedError(true);
                  window.setTimeout(() => setCopiedError(false), 1500);
                });
              }}
              aria-label="复制错误信息"
              title={copiedError ? "已复制" : "复制错误信息"}
              className="-mt-1"
            >
              <Copy />
            </Button>
            <Button
              variant="ghost"
              size="icon-sm"
              onClick={clearError}
              aria-label="关闭错误提示"
              className="-mt-1 -mr-2"
            >
              <X />
            </Button>
          </div>
        )}

        {exportResult && (
          <div className="absolute right-5 bottom-5 z-50 flex w-[400px] items-start gap-3 rounded-xl border border-emerald-200 bg-background px-4 py-3.5 shadow-2xl dark:border-emerald-900/60">
            <CheckCircle2 className="mt-0.5 size-5 shrink-0 text-emerald-600" />
            <div className="min-w-0 flex-1">
              <p className="text-xs font-semibold">
                {exportResult.mode.startsWith("report-")
                  ? "验签报告已导出"
                  : exportResult.searchable
                    ? "可搜索 PDF 导出完成"
                    : "导出完成"}
              </p>
              <p
                className="mt-1 truncate text-[11px] text-muted-foreground"
                title={exportResult.path}
              >
                {exportResult.path}
              </p>
              <p className="mt-1 text-[11px] text-muted-foreground">
                {exportResult.pageCount} 页 ·{" "}
                {formatFileSize(exportResult.fileSize)}
                {exportResult.dpi > 0 ? ` · ${exportResult.dpi} DPI` : ""}
              </p>
              <div className="mt-2.5 flex items-center gap-1.5">
                <Button
                  size="sm"
                  onClick={() =>
                    void openExportedFile(exportResult.path).catch(setError)
                  }
                >
                  <ExternalLink />
                  打开文件
                </Button>
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() =>
                    void revealExportedFile(exportResult.path).catch(setError)
                  }
                >
                  <FolderOpen />
                  定位文件
                </Button>
              </div>
            </div>
            <Button
              variant="ghost"
              size="icon-sm"
              onClick={clearExportResult}
              aria-label="关闭导出提示"
              className="-mt-1 -mr-2"
            >
              <X />
            </Button>
          </div>
        )}
      </div>

      <StatusBar />
    </div>
  );
}
