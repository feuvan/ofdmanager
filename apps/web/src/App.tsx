import {
  Check,
  Copy,
  Download,
  FileDown,
  FileText,
  FolderOpen,
  Github,
  Image as ImageIcon,
  Loader2,
  Lock,
  Moon,
  PanelLeft,
  ShieldAlert,
  ShieldCheck,
  ShieldQuestion,
  Sparkles,
  Sun,
  Type,
  Upload,
  X,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { PageCanvas } from "./components/PageCanvas";
import { Sidebar, type SidebarTab } from "./components/Sidebar";
import { SignaturePanel } from "./components/SignaturePanel";
import {
  OfdWebSession,
  SAMPLE_DOCS,
  downloadBytes,
  ensureWasmReady,
  fetchSampleOfd,
  formatBytes,
  loadFallbackFonts,
} from "./engine";
import type {
  DocSummary,
  PageText,
  RectMm,
  SearchHit,
  SignatureReport,
} from "./types";

const REPO_URL = "https://github.com/feuvan/ofdmanager";
const RELEASES_URL = "https://github.com/feuvan/ofdmanager/releases/latest";

export default function App() {
  const [dark, setDark] = useState<boolean>(() => {
    if (typeof window === "undefined") return false;
    return window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? false;
  });
  const [wasmVersion, setWasmVersion] = useState<string | null>(null);
  const [fileName, setFileName] = useState<string>("");
  const [fileSize, setFileSize] = useState<number>(0);
  const [session, setSession] = useState<OfdWebSession | null>(null);
  const [summary, setSummary] = useState<DocSummary | null>(null);
  const [reports, setReports] = useState<SignatureReport[]>([]);
  const [renderRevision, setRenderRevision] = useState<number>(0);

  const [zoom, setZoom] = useState<number>(1.0);
  const [activePage, setActivePage] = useState<number>(0);
  const [sidebarOpen, setSidebarOpen] = useState<boolean>(true);
  const [sidebarTab, setSidebarTab] = useState<SidebarTab>("pages");
  const [sigPanelOpen, setSigPanelOpen] = useState<boolean>(false);

  const [searchQuery, setSearchQuery] = useState<string>("");
  const [searchCaseSensitive, setSearchCaseSensitive] = useState<boolean>(false);
  const [searchHits, setSearchHits] = useState<SearchHit[]>([]);

  const [loadingLabel, setLoadingLabel] = useState<string | null>(null);
  const [fontNotice, setFontNotice] = useState<string | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [dragActive, setDragActive] = useState<boolean>(false);
  const [busyAction, setBusyAction] = useState<boolean>(false);

  const [textModal, setTextModal] = useState<PageText | null>(null);
  const [copiedText, setCopiedText] = useState<boolean>(false);

  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const pageElementsRef = useRef<Map<number, HTMLDivElement>>(new Map());
  const sessionRef = useRef<OfdWebSession | null>(null);
  const fontsInjectedRef = useRef<boolean>(false);

  useEffect(() => {
    document.documentElement.classList.toggle("dark", dark);
  }, [dark]);

  useEffect(() => {
    void ensureWasmReady()
      .then((ver) => setWasmVersion(ver))
      .catch((err) =>
        setErrorMsg(
          `WebAssembly 引擎初始化失败：${err instanceof Error ? err.message : String(err)}`,
        ),
      );
  }, []);

  useEffect(() => {
    return () => {
      sessionRef.current?.free();
      sessionRef.current = null;
    };
  }, []);

  const showToast = useCallback((msg: string) => {
    setToast(msg);
    window.setTimeout(() => {
      setToast((cur) => (cur === msg ? null : cur));
    }, 3200);
  }, []);

  const ensureFontsInjected = useCallback(
    async (targetSession: OfdWebSession): Promise<boolean> => {
      if (fontsInjectedRef.current && sessionRef.current === targetSession) {
        return true;
      }
      setFontNotice("正在按需加载 SIL OFL 思源中文字体（首次加载后浏览器自动缓存）…");
      const fonts = await loadFallbackFonts((label) => setFontNotice(label));
      setFontNotice(null);
      if (sessionRef.current !== targetSession) {
        return false;
      }
      if (fonts.length > 0) {
        for (const f of fonts) {
          targetSession.add_fallback_font(f);
        }
        fontsInjectedRef.current = true;
        const nextSummary = JSON.parse(targetSession.summary_json()) as DocSummary;
        setSummary(nextSummary);
        setRenderRevision((r) => r + 1);
        return true;
      }
      return false;
    },
    [],
  );

  const openOfdBytes = useCallback(
    async (bytes: Uint8Array, name: string) => {
      setErrorMsg(null);
      setLoadingLabel(`正在本地解析 ${name}…`);
      try {
        const ver = await ensureWasmReady();
        setWasmVersion(ver);

        const prev = sessionRef.current;
        const nextSession = new OfdWebSession(bytes);
        sessionRef.current = nextSession;
        fontsInjectedRef.current = false;
        prev?.free();

        const nextSummary = JSON.parse(nextSession.summary_json()) as DocSummary;
        const nextReports = JSON.parse(
          nextSession.verify_json(),
        ) as SignatureReport[];

        setSession(nextSession);
        setSummary(nextSummary);
        setReports(nextReports);
        setFileName(name);
        setFileSize(bytes.byteLength);
        setActivePage(0);
        setSearchQuery("");
        setSearchHits([]);
        setTextModal(null);
        setRenderRevision((r) => r + 1);

        // Auto-open signature panel when document contains signatures.
        setSigPanelOpen(nextReports.length > 0);
        setLoadingLabel(null);

        // Lazy-load OFL CJK fallback fonts if document references non-embedded fonts.
        if (nextSummary.needsFallbackFonts) {
          void ensureFontsInjected(nextSession);
        }
      } catch (err) {
        setLoadingLabel(null);
        setErrorMsg(err instanceof Error ? err.message : String(err));
      }
    },
    [ensureFontsInjected],
  );

  const handleOpenFile = useCallback(
    async (file: File | undefined) => {
      if (!file) return;
      const bytes = new Uint8Array(await file.arrayBuffer());
      await openOfdBytes(bytes, file.name);
    },
    [openOfdBytes],
  );

  const handleOpenSample = useCallback(
    async (sampleFileName: string, label: string) => {
      setErrorMsg(null);
      setLoadingLabel(`正在获取示例：${label}…`);
      try {
        const bytes = await fetchSampleOfd(sampleFileName);
        await openOfdBytes(bytes, sampleFileName);
      } catch (err) {
        setLoadingLabel(null);
        setErrorMsg(err instanceof Error ? err.message : String(err));
      }
    },
    [openOfdBytes],
  );

  // Full-text search via WASM
  useEffect(() => {
    if (!session || !searchQuery.trim()) {
      setSearchHits([]);
      return;
    }
    const timer = window.setTimeout(() => {
      try {
        const raw = session.search_json(searchQuery, searchCaseSensitive);
        setSearchHits(JSON.parse(raw) as SearchHit[]);
      } catch {
        setSearchHits([]);
      }
    }, 150);
    return () => window.clearTimeout(timer);
  }, [session, searchQuery, searchCaseSensitive, renderRevision]);

  const highlightsByPage = useMemo(() => {
    const map = new Map<number, RectMm[]>();
    for (const hit of searchHits) {
      const list = map.get(hit.pageIndex) ?? [];
      list.push(...hit.rects);
      map.set(hit.pageIndex, list);
    }
    return map;
  }, [searchHits]);

  const registerPageEl = useCallback(
    (pageIndex: number, el: HTMLDivElement | null) => {
      if (el) {
        pageElementsRef.current.set(pageIndex, el);
      } else {
        pageElementsRef.current.delete(pageIndex);
      }
    },
    [],
  );

  const handleJumpPage = useCallback((pageIndex: number) => {
    setActivePage(pageIndex);
    const el = pageElementsRef.current.get(pageIndex);
    el?.scrollIntoView({ behavior: "smooth", block: "start" });
  }, []);

  const handleSelectView = useCallback(
    (docIndex: number, versionId: string | null) => {
      if (!session) return;
      try {
        const raw = session.select_view(docIndex, versionId ?? undefined);
        const nextSummary = JSON.parse(raw) as DocSummary;
        const nextReports = JSON.parse(
          session.verify_json(),
        ) as SignatureReport[];
        setSummary(nextSummary);
        setReports(nextReports);
        setActivePage(0);
        setRenderRevision((r) => r + 1);
      } catch (err) {
        setErrorMsg(err instanceof Error ? err.message : String(err));
      }
    },
    [session],
  );

  const handleImportCa = useCallback(
    (bytes: Uint8Array, name: string) => {
      if (!session) return;
      const added = session.add_trust_anchors(bytes);
      if (added === 0) {
        showToast(`未在 ${name} 中识别到有效的 X.509 证书`);
        return;
      }
      setSummary(JSON.parse(session.summary_json()) as DocSummary);
      setReports(JSON.parse(session.verify_json()) as SignatureReport[]);
      showToast(`已导入 ${added} 张 CA 证书，并重新完成验签`);
    },
    [session, showToast],
  );

  const handleImportCrl = useCallback(
    (bytes: Uint8Array, name: string) => {
      if (!session) return;
      const added = session.add_crls(bytes);
      if (added === 0) {
        showToast(`未在 ${name} 中识别到有效的 CRL 文件`);
        return;
      }
      setSummary(JSON.parse(session.summary_json()) as DocSummary);
      setReports(JSON.parse(session.verify_json()) as SignatureReport[]);
      showToast(`已导入 ${added} 份 CRL 吊销列表，并重新完成验签`);
    },
    [session, showToast],
  );

  const handleExportPdf = useCallback(async () => {
    if (!session) return;
    setBusyAction(true);
    try {
      await ensureFontsInjected(session);
      const pdfBytes = session.export_pdf(150, true);
      const stem = fileName.replace(/\.ofd$/i, "") || "document";
      downloadBytes(pdfBytes, `${stem}.pdf`, "application/pdf");
      showToast("已导出可检索 PDF");
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyAction(false);
    }
  }, [session, fileName, ensureFontsInjected, showToast]);

  const handleExportPagePng = useCallback(async () => {
    if (!session) return;
    setBusyAction(true);
    try {
      const rendered = session.render_page_rgba(activePage, 300);
      const w = rendered.width;
      const h = rendered.height;
      const rgba = rendered.take_rgba();
      const canvas = document.createElement("canvas");
      canvas.width = w;
      canvas.height = h;
      const ctx = canvas.getContext("2d");
      if (!ctx) throw new Error("Canvas 2D 不可用");
      const clamped = new Uint8ClampedArray(rgba.length);
      clamped.set(rgba);
      ctx.putImageData(new ImageData(clamped, w, h), 0, 0);
      const blob = await new Promise<Blob | null>((resolve) =>
        canvas.toBlob(resolve, "image/png"),
      );
      if (!blob) throw new Error("PNG 编码失败");
      const bytes = new Uint8Array(await blob.arrayBuffer());
      const stem = fileName.replace(/\.ofd$/i, "") || "document";
      downloadBytes(bytes, `${stem}-p${activePage + 1}-300dpi.png`, "image/png");
      showToast(`已导出第 ${activePage + 1} 页 300 DPI PNG`);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyAction(false);
    }
  }, [session, activePage, fileName, showToast]);

  const handleExportReport = useCallback(
    async (format: "json" | "pdf") => {
      if (!session) return;
      setBusyAction(true);
      try {
        if (format === "pdf") {
          const ok = await ensureFontsInjected(session);
          if (!ok) {
            throw new Error("无法加载离线中文字体，请改用 JSON 报告导出");
          }
        }
        const bytes = session.export_verification_report(
          fileName || "document.ofd",
          format,
        );
        const stem = fileName.replace(/\.ofd$/i, "") || "document";
        downloadBytes(
          bytes,
          `${stem}-verify-report.${format}`,
          format === "json" ? "application/json" : "application/pdf",
        );
        showToast(`已导出 ${format.toUpperCase()} 验签报告`);
      } catch (err) {
        setErrorMsg(err instanceof Error ? err.message : String(err));
      } finally {
        setBusyAction(false);
      }
    },
    [session, fileName, ensureFontsInjected, showToast],
  );

  const handleExtractPageText = useCallback(() => {
    if (!session) return;
    try {
      const raw = session.page_text_json(activePage);
      setTextModal(JSON.parse(raw) as PageText);
      setCopiedText(false);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  }, [session, activePage]);

  const handleDownloadAttachment = useCallback(
    (id: string, name: string) => {
      if (!session) return;
      try {
        const bytes = session.attachment_bytes(id);
        downloadBytes(bytes, name || `attachment-${id}`, "application/octet-stream");
        showToast(`已提取附件：${name}`);
      } catch (err) {
        setErrorMsg(err instanceof Error ? err.message : String(err));
      }
    },
    [session, showToast],
  );

  // Keyboard shortcuts
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "o") {
        e.preventDefault();
        fileInputRef.current?.click();
      } else if (
        session &&
        (e.metaKey || e.ctrlKey) &&
        e.key.toLowerCase() === "f"
      ) {
        e.preventDefault();
        setSidebarOpen(true);
        setSidebarTab("search");
      } else if (session && (e.key === "=" || e.key === "+") && (e.metaKey || e.ctrlKey)) {
        e.preventDefault();
        setZoom((z) => Math.min(2.5, Number((z + 0.15).toFixed(2))));
      } else if (session && e.key === "-" && (e.metaKey || e.ctrlKey)) {
        e.preventDefault();
        setZoom((z) => Math.max(0.5, Number((z - 0.15).toFixed(2))));
      } else if (session && e.key === "0" && (e.metaKey || e.ctrlKey)) {
        e.preventDefault();
        setZoom(1.0);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [session]);

  const sigBadgeState = useMemo(() => {
    if (reports.length === 0) return "none" as const;
    const anyBad = reports.some(
      (r) =>
        !r.integrityOk ||
        r.cryptoStatus !== "verified" ||
        r.trustStatus === "certRevoked" ||
        r.trustStatus === "certInvalid",
    );
    if (anyBad) return "invalid" as const;
    const allTrusted = reports.every((r) => r.trustStatus === "trusted");
    return allTrusted ? ("trusted" as const) : ("warn" as const);
  }, [reports]);

  return (
    <div
      className="flex h-full flex-col bg-[#f3f1ec] text-stone-900 dark:bg-stone-950 dark:text-stone-100"
      onDragOver={(e) => {
        e.preventDefault();
        setDragActive(true);
      }}
      onDragLeave={(e) => {
        if (e.currentTarget === e.target) {
          setDragActive(false);
        }
      }}
      onDrop={(e) => {
        e.preventDefault();
        setDragActive(false);
        const dropped = e.dataTransfer.files?.[0];
        if (dropped) {
          void handleOpenFile(dropped);
        }
      }}
    >
      <input
        ref={fileInputRef}
        type="file"
        accept=".ofd"
        className="hidden"
        onChange={(e) => {
          void handleOpenFile(e.target.files?.[0]);
          e.target.value = "";
        }}
      />

      {/* Top Toolbar */}
      <header className="flex h-13 shrink-0 items-center justify-between gap-2 border-b border-stone-200/90 bg-white/95 px-3 backdrop-blur dark:border-stone-800 dark:bg-stone-900/95">
        <div className="flex min-w-0 items-center gap-2">
          {session && (
            <button
              type="button"
              onClick={() => setSidebarOpen((v) => !v)}
              className="rounded-lg p-1.5 text-stone-600 hover:bg-stone-100 dark:text-stone-300 dark:hover:bg-stone-800"
              title="切换侧边栏"
            >
              <PanelLeft className="h-4 w-4" />
            </button>
          )}
          <div className="flex items-center gap-2">
            <img
              src={`${import.meta.env.BASE_URL}favicon.svg`}
              alt=""
              className="h-6 w-6 rounded-md"
            />
            <span className="text-sm font-semibold tracking-tight">
              OFD Manager
            </span>
            <span className="hidden rounded-full bg-stone-100 px-2 py-0.5 font-mono text-[10px] font-medium text-stone-600 sm:inline-block dark:bg-stone-800 dark:text-stone-300">
              WASM {wasmVersion ? `v${wasmVersion}` : ""}
            </span>
          </div>

          {session && fileName && (
            <div className="ml-2 hidden min-w-0 items-center gap-1.5 border-l border-stone-200 pl-3 text-xs text-stone-600 md:flex dark:border-stone-800 dark:text-stone-400">
              <FileText className="h-3.5 w-3.5 shrink-0" />
              <span className="max-w-[200px] truncate font-medium text-stone-800 dark:text-stone-200">
                {fileName}
              </span>
              <span className="shrink-0 text-[11px] text-stone-400">
                ({formatBytes(fileSize)})
              </span>
            </div>
          )}
        </div>

        {/* Center controls when document is open */}
        {session && summary && (
          <div className="flex items-center gap-1">
            <button
              type="button"
              onClick={() =>
                setZoom((z) => Math.max(0.5, Number((z - 0.15).toFixed(2))))
              }
              className="rounded-md p-1.5 text-stone-600 hover:bg-stone-100 dark:text-stone-300 dark:hover:bg-stone-800"
              title="缩小"
            >
              <ZoomOut className="h-4 w-4" />
            </button>
            <button
              type="button"
              onClick={() => setZoom(1.0)}
              className="min-w-[50px] rounded-md px-1.5 py-1 text-center font-mono text-xs text-stone-700 hover:bg-stone-100 dark:text-stone-200 dark:hover:bg-stone-800"
              title="重置为 100%"
            >
              {Math.round(zoom * 100)}%
            </button>
            <button
              type="button"
              onClick={() =>
                setZoom((z) => Math.min(2.5, Number((z + 0.15).toFixed(2))))
              }
              className="rounded-md p-1.5 text-stone-600 hover:bg-stone-100 dark:text-stone-300 dark:hover:bg-stone-800"
              title="放大"
            >
              <ZoomIn className="h-4 w-4" />
            </button>

            <span className="mx-1 hidden h-4 w-px bg-stone-200 sm:inline-block dark:bg-stone-700" />
            <span className="hidden font-mono text-xs text-stone-500 sm:inline-block dark:text-stone-400">
              {activePage + 1} / {summary.pages.length}
            </span>
          </div>
        )}

        {/* Right actions */}
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={() => fileInputRef.current?.click()}
            className="inline-flex items-center gap-1.5 rounded-lg bg-stone-900 px-2.5 py-1.5 text-xs font-medium text-white hover:bg-stone-800 dark:bg-stone-100 dark:text-stone-900 dark:hover:bg-stone-200"
          >
            <FolderOpen className="h-3.5 w-3.5" />
            <span>打开 OFD</span>
          </button>

          {session && (
            <>
              <button
                type="button"
                onClick={handleExtractPageText}
                className="hidden items-center gap-1 rounded-lg border border-stone-200 px-2.5 py-1.5 text-xs font-medium text-stone-700 hover:bg-stone-100 lg:inline-flex dark:border-stone-700 dark:text-stone-200 dark:hover:bg-stone-800"
                title="提取当前页文字"
              >
                <Type className="h-3.5 w-3.5" />
                文字
              </button>
              <button
                type="button"
                disabled={busyAction}
                onClick={() => void handleExportPagePng()}
                className="hidden items-center gap-1 rounded-lg border border-stone-200 px-2.5 py-1.5 text-xs font-medium text-stone-700 hover:bg-stone-100 disabled:opacity-50 lg:inline-flex dark:border-stone-700 dark:text-stone-200 dark:hover:bg-stone-800"
                title="导出当前页 300 DPI PNG"
              >
                <ImageIcon className="h-3.5 w-3.5" />
                PNG
              </button>
              <button
                type="button"
                disabled={busyAction}
                onClick={() => void handleExportPdf()}
                className="hidden items-center gap-1 rounded-lg border border-stone-200 px-2.5 py-1.5 text-xs font-medium text-stone-700 hover:bg-stone-100 disabled:opacity-50 sm:inline-flex dark:border-stone-700 dark:text-stone-200 dark:hover:bg-stone-800"
                title="导出可检索 PDF"
              >
                <FileDown className="h-3.5 w-3.5" />
                PDF
              </button>

              <button
                type="button"
                onClick={() => setSigPanelOpen((v) => !v)}
                className={`inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-xs font-medium transition-colors ${
                  sigBadgeState === "trusted"
                    ? "border-emerald-300 bg-emerald-50 text-emerald-800 hover:bg-emerald-100 dark:border-emerald-800 dark:bg-emerald-950/60 dark:text-emerald-300"
                    : sigBadgeState === "warn"
                      ? "border-amber-300 bg-amber-50 text-amber-800 hover:bg-amber-100 dark:border-amber-800 dark:bg-amber-950/60 dark:text-amber-300"
                      : sigBadgeState === "invalid"
                        ? "border-red-300 bg-red-50 text-red-800 hover:bg-red-100 dark:border-red-800 dark:bg-red-950/60 dark:text-red-300"
                        : "border-stone-200 text-stone-700 hover:bg-stone-100 dark:border-stone-700 dark:text-stone-200 dark:hover:bg-stone-800"
                }`}
              >
                {sigBadgeState === "trusted" ? (
                  <ShieldCheck className="h-3.5 w-3.5" />
                ) : sigBadgeState === "warn" ? (
                  <ShieldQuestion className="h-3.5 w-3.5" />
                ) : sigBadgeState === "invalid" ? (
                  <ShieldAlert className="h-3.5 w-3.5" />
                ) : (
                  <ShieldCheck className="h-3.5 w-3.5 opacity-60" />
                )}
                <span>验签{reports.length > 0 ? ` (${reports.length})` : ""}</span>
              </button>
            </>
          )}

          <a
            href={RELEASES_URL}
            target="_blank"
            rel="noreferrer"
            className="hidden items-center gap-1 rounded-lg border border-stone-200 px-2.5 py-1.5 text-xs font-medium text-stone-700 hover:bg-stone-100 xl:inline-flex dark:border-stone-700 dark:text-stone-200 dark:hover:bg-stone-800"
            title="下载 macOS / Windows / Linux 桌面客户端"
          >
            <Download className="h-3.5 w-3.5" />
            桌面版
          </a>

          <a
            href={REPO_URL}
            target="_blank"
            rel="noreferrer"
            className="rounded-lg p-1.5 text-stone-600 hover:bg-stone-100 dark:text-stone-300 dark:hover:bg-stone-800"
            title="GitHub 仓库"
          >
            <Github className="h-4 w-4" />
          </a>

          <button
            type="button"
            onClick={() => setDark((d) => !d)}
            className="rounded-lg p-1.5 text-stone-600 hover:bg-stone-100 dark:text-stone-300 dark:hover:bg-stone-800"
            title="切换浅色/深色模式"
          >
            {dark ? <Sun className="h-4 w-4" /> : <Moon className="h-4 w-4" />}
          </button>
        </div>
      </header>

      {/* Banners (error / lazy font notice) */}
      {errorMsg && (
        <div className="flex items-center justify-between gap-2 bg-red-600 px-4 py-2 text-xs text-white">
          <span>{errorMsg}</span>
          <button
            type="button"
            onClick={() => setErrorMsg(null)}
            className="rounded p-0.5 hover:bg-white/20"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      )}

      {fontNotice && (
        <div className="flex items-center justify-center gap-2 border-b border-sky-200 bg-sky-50 px-4 py-1.5 text-xs text-sky-900 dark:border-sky-900/60 dark:bg-sky-950/60 dark:text-sky-200">
          <Loader2 className="h-3.5 w-3.5 animate-spin" />
          <span>{fontNotice}</span>
        </div>
      )}

      {/* Main Content */}
      {!session || !summary ? (
        <main className="flex flex-1 flex-col items-center justify-center overflow-y-auto px-4 py-10">
          <div className="w-full max-w-3xl space-y-8">
            {/* Hero */}
            <div className="text-center">
              <div className="mb-3 inline-flex items-center gap-1.5 rounded-full border border-emerald-200 bg-emerald-50 px-3 py-1 text-xs font-medium text-emerald-800 dark:border-emerald-900/60 dark:bg-emerald-950/60 dark:text-emerald-300">
                <Lock className="h-3.5 w-3.5" />
                100% 浏览器本地 WebAssembly 离线解析 · 文件绝不上传服务器
              </div>
              <h1 className="text-3xl font-bold tracking-tight text-stone-900 sm:text-4xl dark:text-stone-50">
                OFD Manager Web
              </h1>
              <p className="mx-auto mt-3 max-w-xl text-sm leading-relaxed text-stone-600 dark:text-stone-400">
                基于纯 Rust <code className="rounded bg-stone-200/70 px-1 py-0.5 text-xs dark:bg-stone-800">ofd-core</code> 引擎编译为 WebAssembly，直接在浏览器内完成 GB/T 33190 版式渲染、SM2/RSA 四层国密电子签章校验与可检索 PDF 导出。
              </p>
            </div>

            {/* Dropzone */}
            <div
              onClick={() => fileInputRef.current?.click()}
              className="group cursor-pointer rounded-2xl border-2 border-dashed border-stone-300 bg-white/90 p-10 text-center transition-all hover:border-stone-500 hover:bg-white dark:border-stone-700 dark:bg-stone-900/80 dark:hover:border-stone-500 dark:hover:bg-stone-900"
            >
              <div className="mx-auto mb-4 flex h-14 w-14 items-center justify-center rounded-2xl bg-stone-100 text-stone-700 transition-transform group-hover:scale-105 dark:bg-stone-800 dark:text-stone-200">
                <Upload className="h-6 w-6" />
              </div>
              <p className="text-base font-semibold text-stone-900 dark:text-stone-100">
                拖入任意 .ofd 文件，或点击选择本地文件
              </p>
              <p className="mt-1.5 text-xs text-stone-500 dark:text-stone-400">
                支持增值税电子发票、铁路/航空客票行程单、电子公文与多版本 OFD 档案 · 断网同样可用
              </p>
              <div className="mt-5 inline-flex items-center gap-2 rounded-lg bg-stone-900 px-4 py-2 text-xs font-medium text-white shadow-sm group-hover:bg-stone-800 dark:bg-stone-100 dark:text-stone-900 dark:group-hover:bg-stone-200">
                <FolderOpen className="h-4 w-4" />
                选择本地 OFD 文件
              </div>
            </div>

            {/* Sample docs */}
            <div>
              <div className="mb-3 flex items-center gap-1.5 text-xs font-semibold text-stone-600 dark:text-stone-400">
                <Sparkles className="h-3.5 w-3.5 text-amber-600 dark:text-amber-400" />
                没有手头文件？一键体验内置公开示例：
              </div>
              <div className="grid gap-3 sm:grid-cols-3">
                {SAMPLE_DOCS.map((sample) => (
                  <button
                    key={sample.id}
                    type="button"
                    onClick={() =>
                      void handleOpenSample(sample.fileName, sample.name)
                    }
                    className="flex flex-col justify-between rounded-xl border border-stone-200 bg-white p-4 text-left transition-all hover:-translate-y-0.5 hover:border-stone-400 hover:shadow-sm dark:border-stone-800 dark:bg-stone-900 dark:hover:border-stone-600"
                  >
                    <div>
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-xs font-semibold text-stone-900 dark:text-stone-100">
                          {sample.name}
                        </span>
                        <span className="shrink-0 rounded-full bg-stone-100 px-2 py-0.5 text-[10px] font-medium text-stone-600 dark:bg-stone-800 dark:text-stone-300">
                          {sample.badge}
                        </span>
                      </div>
                      <p className="mt-1.5 text-[11px] leading-relaxed text-stone-500 dark:text-stone-400">
                        {sample.description}
                      </p>
                    </div>
                    <div className="mt-3 font-mono text-[10px] text-stone-400">
                      {sample.fileName} →
                    </div>
                  </button>
                ))}
              </div>
            </div>

            {/* Footer CTA */}
            <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-stone-200/80 bg-white/70 px-4 py-3 text-xs text-stone-600 dark:border-stone-800 dark:bg-stone-900/60 dark:text-stone-400">
              <span>
                需要批量目录处理、macOS Quick Look 空格预览或同步国家电子政务 CA 信任库？
              </span>
              <a
                href={RELEASES_URL}
                target="_blank"
                rel="noreferrer"
                className="inline-flex items-center gap-1 font-semibold text-stone-900 underline decoration-stone-400 underline-offset-4 hover:decoration-stone-900 dark:text-stone-100"
              >
                <Download className="h-3.5 w-3.5" />
                下载桌面客户端 (macOS / Windows / Linux)
              </a>
            </div>
          </div>
        </main>
      ) : (
        <div className="relative flex min-h-0 flex-1 overflow-hidden">
          {sidebarOpen && (
            <Sidebar
              tab={sidebarTab}
              onTabChange={setSidebarTab}
              summary={summary}
              activePage={activePage}
              onJumpPage={handleJumpPage}
              searchQuery={searchQuery}
              searchCaseSensitive={searchCaseSensitive}
              searchHits={searchHits}
              onSearchQueryChange={setSearchQuery}
              onSearchCaseChange={setSearchCaseSensitive}
              onSelectView={handleSelectView}
              onDownloadAttachment={handleDownloadAttachment}
            />
          )}

          {/* Page scroll canvas */}
          <main className="flex-1 overflow-auto px-4 py-6 sm:px-8">
            <div className="mx-auto flex flex-col items-center gap-6">
              {summary.pages.map((page) => (
                <PageCanvas
                  key={`${summary.docIndex}-${summary.activeVersionId ?? "cur"}-${page.index}`}
                  session={session}
                  page={page}
                  zoom={zoom}
                  renderRevision={renderRevision}
                  highlightRects={highlightsByPage.get(page.index) ?? []}
                  onVisible={setActivePage}
                  registerElement={registerPageEl}
                />
              ))}
            </div>
          </main>

          {sigPanelOpen && (
            <SignaturePanel
              summary={summary}
              reports={reports}
              busyReport={busyAction}
              onClose={() => setSigPanelOpen(false)}
              onImportCa={handleImportCa}
              onImportCrl={handleImportCrl}
              onExportReport={(fmt) => void handleExportReport(fmt)}
            />
          )}
        </div>
      )}

      {/* Drag overlay */}
      {dragActive && (
        <div className="pointer-events-none fixed inset-0 z-50 flex items-center justify-center bg-stone-900/50 backdrop-blur-xs">
          <div className="rounded-2xl border-2 border-dashed border-white/80 bg-stone-900/90 px-10 py-8 text-center text-white shadow-2xl">
            <Upload className="mx-auto mb-2 h-8 w-8" />
            <div className="text-base font-semibold">松开即可本地离线打开 OFD</div>
          </div>
        </div>
      )}

      {/* Loading overlay */}
      {loadingLabel && (
        <div className="fixed inset-0 z-40 flex items-center justify-center bg-stone-950/35 backdrop-blur-xs">
          <div className="flex items-center gap-3 rounded-xl bg-white px-5 py-3.5 text-sm font-medium text-stone-800 shadow-xl dark:bg-stone-900 dark:text-stone-100">
            <Loader2 className="h-4 w-4 animate-spin" />
            <span>{loadingLabel}</span>
          </div>
        </div>
      )}

      {/* Text extraction modal */}
      {textModal && (
        <div className="fixed inset-0 z-40 flex items-center justify-center bg-stone-950/50 p-4 backdrop-blur-xs">
          <div className="flex max-h-[80vh] w-full max-w-2xl flex-col rounded-2xl border border-stone-200 bg-white shadow-2xl dark:border-stone-800 dark:bg-stone-900">
            <div className="flex items-center justify-between border-b border-stone-200 px-4 py-3 dark:border-stone-800">
              <div className="text-sm font-semibold">
                第 {textModal.pageIndex + 1} 页文本提取（阅读顺序）
              </div>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() => {
                    void navigator.clipboard.writeText(textModal.fullText);
                    setCopiedText(true);
                    window.setTimeout(() => setCopiedText(false), 2000);
                  }}
                  className="inline-flex items-center gap-1 rounded-md border border-stone-300 px-2.5 py-1 text-xs font-medium hover:bg-stone-100 dark:border-stone-700 dark:hover:bg-stone-800"
                >
                  {copiedText ? (
                    <>
                      <Check className="h-3.5 w-3.5 text-emerald-600" />
                      已复制
                    </>
                  ) : (
                    <>
                      <Copy className="h-3.5 w-3.5" />
                      复制全文
                    </>
                  )}
                </button>
                <button
                  type="button"
                  onClick={() => setTextModal(null)}
                  className="rounded-md p-1 text-stone-500 hover:bg-stone-100 dark:hover:bg-stone-800"
                >
                  <X className="h-4 w-4" />
                </button>
              </div>
            </div>
            <pre className="flex-1 overflow-auto p-4 font-sans text-xs leading-relaxed whitespace-pre-wrap text-stone-800 select-text dark:text-stone-200">
              {textModal.fullText || "（当前页面无可提取的文本对象）"}
            </pre>
          </div>
        </div>
      )}

      {/* Toast */}
      {toast && (
        <div className="fixed right-4 bottom-4 z-50 rounded-lg bg-stone-900 px-4 py-2.5 text-xs font-medium text-white shadow-lg dark:bg-stone-100 dark:text-stone-900">
          {toast}
        </div>
      )}
    </div>
  );
}
