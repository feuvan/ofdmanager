import { useEffect, useRef, useState } from "react";
import { FileDown, Info, X } from "lucide-react";

import { Button } from "@/components/ui/button";
import type { ExportMode } from "@/lib/tauri";
import { cn, validatePageRangeInput } from "@/lib/utils";
import { useViewerStore } from "@/stores/viewer-store";

type PageScope = "all" | "current" | "custom";

export function ExportDialog() {
  const open = useViewerStore((state) => state.exportDialogOpen);
  const document = useViewerStore((state) => state.document);
  const pageIndex = useViewerStore((state) => state.pageIndex);
  const closeExportDialog = useViewerStore((state) => state.closeExportDialog);
  const runExport = useViewerStore((state) => state.runExport);

  const [mode, setMode] = useState<ExportMode>("searchable");
  const [dpi, setDpi] = useState<number>(300);
  const [quality, setQuality] = useState<number>(92);
  const [scope, setScope] = useState<PageScope>("all");
  const [customRange, setCustomRange] = useState("");
  const dialogRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (open) {
      requestAnimationFrame(() => dialogRef.current?.focus());
    }
  }, [open]);

  if (!open || !document) {
    return null;
  }

  const rangeError =
    mode !== "png" && scope === "custom"
      ? validatePageRangeInput(customRange, document.pageCount)
      : null;

  const handleConfirm = () => {
    if (rangeError) {
      return;
    }
    const pageRange =
      mode === "png"
        ? null
        : scope === "all"
          ? null
          : scope === "current"
            ? String(pageIndex + 1)
            : customRange.trim();
    void runExport({ mode, dpi, quality, pageRange });
  };

  return (
    <div
      ref={dialogRef}
      role="dialog"
      aria-modal="true"
      aria-labelledby="export-options-title"
      tabIndex={-1}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          closeExportDialog();
        }
      }}
      className="absolute inset-0 z-50 grid place-items-center bg-background/70 p-6 outline-none backdrop-blur-sm"
    >
      <div className="w-full max-w-md rounded-2xl border bg-background p-5 shadow-2xl">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <div className="grid size-9 place-items-center rounded-xl bg-primary/10 text-primary">
              <FileDown className="size-4.5" />
            </div>
            <div>
              <h2 id="export-options-title" className="text-sm font-semibold">
                导出文档
              </h2>
              <p className="text-[11px] text-muted-foreground">
                {document.fileName} · 共 {document.pageCount} 页
              </p>
            </div>
          </div>
          <Button
            variant="ghost"
            size="icon-sm"
            onClick={closeExportDialog}
            aria-label="关闭导出设置"
          >
            <X />
          </Button>
        </div>

        <div className="mt-4 space-y-4">
          {/* Format / Mode */}
          <div>
            <p className="mb-1.5 text-xs font-medium">导出格式</p>
            <div className="grid grid-cols-2 gap-2">
              {(
                [
                  {
                    id: "searchable",
                    title: "可搜索 PDF（推荐）",
                    desc: "高清图像 + 不可见文字层，可复制搜索",
                  },
                  {
                    id: "image",
                    title: "纯图像 PDF（流式）",
                    desc: "不限页数，无文字层",
                  },
                  {
                    id: "image-printpdf",
                    title: "图片式 PDF（兼容）",
                    desc: "保留 printpdf 图片生成引擎",
                  },
                  {
                    id: "png",
                    title: "当前页 PNG",
                    desc: `仅导出第 ${pageIndex + 1} 页无损图像`,
                  },
                ] as const
              ).map((item) => (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => setMode(item.id)}
                  className={cn(
                    "rounded-xl border p-2.5 text-left transition outline-none focus-visible:ring-2 focus-visible:ring-ring",
                    mode === item.id
                      ? "border-primary bg-primary/[0.06]"
                      : "border-border/80 hover:bg-muted/50",
                  )}
                >
                  <p className="text-xs font-medium">{item.title}</p>
                  <p className="mt-0.5 text-[11px] leading-4 text-muted-foreground">
                    {item.desc}
                  </p>
                </button>
              ))}
            </div>
          </div>

          {/* DPI */}
          <div>
            <div className="mb-1.5 flex items-center justify-between">
              <p className="text-xs font-medium">清晰度（DPI）</p>
              <span className="text-[11px] text-muted-foreground">
                发票打印推荐 300 DPI
              </span>
            </div>
            <div className="grid grid-cols-3 gap-2">
              {[
                { val: 150, label: "150 DPI", hint: "轻量归档" },
                { val: 200, label: "200 DPI", hint: "平衡清晰" },
                { val: 300, label: "300 DPI", hint: "打印推荐" },
              ].map((opt) => (
                <button
                  key={opt.val}
                  type="button"
                  onClick={() => setDpi(opt.val)}
                  className={cn(
                    "rounded-lg border px-2.5 py-2 text-center transition outline-none focus-visible:ring-2 focus-visible:ring-ring",
                    dpi === opt.val
                      ? "border-primary bg-primary/[0.06] text-primary"
                      : "border-border/80 hover:bg-muted/50",
                  )}
                >
                  <p className="text-xs font-semibold tabular-nums">
                    {opt.label}
                  </p>
                  <p className="text-[10px] text-muted-foreground">
                    {opt.hint}
                  </p>
                </button>
              ))}
            </div>
          </div>

          {/* Quality (for JPEG-backed PDF modes) */}
          {mode !== "png" && mode !== "image-printpdf" && (
            <div className="flex items-center justify-between gap-3">
              <label
                htmlFor="export-jpeg-quality"
                className="text-xs font-medium"
              >
                图像压缩质量：{quality}%
              </label>
              <input
                id="export-jpeg-quality"
                type="range"
                min={70}
                max={98}
                value={quality}
                onChange={(e) => setQuality(Number(e.target.value))}
                className="w-40 accent-primary"
              />
            </div>
          )}

          {/* Page range */}
          {mode !== "png" && mode !== "image-printpdf" && (
            <div>
              <p className="mb-1.5 text-xs font-medium">页面范围</p>
              <div className="flex items-center gap-2">
                {(
                  [
                    { id: "all", label: `全部 (${document.pageCount} 页)` },
                    { id: "current", label: `当前页 (第 ${pageIndex + 1} 页)` },
                    { id: "custom", label: "自定义" },
                  ] as const
                ).map((opt) => (
                  <button
                    key={opt.id}
                    type="button"
                    onClick={() => setScope(opt.id)}
                    className={cn(
                      "rounded-lg border px-2.5 py-1.5 text-xs transition outline-none focus-visible:ring-2 focus-visible:ring-ring",
                      scope === opt.id
                        ? "border-primary bg-primary/[0.06] font-medium text-primary"
                        : "border-border/80 hover:bg-muted/50",
                    )}
                  >
                    {opt.label}
                  </button>
                ))}
              </div>
              {scope === "custom" && (
                <div className="mt-2">
                  <input
                    value={customRange}
                    onChange={(e) => setCustomRange(e.target.value)}
                    placeholder={`例如：1-3, ${Math.min(5, document.pageCount)}`}
                    className="h-8 w-full rounded-lg border border-input bg-background px-2.5 text-xs outline-none focus:border-primary focus:ring-2 focus:ring-primary/15"
                  />
                  {rangeError && (
                    <p className="mt-1 text-[11px] text-destructive">
                      {rangeError}
                    </p>
                  )}
                </div>
              )}
            </div>
          )}

          {/* Honest legal disclaimer */}
          <div className="flex items-start gap-2 rounded-xl border border-border/70 bg-muted/40 p-2.5 text-[11px] leading-4 text-muted-foreground">
            <Info className="mt-0.5 size-3.5 shrink-0 text-primary" />
            <span>
              导出的 PDF/图片为阅读与打印副本，不包含原始 OFD
              数字签章法律效力；财务报销与归档请妥善保留原始 .ofd 文件。
            </span>
          </div>
        </div>

        <div className="mt-5 flex justify-end gap-2">
          <Button variant="outline" size="sm" onClick={closeExportDialog}>
            取消
          </Button>
          <Button size="sm" onClick={handleConfirm} disabled={!!rangeError}>
            <FileDown />
            选择保存位置并导出
          </Button>
        </div>
      </div>
    </div>
  );
}
