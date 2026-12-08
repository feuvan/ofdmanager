import { useEffect, useRef } from "react";
import {
  CaseSensitive,
  ChevronDown,
  ChevronUp,
  LoaderCircle,
  Search,
  X,
} from "lucide-react";

import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { useViewerStore } from "@/stores/viewer-store";

export function SearchBar() {
  const searchOpen = useViewerStore((state) => state.searchOpen);
  const searchQuery = useViewerStore((state) => state.searchQuery);
  const searchCaseSensitive = useViewerStore(
    (state) => state.searchCaseSensitive,
  );
  const searching = useViewerStore((state) => state.searching);
  const searchHits = useViewerStore((state) => state.searchHits);
  const activeHitIndex = useViewerStore((state) => state.activeHitIndex);
  const setSearchQuery = useViewerStore((state) => state.setSearchQuery);
  const toggleSearchCaseSensitive = useViewerStore(
    (state) => state.toggleSearchCaseSensitive,
  );
  const runSearch = useViewerStore((state) => state.runSearch);
  const nextSearchHit = useViewerStore((state) => state.nextSearchHit);
  const prevSearchHit = useViewerStore((state) => state.prevSearchHit);
  const closeSearch = useViewerStore((state) => state.closeSearch);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (searchOpen) {
      requestAnimationFrame(() => {
        inputRef.current?.focus();
        inputRef.current?.select();
      });
    }
  }, [searchOpen]);

  useEffect(() => {
    if (!searchOpen) {
      return;
    }
    const timer = window.setTimeout(() => {
      void runSearch(searchQuery);
    }, 180);
    return () => window.clearTimeout(timer);
  }, [searchOpen, searchQuery, runSearch]);

  if (!searchOpen) {
    return null;
  }

  return (
    <div
      role="search"
      aria-label="文档内查找"
      className="absolute top-4 right-5 z-30 flex items-center gap-1 rounded-xl border border-border/85 bg-background/95 p-1.5 shadow-[0_10px_34px_rgba(20,24,32,0.16)] backdrop-blur-xl"
    >
      <Search className="ml-1.5 size-3.5 shrink-0 text-muted-foreground" />
      <input
        ref={inputRef}
        value={searchQuery}
        onChange={(e) => setSearchQuery(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            if (e.shiftKey) {
              prevSearchHit();
            } else {
              nextSearchHit();
            }
          } else if (e.key === "Escape") {
            e.preventDefault();
            closeSearch();
          }
        }}
        placeholder="查找文本..."
        aria-label="查找关键词"
        className="h-7 w-44 bg-transparent px-1.5 text-xs outline-none placeholder:text-muted-foreground/70"
      />

      <span className="min-w-[46px] text-center text-[11px] text-muted-foreground tabular-nums">
        {searching ? (
          <LoaderCircle className="mx-auto size-3.5 animate-spin" />
        ) : searchQuery.trim() === "" ? (
          ""
        ) : searchHits.length > 0 ? (
          `${activeHitIndex + 1} / ${searchHits.length}`
        ) : (
          "0 / 0"
        )}
      </span>

      <Button
        variant="ghost"
        size="icon-sm"
        onClick={toggleSearchCaseSensitive}
        aria-label="区分大小写"
        aria-pressed={searchCaseSensitive}
        title="区分大小写"
        className={cn(searchCaseSensitive && "bg-accent text-foreground")}
      >
        <CaseSensitive />
      </Button>
      <Button
        variant="ghost"
        size="icon-sm"
        onClick={prevSearchHit}
        disabled={searchHits.length === 0}
        aria-label="上一个匹配"
        title="上一个 (Shift+Enter)"
      >
        <ChevronUp />
      </Button>
      <Button
        variant="ghost"
        size="icon-sm"
        onClick={nextSearchHit}
        disabled={searchHits.length === 0}
        aria-label="下一个匹配"
        title="下一个 (Enter)"
      >
        <ChevronDown />
      </Button>
      <Button
        variant="ghost"
        size="icon-sm"
        onClick={closeSearch}
        aria-label="关闭查找"
        title="关闭 (Esc)"
      >
        <X />
      </Button>
    </div>
  );
}
