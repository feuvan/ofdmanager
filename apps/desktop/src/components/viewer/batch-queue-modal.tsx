import { useEffect, useRef } from "react";
import {
  CheckCircle2,
  CircleAlert,
  FolderOpen,
  Layers,
  LoaderCircle,
  Play,
  Plus,
  RotateCcw,
  Square,
  Trash2,
  X,
} from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { revealExportedFile, type ConflictPolicy } from "@/lib/tauri";
import { formatFileSize } from "@/lib/utils";
import { useViewerStore } from "@/stores/viewer-store";

export function BatchQueueModal() {
  const open = useViewerStore((state) => state.batchQueueOpen);
  const items = useViewerStore((state) => state.batchItems);
  const outputDir = useViewerStore((state) => state.batchOutputDir);
  const conflictPolicy = useViewerStore((state) => state.batchConflictPolicy);
  const dpi = useViewerStore((state) => state.batchDpi);
  const searchable = useViewerStore((state) => state.batchSearchable);
  const running = useViewerStore((state) => state.batchRunning);

  const closeBatchQueue = useViewerStore((state) => state.closeBatchQueue);
  const pickBatchFiles = useViewerStore((state) => state.pickBatchFiles);
  const pickBatchOutputDir = useViewerStore(
    (state) => state.pickBatchOutputDir,
  );
  const clearBatchOutputDir = useViewerStore(
    (state) => state.clearBatchOutputDir,
  );
  const removeBatchItem = useViewerStore((state) => state.removeBatchItem);
  const clearCompletedBatchItems = useViewerStore(
    (state) => state.clearCompletedBatchItems,
  );
  const setBatchConflictPolicy = useViewerStore(
    (state) => state.setBatchConflictPolicy,
  );
  const setBatchDpi = useViewerStore((state) => state.setBatchDpi);
  const setBatchSearchable = useViewerStore(
    (state) => state.setBatchSearchable,
  );
  const startBatchQueue = useViewerStore((state) => state.startBatchQueue);
  const retryFailedBatchItems = useViewerStore(
    (state) => state.retryFailedBatchItems,
  );
  const cancelBatchQueue = useViewerStore((state) => state.cancelBatchQueue);
  const openPath = useViewerStore((state) => state.openPath);
  const setError = useViewerStore((state) => state.setError);

  const dialogRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (open) {
      requestAnimationFrame(() => dialogRef.current?.focus());
    }
  }, [open]);

  if (!open) {
    return null;
  }

  const doneCount = items.filter((i) => i.status === "done").length;
  const failedCount = items.filter(
    (i) => i.status === "failed" || i.status === "cancelled",
  ).length;
  const completedTotal = items.filter(
    (i) => i.status !== "queued" && i.status !== "running",
  ).length;

  return (
    <div
      ref={dialogRef}
      role="dialog"
      aria-modal="true"
      aria-labelledby="batch-queue-title"
      tabIndex={-1}
      onKeyDown={(e) => {
        if (e.key === "Escape" && !running) {
          e.preventDefault();
          closeBatchQueue();
        }
      }}
      className="absolute inset-0 z-50 grid place-items-center bg-background/70 p-6 outline-none backdrop-blur-sm"
    >
      <div className="flex max-h-[82vh] w-full max-w-2xl flex-col rounded-2xl border bg-background p-5 shadow-2xl">
        {/* Header */}
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <div className="grid size-9 place-items-center rounded-xl bg-primary/10 text-primary">
              <Layers className="size-4.5" />
            </div>
            <div>
              <h2 id="batch-queue-title" className="text-sm font-semibold">
                批量 OFD 转 PDF 队列
              </h2>
              <p className="text-[11px] text-muted-foreground">
                单文件失败不影响其余任务 · 默认自动重命名，不覆盖已有文件
              </p>
            </div>
          </div>
          <Button
            variant="ghost"
            size="icon-sm"
            onClick={closeBatchQueue}
            disabled={running}
            aria-label="关闭批量队列"
          >
            <X />
          </Button>
        </div>

        {/* Controls */}
        <div className="mt-4 grid grid-cols-1 gap-3 rounded-xl border border-border/75 bg-muted/30 p-3 sm:grid-cols-2">
          <div>
            <p className="mb-1 text-[11px] font-medium text-muted-foreground">
              输出目录
            </p>
            <div className="flex items-center gap-1.5">
              <span
                className="min-w-0 flex-1 truncate rounded-md border bg-background px-2 py-1 text-xs"
                title={outputDir ?? "各源文件所在目录"}
              >
                {outputDir ?? "各源文件所在目录"}
              </span>
              <Button
                variant="outline"
                size="sm"
                onClick={() => void pickBatchOutputDir()}
                disabled={running}
              >
                选择
              </Button>
              {outputDir && (
                <Button
                  variant="ghost"
                  size="icon-sm"
                  onClick={clearBatchOutputDir}
                  disabled={running}
                  aria-label="恢复输出到源目录"
                  title="恢复输出到源目录"
                >
                  <X />
                </Button>
              )}
            </div>
          </div>

          <div className="grid grid-cols-3 gap-2">
            <div>
              <label
                htmlFor="batch-conflict"
                className="mb-1 block text-[11px] font-medium text-muted-foreground"
              >
                重名策略
              </label>
              <select
                id="batch-conflict"
                value={conflictPolicy}
                disabled={running}
                onChange={(e) =>
                  setBatchConflictPolicy(e.target.value as ConflictPolicy)
                }
                className="h-8 w-full rounded-md border border-input bg-background px-2 text-xs outline-none"
              >
                <option value="rename">自动重命名</option>
                <option value="skip">跳过已有</option>
                <option value="overwrite">覆盖原文件</option>
              </select>
            </div>
            <div>
              <label
                htmlFor="batch-dpi"
                className="mb-1 block text-[11px] font-medium text-muted-foreground"
              >
                清晰度
              </label>
              <select
                id="batch-dpi"
                value={dpi}
                disabled={running}
                onChange={(e) => setBatchDpi(Number(e.target.value))}
                className="h-8 w-full rounded-md border border-input bg-background px-2 text-xs outline-none"
              >
                <option value={150}>150 DPI</option>
                <option value={200}>200 DPI</option>
                <option value={300}>300 DPI</option>
              </select>
            </div>
            <div className="flex flex-col justify-end">
              <label className="flex h-8 cursor-pointer items-center gap-1.5 text-xs">
                <input
                  type="checkbox"
                  checked={searchable}
                  disabled={running}
                  onChange={(e) => setBatchSearchable(e.target.checked)}
                  className="accent-primary"
                />
                可搜索文字
              </label>
            </div>
          </div>
        </div>

        {/* Queue list */}
        <div className="mt-3 flex items-center justify-between text-xs">
          <span className="text-muted-foreground tabular-nums">
            共 {items.length} 个文件
            {completedTotal > 0
              ? ` · 已完成 ${doneCount} / 失败或取消 ${failedCount}`
              : ""}
          </span>
          <div className="flex items-center gap-1.5">
            {items.length > 0 && !running && (
              <Button
                variant="ghost"
                size="sm"
                onClick={() => {
                  closeBatchQueue();
                  void openPath(items[0].inputPath);
                }}
              >
                仅打开首个文件
              </Button>
            )}
            <Button
              variant="outline"
              size="sm"
              onClick={() => void pickBatchFiles()}
              disabled={running}
            >
              <Plus />
              添加 OFD
            </Button>
            {doneCount > 0 && !running && (
              <Button
                variant="ghost"
                size="sm"
                onClick={clearCompletedBatchItems}
              >
                清除已完成
              </Button>
            )}
          </div>
        </div>

        <div className="mt-2 min-h-[180px] flex-1 overflow-y-auto rounded-xl border border-border/75 bg-muted/15 p-2">
          {items.length === 0 ? (
            <div className="grid h-44 place-items-center text-center text-xs text-muted-foreground">
              <div>
                <p>队列为空，点击「添加 OFD」或将多个 .ofd 文件拖入窗口</p>
              </div>
            </div>
          ) : (
            <ul className="space-y-1.5">
              {items.map((item, idx) => (
                <li
                  key={item.inputPath}
                  className="flex items-center gap-2.5 rounded-lg border border-border/60 bg-background px-3 py-2 text-xs"
                >
                  <div className="shrink-0">
                    {item.status === "running" && (
                      <LoaderCircle className="size-4 animate-spin text-primary" />
                    )}
                    {item.status === "done" && (
                      <CheckCircle2 className="size-4 text-emerald-600" />
                    )}
                    {item.status === "failed" && (
                      <CircleAlert className="size-4 text-destructive" />
                    )}
                    {(item.status === "queued" ||
                      item.status === "skipped" ||
                      item.status === "cancelled") && (
                      <span className="inline-block size-2 rounded-full bg-muted-foreground/45" />
                    )}
                  </div>

                  <div className="min-w-0 flex-1">
                    <p className="truncate font-medium" title={item.inputPath}>
                      {item.fileName}
                    </p>
                    <p className="mt-0.5 truncate text-[11px] text-muted-foreground">
                      {item.status === "done" && item.fileSize != null
                        ? `${item.pageCount ?? "?"} 页 · ${formatFileSize(item.fileSize)} · ${item.outputPath ?? ""}`
                        : item.error
                          ? item.error
                          : item.inputPath}
                    </p>
                  </div>

                  <Badge
                    variant={
                      item.status === "done"
                        ? "success"
                        : item.status === "failed"
                          ? "destructive"
                          : item.status === "skipped" ||
                              item.status === "cancelled"
                            ? "warning"
                            : "outline"
                    }
                  >
                    {item.status === "queued"
                      ? "等待中"
                      : item.status === "running"
                        ? "转换中"
                        : item.status === "done"
                          ? "完成"
                          : item.status === "skipped"
                            ? "已跳过"
                            : item.status === "cancelled"
                              ? "已取消"
                              : "失败"}
                  </Badge>

                  {item.outputPath && item.status === "done" && (
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      onClick={() =>
                        void revealExportedFile(item.outputPath!).catch(
                          setError,
                        )
                      }
                      aria-label="在文件夹中定位"
                      title="在文件夹中定位"
                    >
                      <FolderOpen />
                    </Button>
                  )}

                  {!running && (
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      onClick={() => removeBatchItem(idx)}
                      aria-label="从队列移除"
                    >
                      <Trash2 />
                    </Button>
                  )}
                </li>
              ))}
            </ul>
          )}
        </div>

        {/* Footer */}
        <div className="mt-4 flex items-center justify-between gap-2">
          <div className="text-[11px] text-muted-foreground">
            {running
              ? `正在转换 ${completedTotal + 1} / ${items.length}...`
              : "转换均在本地离线完成，不上传任何文档。"}
          </div>
          <div className="flex items-center gap-2">
            {failedCount > 0 && !running && (
              <Button
                variant="outline"
                size="sm"
                onClick={() => void retryFailedBatchItems()}
              >
                <RotateCcw />
                重试失败项 ({failedCount})
              </Button>
            )}
            {running ? (
              <Button
                variant="destructive"
                size="sm"
                onClick={() => void cancelBatchQueue()}
              >
                <Square />
                取消剩余任务
              </Button>
            ) : (
              <Button
                size="sm"
                onClick={() => void startBatchQueue()}
                disabled={items.length === 0}
              >
                <Play />
                开始批量转换
              </Button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
