import {
  Clock,
  FileCheck2,
  FileText,
  FolderOpen,
  Layers3,
  Pin,
  ShieldCheck,
  X,
} from "lucide-react";

import { Button } from "@/components/ui/button";
import { useT } from "@/lib/i18n";
import { useViewerStore } from "@/stores/viewer-store";

export function EmptyState() {
  const openSelectedDocument = useViewerStore(
    (state) => state.openSelectedDocument,
  );
  const openPath = useViewerStore((state) => state.openPath);
  const recentFiles = useViewerStore((state) => state.recentFiles);
  const togglePinRecent = useViewerStore((state) => state.togglePinRecent);
  const removeRecent = useViewerStore((state) => state.removeRecent);
  const clearRecents = useViewerStore((state) => state.clearRecents);
  const t = useT();

  const hasUnpinned = recentFiles.some((item) => !item.pinned);

  return (
    <main className="viewer-grid relative grid min-h-0 flex-1 place-items-center overflow-y-auto bg-canvas p-8">
      <div className="absolute top-[18%] left-[12%] size-44 rounded-full bg-primary/[0.035] blur-2xl" />
      <div className="absolute right-[8%] bottom-[12%] size-56 rounded-full bg-amber-500/[0.04] blur-3xl" />

      <div className="relative flex w-full max-w-2xl flex-col items-center text-center">
        <div className="relative mb-7 h-32 w-48">
          <div className="absolute top-3 left-12 h-24 w-20 rotate-[-8deg] rounded border border-border bg-white shadow-lg" />
          <div className="absolute top-3 right-12 h-24 w-20 rotate-[8deg] rounded border border-border bg-white shadow-lg" />
          <div className="absolute inset-x-14 top-0 h-28 rounded-md border border-black/10 bg-white shadow-[0_18px_45px_rgba(31,35,43,0.14)]">
            <div className="mx-4 mt-4 h-2 rounded-full bg-primary/15" />
            <div className="mx-4 mt-2 h-1.5 w-8 rounded-full bg-muted" />
            <div className="mx-4 mt-4 space-y-2">
              <div className="h-1 rounded-full bg-muted" />
              <div className="h-1 rounded-full bg-muted" />
              <div className="h-1 w-2/3 rounded-full bg-muted" />
            </div>
            <div className="absolute right-3 bottom-3 grid size-7 place-items-center rounded-full border-2 border-primary/35 text-primary">
              <FileCheck2 className="size-3.5" />
            </div>
          </div>
          <div className="absolute -bottom-1 left-1/2 grid size-10 -translate-x-1/2 place-items-center rounded-xl bg-primary text-primary-foreground shadow-lg shadow-primary/20">
            <FileText className="size-5" />
          </div>
        </div>

        <h2 className="text-2xl font-semibold tracking-[-0.035em]">
          {t.emptyTitle}
        </h2>
        <p className="mt-2.5 max-w-md text-sm leading-6 text-muted-foreground">
          {t.emptySubtitle}
        </p>

        <Button
          size="lg"
          onClick={() => void openSelectedDocument()}
          className="mt-6 min-w-36"
        >
          <FolderOpen />
          {t.chooseFile}
        </Button>
        <p className="mt-2.5 text-[11px] text-muted-foreground">{t.dropHint}</p>

        {recentFiles.length > 0 && (
          <section className="mt-7 w-full max-w-xl rounded-2xl border border-border/80 bg-background/85 p-3.5 text-left shadow-sm backdrop-blur">
            <div className="mb-2.5 flex items-center justify-between px-1">
              <div className="flex items-center gap-1.5 text-xs font-semibold text-foreground">
                <Clock className="size-3.5 text-muted-foreground" />
                {t.recentTitle}
              </div>
              {hasUnpinned && (
                <button
                  type="button"
                  onClick={clearRecents}
                  className="text-[11px] text-muted-foreground hover:text-foreground"
                >
                  {t.recentClear}
                </button>
              )}
            </div>
            <ul className="max-h-52 space-y-1 overflow-y-auto">
              {recentFiles.map((item) => (
                <li
                  key={item.path}
                  className="group flex items-center gap-2 rounded-lg px-2 py-1.5 transition-colors hover:bg-muted/70"
                >
                  <button
                    type="button"
                    onClick={() => void openPath(item.path)}
                    className="flex min-w-0 flex-1 items-center gap-2.5 text-left"
                    title={item.path}
                  >
                    <FileText className="size-4 shrink-0 text-primary/75" />
                    <div className="min-w-0 flex-1">
                      <p className="truncate text-xs font-medium text-foreground">
                        {item.fileName}
                      </p>
                      <p className="truncate text-[10px] text-muted-foreground">
                        {item.path}
                      </p>
                    </div>
                    <span className="shrink-0 font-mono text-[10px] text-muted-foreground">
                      {t.recentPages(item.pageCount)}
                    </span>
                  </button>
                  <button
                    type="button"
                    onClick={() => togglePinRecent(item.path)}
                    aria-label={item.pinned ? t.recentUnpin : t.recentPin}
                    title={item.pinned ? t.recentUnpin : t.recentPin}
                    className={`rounded p-1 transition-colors ${
                      item.pinned
                        ? "text-amber-600 hover:bg-amber-500/10"
                        : "text-muted-foreground opacity-0 group-hover:opacity-100 hover:bg-muted hover:text-foreground"
                    }`}
                  >
                    <Pin className="size-3.5" />
                  </button>
                  <button
                    type="button"
                    onClick={() => removeRecent(item.path)}
                    aria-label={t.recentRemove}
                    title={t.recentRemove}
                    className="rounded p-1 text-muted-foreground opacity-0 transition-opacity group-hover:opacity-100 hover:bg-muted hover:text-foreground"
                  >
                    <X className="size-3.5" />
                  </button>
                </li>
              ))}
            </ul>
          </section>
        )}

        <div className="mt-7 flex flex-wrap justify-center gap-x-5 gap-y-2 text-[11px] text-muted-foreground">
          <span className="flex items-center gap-1.5">
            <Layers3 className="size-3.5 text-primary/70" />
            {t.featureRender}
          </span>
          <span className="flex items-center gap-1.5">
            <ShieldCheck className="size-3.5 text-primary/70" />
            {t.featureLocal}
          </span>
          <span className="flex items-center gap-1.5">
            <FileCheck2 className="size-3.5 text-primary/70" />
            {t.featureVerify}
          </span>
        </div>
      </div>
    </main>
  );
}
