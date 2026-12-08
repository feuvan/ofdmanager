import { FileText, Plus, X } from "lucide-react";

import { useT } from "@/lib/i18n";
import { useViewerStore } from "@/stores/viewer-store";

export function DocumentTabs() {
  const tabs = useViewerStore((state) => state.tabs);
  const activeTabPath = useViewerStore((state) => state.activeTabPath);
  const switchTab = useViewerStore((state) => state.switchTab);
  const closeTab = useViewerStore((state) => state.closeTab);
  const openSelectedDocument = useViewerStore(
    (state) => state.openSelectedDocument,
  );
  const t = useT();

  if (tabs.length === 0) {
    return null;
  }

  return (
    <div
      role="tablist"
      aria-label="Open documents"
      className="flex h-9 shrink-0 items-center gap-1 overflow-x-auto border-b border-border/80 bg-muted/35 px-2.5"
    >
      {tabs.map((tab) => {
        const active = tab.path === activeTabPath;
        return (
          <div
            key={tab.path}
            role="tab"
            aria-selected={active}
            className={`group flex h-7 max-w-[220px] shrink-0 items-center gap-1.5 rounded-md border px-2 text-xs transition-colors ${
              active
                ? "border-border bg-background font-medium text-foreground shadow-2xs"
                : "border-transparent text-muted-foreground hover:bg-background/60 hover:text-foreground"
            }`}
          >
            <button
              type="button"
              onClick={() => void switchTab(tab.path)}
              className="flex min-w-0 flex-1 items-center gap-1.5 truncate text-left"
              title={tab.path}
            >
              <FileText className="size-3 shrink-0 opacity-70" />
              <span className="truncate">{tab.fileName}</span>
            </button>
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                void closeTab(tab.path);
              }}
              aria-label={t.closeTabTooltip}
              title={t.closeTabTooltip}
              className="rounded p-0.5 text-muted-foreground opacity-70 hover:bg-muted hover:text-foreground hover:opacity-100"
            >
              <X className="size-3" />
            </button>
          </div>
        );
      })}
      <button
        type="button"
        onClick={() => void openSelectedDocument()}
        aria-label={t.newTabTooltip}
        title={t.newTabTooltip}
        className="grid size-6 shrink-0 place-items-center rounded-md text-muted-foreground hover:bg-background/80 hover:text-foreground"
      >
        <Plus className="size-3.5" />
      </button>
    </div>
  );
}
