import { useEffect, useRef, useState } from "react";

import type { OfdWebSession } from "../engine";
import type { PageSummary, RectMm } from "../types";

interface PageCanvasProps {
  session: OfdWebSession;
  page: PageSummary;
  zoom: number;
  renderRevision: number;
  highlightRects: RectMm[];
  onVisible?: (pageIndex: number) => void;
  registerElement?: (pageIndex: number, el: HTMLDivElement | null) => void;
}

const CSS_DPI = 96;

export function PageCanvas({
  session,
  page,
  zoom,
  renderRevision,
  highlightRects,
  onVisible,
  registerElement,
}: PageCanvasProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [inView, setInView] = useState(page.index < 2);
  const [renderError, setRenderError] = useState<string | null>(null);

  const cssWidth = Math.max(120, Math.round((page.widthMm / 25.4) * CSS_DPI * zoom));
  const cssHeight = Math.max(120, Math.round((page.heightMm / 25.4) * CSS_DPI * zoom));

  useEffect(() => {
    registerElement?.(page.index, containerRef.current);
    return () => registerElement?.(page.index, null);
  }, [page.index, registerElement]);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;

    const loadObserver = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting) {
            setInView(true);
          }
        }
      },
      { rootMargin: "400px 0px" },
    );
    loadObserver.observe(el);

    const activeObserver = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting && entry.intersectionRatio >= 0.35) {
            onVisible?.(page.index);
          }
        }
      },
      { threshold: [0.35, 0.6] },
    );
    activeObserver.observe(el);

    return () => {
      loadObserver.disconnect();
      activeObserver.disconnect();
    };
  }, [page.index, onVisible]);

  useEffect(() => {
    if (!inView) return;
    let cancelled = false;

    const rafId = window.requestAnimationFrame(() => {
      if (cancelled) return;
      const canvas = canvasRef.current;
      if (!canvas) return;
      try {
        const dpr = Math.min(window.devicePixelRatio || 1, 2);
        const targetDpi = Math.min(300, Math.max(72, Math.round(CSS_DPI * zoom * dpr)));
        const rendered = session.render_page_rgba(page.index, targetDpi);
        const w = rendered.width;
        const h = rendered.height;
        const rgba = rendered.take_rgba();

        if (cancelled) return;
        canvas.width = w;
        canvas.height = h;
        const ctx = canvas.getContext("2d");
        if (!ctx) return;
        const clamped = new Uint8ClampedArray(rgba.length);
        clamped.set(rgba);
        ctx.putImageData(new ImageData(clamped, w, h), 0, 0);
        setRenderError(null);
      } catch (err) {
        if (!cancelled) {
          setRenderError(err instanceof Error ? err.message : String(err));
        }
      }
    });

    return () => {
      cancelled = true;
      window.cancelAnimationFrame(rafId);
    };
  }, [inView, session, page.index, zoom, renderRevision]);

  return (
    <div
      ref={containerRef}
      data-page-index={page.index}
      className="flex flex-col items-center"
    >
      <div
        className="ofd-page-shadow relative overflow-hidden rounded-[2px] bg-white transition-shadow"
        style={{ width: `${cssWidth}px`, height: `${cssHeight}px` }}
      >
        <canvas
          ref={canvasRef}
          className="block h-full w-full"
          style={{ width: `${cssWidth}px`, height: `${cssHeight}px` }}
        />

        {highlightRects.length > 0 && (
          <div className="pointer-events-none absolute inset-0">
            {highlightRects.map((rect, idx) => (
              <div
                key={idx}
                className="absolute rounded-[2px] bg-amber-300/45 ring-1 ring-amber-500/70"
                style={{
                  left: `${(rect.x / page.widthMm) * 100}%`,
                  top: `${(rect.y / page.heightMm) * 100}%`,
                  width: `${Math.max((rect.w / page.widthMm) * 100, 0.8)}%`,
                  height: `${Math.max((rect.h / page.heightMm) * 100, 0.8)}%`,
                }}
              />
            ))}
          </div>
        )}

        {renderError && (
          <div className="absolute inset-0 flex items-center justify-center bg-red-50/95 p-4 text-center text-xs text-red-700">
            {renderError}
          </div>
        )}
      </div>
      <div className="mt-2 text-xs text-stone-500 dark:text-stone-400">
        第 {page.index + 1} 页 · {Math.round(page.widthMm)} × {Math.round(page.heightMm)} mm
      </div>
    </div>
  );
}
