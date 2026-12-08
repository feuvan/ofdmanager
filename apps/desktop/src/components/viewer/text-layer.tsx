import { useEffect, useMemo, useRef, useState } from "react";

import { getPageText, type PageTextDto } from "@/lib/tauri";
import { useViewerStore } from "@/stores/viewer-store";

const textCache = new Map<string, PageTextDto>();

interface TextLayerProps {
  filePath: string;
  pageIndex: number;
  widthMm: number;
  heightMm: number;
  scale: number;
}

const CSS_DPI = 96;
const MM_PER_INCH = 25.4;

export function TextLayer({
  filePath,
  pageIndex,
  widthMm,
  heightMm,
  scale,
}: TextLayerProps) {
  const searchHits = useViewerStore((state) => state.searchHits);
  const activeHitIndex = useViewerStore((state) => state.activeHitIndex);
  const cacheKey = `${filePath}::${pageIndex}`;
  const [pageText, setPageText] = useState<PageTextDto | null>(
    () => textCache.get(cacheKey) ?? null,
  );
  const activeHighlightRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const cached = textCache.get(cacheKey);
    if (cached) {
      setPageText(cached);
      return;
    }
    let cancelled = false;
    setPageText(null);
    void getPageText(pageIndex)
      .then((dto) => {
        if (!cancelled) {
          if (textCache.size > 64) {
            textCache.clear();
          }
          textCache.set(cacheKey, dto);
          setPageText(dto);
        }
      })
      .catch(() => {
        // Best-effort overlay: image rendering remains unaffected.
      });
    return () => {
      cancelled = true;
    };
  }, [cacheKey, pageIndex]);

  const pageHighlights = useMemo(() => {
    const list: { key: string; active: boolean; x: number; y: number; w: number; h: number }[] =
      [];
    searchHits.forEach((hit, hitIdx) => {
      if (hit.pageIndex !== pageIndex) {
        return;
      }
      hit.rects.forEach((rect, rectIdx) => {
        list.push({
          key: `${hitIdx}-${rectIdx}`,
          active: hitIdx === activeHitIndex,
          ...rect,
        });
      });
    });
    return list;
  }, [searchHits, activeHitIndex, pageIndex]);

  useEffect(() => {
    activeHighlightRef.current?.scrollIntoView({
      behavior: "smooth",
      block: "center",
      inline: "center",
    });
  }, [activeHitIndex, pageIndex]);

  const pxPerMm = (CSS_DPI / MM_PER_INCH) * scale;

  return (
    <div
      className="ofd-text-layer pointer-events-auto absolute inset-0 overflow-hidden"
      aria-label="页面可选中文本层"
    >
      {/* Search highlight boxes beneath the transparent text spans */}
      {pageHighlights.map((hl) => (
        <div
          key={hl.key}
          ref={hl.active ? activeHighlightRef : undefined}
          className={
            hl.active
              ? "pointer-events-none absolute rounded-[2px] bg-amber-400/55 ring-1 ring-amber-500"
              : "pointer-events-none absolute rounded-[2px] bg-yellow-300/45"
          }
          style={{
            left: `${(hl.x / widthMm) * 100}%`,
            top: `${(hl.y / heightMm) * 100}%`,
            width: `${(hl.w / widthMm) * 100}%`,
            height: `${(hl.h / heightMm) * 100}%`,
          }}
        />
      ))}

      {/* Transparent 1:1 selectable text spans */}
      {pageText?.spans.map((span, idx) => {
        const fontPx = Math.max(4, span.fontSizeMm * pxPerMm);
        return (
          <span
            key={idx}
            className="absolute leading-none whitespace-pre text-transparent select-text selection:bg-blue-500/30"
            style={{
              left: `${(span.x / widthMm) * 100}%`,
              top: `${(span.y / heightMm) * 100}%`,
              width: `${(span.w / widthMm) * 100}%`,
              height: `${(span.h / heightMm) * 100}%`,
              fontSize: `${fontPx}px`,
              writingMode: span.vertical ? "vertical-rl" : "horizontal-tb",
            }}
          >
            {span.text}
          </span>
        );
      })}
    </div>
  );
}
