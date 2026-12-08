import { create } from "zustand";

import {
  cancelExportJob,
  chooseCrlFiles,
  chooseDocument,
  chooseExportDestination,
  chooseMultipleDocuments,
  chooseOutputDirectory,
  chooseTrustAnchorFiles,
  closeDocument as closeDocumentCommand,
  exportDocumentPdf,
  exportVerificationReport,
  getTrustSyncState,
  importCrls,
  importTrustAnchors,
  listCrls,
  listTrustAnchors,
  openDocument,
  openLaunchDocument,
  printDocument,
  removeCrl,
  removeTrustAnchor,
  searchDocumentText,
  selectDocumentView,
  setTrustAutoSync,
  startBatchExport,
  syncTrustStore,
  toggleCrl,
  toggleTrustAnchor,
  verifyDocument,
  type BatchItemStatus,
  type BatchItemUpdate,
  type ConflictPolicy,
  type DocumentSummary,
  type ExportMode,
  type ExportProgress,
  type ExportResult,
  type SearchHitDto,
  type SignatureReport,
  type StoredAnchorRecord,
  type StoredCrlRecord,
  type TrustSyncRequest,
  type TrustSyncState,
  type TrustSyncSummary,
} from "@/lib/tauri";

import {
  clearUnpinnedRecents,
  loadRecentFiles,
  removeRecentFile,
  toggleRecentPin,
  upsertRecentFile,
  type RecentFileRecord,
} from "@/lib/recents";

export const MIN_ZOOM = 0.4;
export const MAX_ZOOM = 3;
export const ZOOM_STEP = 0.1;

export type FitMode = "page" | "width" | null;
export type SidebarView = "pages" | "outline";

export interface DocumentTab {
  path: string;
  fileName: string;
  pageIndex: number;
  zoom: number;
  fitMode: FitMode;
}

export function clampZoom(zoom: number) {
  return Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, zoom));
}

export interface BatchQueueItem {
  inputPath: string;
  fileName: string;
  status: BatchItemStatus;
  outputPath: string | null;
  pageCount: number | null;
  fileSize: number | null;
  error: string | null;
}

interface ViewerState {
  document: DocumentSummary | null;
  tabs: DocumentTab[];
  activeTabPath: string | null;
  recentFiles: RecentFileRecord[];
  pageIndex: number;
  zoom: number;
  fitScale: number;
  fitMode: FitMode;
  sidebarView: SidebarView;
  sidebarOpen: boolean;
  inspectorOpen: boolean;
  loading: boolean;
  draggingFiles: boolean;

  // Verification & Trust Store
  verifying: boolean;
  verification: SignatureReport[] | null;
  trustStoreOpen: boolean;
  trustAnchors: StoredAnchorRecord[];
  storedCrls: StoredCrlRecord[];
  trustSyncState: TrustSyncState | null;
  trustSyncing: boolean;
  trustSyncTarget: "all" | "roots" | "appCas" | "crls" | null;
  trustStoreNotice: string | null;

  // Search
  searchOpen: boolean;
  searchQuery: string;
  searchCaseSensitive: boolean;
  searching: boolean;
  searchHits: SearchHitDto[];
  activeHitIndex: number;

  // Single export
  exportDialogOpen: boolean;
  exporting: boolean;
  activeExportJobId: string | null;
  exportProgress: ExportProgress | null;
  exportResult: ExportResult | null;

  // Printing
  printing: boolean;

  // Batch queue workbench
  batchQueueOpen: boolean;
  batchItems: BatchQueueItem[];
  batchOutputDir: string | null;
  batchConflictPolicy: ConflictPolicy;
  batchDpi: number;
  batchSearchable: boolean;
  batchRunning: boolean;
  batchJobId: string | null;

  // Global error
  error: string | null;

  // Actions
  initialize: () => Promise<void>;
  openPath: (path: string) => Promise<void>;
  switchTab: (path: string) => Promise<void>;
  closeTab: (path: string) => Promise<void>;
  togglePinRecent: (path: string) => void;
  removeRecent: (path: string) => void;
  clearRecents: () => void;
  switchDocumentView: (
    docIndex: number,
    versionId: string | null,
  ) => Promise<void>;
  closeDocument: () => Promise<void>;
  goToPage: (pageIndex: number) => void;
  nextPage: () => void;
  previousPage: () => void;
  setZoom: (zoom: number) => void;
  setFitScale: (scale: number) => void;
  zoomIn: () => void;
  zoomOut: () => void;
  setFitMode: (mode: Exclude<FitMode, null>) => void;
  setSidebarView: (view: SidebarView) => void;
  toggleSidebar: () => void;
  toggleInspector: () => void;
  setDraggingFiles: (dragging: boolean) => void;

  // Verification & Trust Store
  verify: () => Promise<void>;
  openTrustStore: () => Promise<void>;
  closeTrustStore: () => void;
  refreshTrustAnchors: () => Promise<void>;
  importTrustAnchorFiles: () => Promise<void>;
  setTrustAnchorEnabled: (
    fingerprint: string,
    enabled: boolean,
  ) => Promise<void>;
  deleteTrustAnchor: (fingerprint: string) => Promise<void>;
  importCrlFiles: () => Promise<void>;
  setCrlEnabled: (fingerprint: string, enabled: boolean) => Promise<void>;
  deleteCrl: (fingerprint: string) => Promise<void>;
  syncOfficialTrust: (
    target: "all" | "roots" | "appCas" | "crls",
    force?: boolean,
  ) => Promise<void>;
  toggleAutoSync: (enabled: boolean) => Promise<void>;
  applyTrustSyncSummary: (summary: TrustSyncSummary) => void;
  exportReport: (format: "pdf" | "json") => Promise<void>;

  // Search
  openSearch: () => void;
  closeSearch: () => void;
  setSearchQuery: (query: string) => void;
  toggleSearchCaseSensitive: () => void;
  runSearch: (query?: string) => Promise<void>;
  nextSearchHit: () => void;
  prevSearchHit: () => void;

  // Single export & print
  openExportDialog: () => void;
  closeExportDialog: () => void;
  runExport: (options: {
    mode: ExportMode;
    dpi: number;
    quality: number;
    pageRange: string | null;
  }) => Promise<void>;
  cancelCurrentExport: () => Promise<void>;
  setExportProgress: (progress: ExportProgress) => void;
  clearExportResult: () => void;
  printCurrentDocument: () => Promise<void>;

  // Batch queue workbench
  openBatchQueue: (initialPaths?: string[]) => void;
  closeBatchQueue: () => void;
  addBatchFiles: (paths: string[]) => void;
  pickBatchFiles: () => Promise<void>;
  pickBatchOutputDir: () => Promise<void>;
  clearBatchOutputDir: () => void;
  removeBatchItem: (index: number) => void;
  clearCompletedBatchItems: () => void;
  setBatchConflictPolicy: (policy: ConflictPolicy) => void;
  setBatchDpi: (dpi: number) => void;
  setBatchSearchable: (searchable: boolean) => void;
  startBatchQueue: () => Promise<void>;
  retryFailedBatchItems: () => Promise<void>;
  cancelBatchQueue: () => Promise<void>;
  applyBatchItemUpdate: (update: BatchItemUpdate) => void;

  handleDroppedFiles: (paths: string[]) => Promise<void>;
  openSelectedDocument: () => Promise<void>;
  setError: (error: unknown) => void;
  clearError: () => void;
}

function errorMessage(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

function fileNameFromPath(path: string) {
  const parts = path.split(/[/\\]/);
  return parts[parts.length - 1] || path;
}

function ofdPaths(paths: string[]) {
  return [...new Set(paths)].filter((path) =>
    path.toLocaleLowerCase().endsWith(".ofd"),
  );
}

let operationGeneration = 0;
let searchGeneration = 0;
let jobCounter = 0;

function nextJobId(prefix: string) {
  return `${prefix}-${Date.now()}-${++jobCounter}`;
}

export const useViewerStore = create<ViewerState>((set, get) => ({
  document: null,
  tabs: [],
  activeTabPath: null,
  recentFiles: loadRecentFiles(),
  pageIndex: 0,
  zoom: 1,
  fitScale: 1,
  fitMode: "page",
  sidebarView: "pages",
  sidebarOpen: true,
  inspectorOpen: true,
  loading: false,
  draggingFiles: false,

  verifying: false,
  verification: null,
  trustStoreOpen: false,
  trustAnchors: [],
  storedCrls: [],
  trustSyncState: null,
  trustSyncing: false,
  trustSyncTarget: null,
  trustStoreNotice: null,

  searchOpen: false,
  searchQuery: "",
  searchCaseSensitive: false,
  searching: false,
  searchHits: [],
  activeHitIndex: -1,

  exportDialogOpen: false,
  exporting: false,
  activeExportJobId: null,
  exportProgress: null,
  exportResult: null,

  printing: false,

  batchQueueOpen: false,
  batchItems: [],
  batchOutputDir: null,
  batchConflictPolicy: "rename",
  batchDpi: 300,
  batchSearchable: true,
  batchRunning: false,
  batchJobId: null,

  error: null,

  setDraggingFiles: (draggingFiles) => set({ draggingFiles }),

  handleDroppedFiles: async (paths) => {
    if (paths.length === 0) {
      return;
    }
    const valid = ofdPaths(paths);
    if (valid.length === 0) {
      set({ error: "仅支持打开或转换 .ofd 版式文档。" });
      return;
    }
    if (valid.length === 1 && !get().batchQueueOpen) {
      if (get().exporting) {
        set({ error: "正在导出文档，请等待完成或取消后再打开新文件。" });
        return;
      }
      await get().openPath(valid[0]);
      return;
    }
    // Multiple OFD files (or dropped while batch queue is open): open the
    // batch workbench instead of silently overwriting source directories!
    get().openBatchQueue(valid);
  },

  openSelectedDocument: async () => {
    try {
      const path = await chooseDocument();
      if (path) {
        await get().openPath(path);
      }
    } catch (error) {
      set({ error: errorMessage(error) });
    }
  },

  togglePinRecent: (path) =>
    set((state) => ({ recentFiles: toggleRecentPin(state.recentFiles, path) })),
  removeRecent: (path) =>
    set((state) => ({ recentFiles: removeRecentFile(state.recentFiles, path) })),
  clearRecents: () =>
    set((state) => ({ recentFiles: clearUnpinnedRecents(state.recentFiles) })),

  initialize: async () => {
    const generation = ++operationGeneration;
    try {
      const document = await openLaunchDocument();
      if (document && generation === operationGeneration) {
        const nextRecents = upsertRecentFile(get().recentFiles, {
          path: document.filePath,
          fileName: document.fileName,
          pageCount: document.pageCount,
        });
        set({
          document,
          tabs: [
            {
              path: document.filePath,
              fileName: document.fileName,
              pageIndex: 0,
              zoom: 1,
              fitMode: "page",
            },
          ],
          activeTabPath: document.filePath,
          recentFiles: nextRecents,
          pageIndex: 0,
          zoom: 1,
          fitScale: 1,
          fitMode: "page",
        });
      }
    } catch (error) {
      if (generation !== operationGeneration) {
        return;
      }
      set({ error: errorMessage(error) });
    }
  },

  openPath: async (path) => {
    const generation = ++operationGeneration;
    ++searchGeneration;
    const prevState = get();
    // Snapshot outgoing tab view state before switching.
    const snapshottedTabs = prevState.activeTabPath
      ? prevState.tabs.map((tab) =>
          tab.path === prevState.activeTabPath
            ? {
                ...tab,
                pageIndex: prevState.pageIndex,
                zoom: prevState.zoom,
                fitMode: prevState.fitMode,
              }
            : tab,
        )
      : prevState.tabs;
    const existingTab = snapshottedTabs.find((tab) => tab.path === path);

    set({
      loading: true,
      tabs: snapshottedTabs,
      verifying: false,
      verification: null,
      searchHits: [],
      activeHitIndex: -1,
      searching: false,
      exportDialogOpen: false,
      error: null,
    });
    try {
      const document = await openDocument(path);
      if (generation !== operationGeneration) {
        return;
      }
      const restoredPage = existingTab
        ? Math.min(Math.max(0, existingTab.pageIndex), Math.max(0, document.pageCount - 1))
        : 0;
      const restoredZoom = existingTab?.zoom ?? 1;
      const restoredFitMode = existingTab ? existingTab.fitMode : "page";
      const nextTabs = existingTab
        ? snapshottedTabs.map((tab) =>
            tab.path === path
              ? {
                  ...tab,
                  fileName: document.fileName,
                  pageIndex: restoredPage,
                  zoom: restoredZoom,
                  fitMode: restoredFitMode,
                }
              : tab,
          )
        : [
            ...snapshottedTabs,
            {
              path: document.filePath,
              fileName: document.fileName,
              pageIndex: 0,
              zoom: 1,
              fitMode: "page" as FitMode,
            },
          ];
      const nextRecents = upsertRecentFile(get().recentFiles, {
        path: document.filePath,
        fileName: document.fileName,
        pageCount: document.pageCount,
      });
      set({
        document,
        tabs: nextTabs,
        activeTabPath: document.filePath,
        recentFiles: nextRecents,
        pageIndex: restoredPage,
        zoom: restoredZoom,
        fitScale: 1,
        fitMode: restoredFitMode,
        exportResult: null,
        loading: false,
      });
    } catch (error) {
      if (generation !== operationGeneration) {
        return;
      }
      set({ loading: false, error: errorMessage(error) });
    }
  },

  switchTab: async (path) => {
    if (get().activeTabPath === path && get().document?.filePath === path) {
      return;
    }
    await get().openPath(path);
  },

  closeTab: async (path) => {
    const state = get();
    const idx = state.tabs.findIndex((t) => t.path === path);
    if (idx === -1) {
      await state.closeDocument();
      return;
    }
    const remaining = state.tabs.filter((t) => t.path !== path);
    if (state.activeTabPath !== path) {
      set({ tabs: remaining });
      return;
    }
    if (remaining.length > 0) {
      const nextTarget = remaining[Math.min(idx, remaining.length - 1)];
      set({ tabs: remaining, activeTabPath: null });
      await get().openPath(nextTarget.path);
      return;
    }
    ++operationGeneration;
    ++searchGeneration;
    try {
      await closeDocumentCommand();
      set({
        document: null,
        tabs: [],
        activeTabPath: null,
        pageIndex: 0,
        zoom: 1,
        fitScale: 1,
        fitMode: "page",
        verifying: false,
        verification: null,
        searchOpen: false,
        searchQuery: "",
        searchHits: [],
        activeHitIndex: -1,
        searching: false,
        exportDialogOpen: false,
        exportResult: null,
        error: null,
      });
    } catch (error) {
      set({ error: errorMessage(error) });
    }
  },

  closeDocument: async () => {
    const active = get().activeTabPath;
    if (active) {
      await get().closeTab(active);
      return;
    }
    ++operationGeneration;
    ++searchGeneration;
    try {
      await closeDocumentCommand();
      set({
        document: null,
        tabs: [],
        activeTabPath: null,
        pageIndex: 0,
        zoom: 1,
        fitScale: 1,
        fitMode: "page",
        verifying: false,
        verification: null,
        searchOpen: false,
        searchQuery: "",
        searchHits: [],
        activeHitIndex: -1,
        searching: false,
        exportDialogOpen: false,
        exportResult: null,
        error: null,
      });
    } catch (error) {
      set({ error: errorMessage(error) });
    }
  },

  goToPage: (pageIndex) => {
    const pageCount = get().document?.pageCount ?? 0;
    if (pageCount === 0) {
      return;
    }
    set({ pageIndex: Math.min(pageCount - 1, Math.max(0, pageIndex)) });
  },

  nextPage: () => get().goToPage(get().pageIndex + 1),
  previousPage: () => get().goToPage(get().pageIndex - 1),

  setZoom: (zoom) => set({ zoom: clampZoom(zoom), fitMode: null }),
  setFitScale: (fitScale) => {
    if (Math.abs(get().fitScale - fitScale) > 0.001) {
      set({ fitScale });
    }
  },
  zoomIn: () => {
    const state = get();
    state.setZoom((state.fitMode ? state.fitScale : state.zoom) + ZOOM_STEP);
  },
  zoomOut: () => {
    const state = get();
    state.setZoom((state.fitMode ? state.fitScale : state.zoom) - ZOOM_STEP);
  },
  setFitMode: (fitMode) => set({ fitMode }),

  setSidebarView: (sidebarView) => set({ sidebarView }),
  toggleSidebar: () => set((state) => ({ sidebarOpen: !state.sidebarOpen })),
  toggleInspector: () =>
    set((state) => ({ inspectorOpen: !state.inspectorOpen })),

  switchDocumentView: async (docIndex, versionId) => {
    const generation = ++operationGeneration;
    searchGeneration += 1;
    set({ loading: true, error: null });
    try {
      const nextDoc = await selectDocumentView(docIndex, versionId);
      if (generation !== operationGeneration) {
        return;
      }
      set({
        document: nextDoc,
        pageIndex: 0,
        loading: false,
        verifying: false,
        verification: null,
        searchHits: [],
        activeHitIndex: -1,
        searching: false,
        error: null,
      });
    } catch (error) {
      if (generation !== operationGeneration) {
        return;
      }
      set({ loading: false, error: errorMessage(error) });
    }
  },

  verify: async () => {
    const generation = operationGeneration;
    set({ verifying: true, error: null });
    try {
      const verification = await verifyDocument();
      if (generation !== operationGeneration) {
        return;
      }
      set({ verifying: false, verification });
    } catch (error) {
      if (generation !== operationGeneration) {
        return;
      }
      set({ verifying: false, error: errorMessage(error) });
    }
  },

  refreshTrustAnchors: async () => {
    try {
      const [trustAnchors, storedCrls, trustSyncState] = await Promise.all([
        listTrustAnchors(),
        listCrls(),
        getTrustSyncState(),
      ]);
      set({ trustAnchors, storedCrls, trustSyncState });
    } catch (error) {
      set({ error: errorMessage(error) });
    }
  },

  openTrustStore: async () => {
    set({ trustStoreOpen: true, trustStoreNotice: null });
    await get().refreshTrustAnchors();
  },

  closeTrustStore: () => {
    set({ trustStoreOpen: false, trustStoreNotice: null });
  },

  importTrustAnchorFiles: async () => {
    try {
      const selected = await chooseTrustAnchorFiles();
      if (selected.length === 0) {
        return;
      }
      const res = await importTrustAnchors(selected);
      const notice =
        res.added > 0
          ? `已导入 ${res.added} 张证书${res.skippedDuplicates > 0 ? `（跳过 ${res.skippedDuplicates} 张重复）` : ""}`
          : `所选证书已全部在信任库中（跳过 ${res.skippedDuplicates} 张重复）`;
      set({ trustAnchors: res.anchors, trustStoreNotice: notice });
      if (get().document && get().verification) {
        await get().verify();
      }
    } catch (error) {
      set({ error: errorMessage(error) });
    }
  },

  setTrustAnchorEnabled: async (fingerprint, enabled) => {
    try {
      const trustAnchors = await toggleTrustAnchor(fingerprint, enabled);
      set({ trustAnchors, trustStoreNotice: null });
      if (get().document && get().verification) {
        await get().verify();
      }
    } catch (error) {
      set({ error: errorMessage(error) });
    }
  },

  deleteTrustAnchor: async (fingerprint) => {
    try {
      const trustAnchors = await removeTrustAnchor(fingerprint);
      set({ trustAnchors, trustStoreNotice: null });
      if (get().document && get().verification) {
        await get().verify();
      }
    } catch (error) {
      set({ error: errorMessage(error) });
    }
  },

  importCrlFiles: async () => {
    try {
      const selected = await chooseCrlFiles();
      if (selected.length === 0) {
        return;
      }
      const res = await importCrls(selected);
      const notice =
        res.added > 0
          ? `已导入 ${res.added} 份注销列表 (CRL)${res.skippedDuplicates > 0 ? `（跳过 ${res.skippedDuplicates} 份重复）` : ""}`
          : `所选 CRL 已全部在信任库中（跳过 ${res.skippedDuplicates} 份重复）`;
      set({ storedCrls: res.crls, trustStoreNotice: notice });
      if (get().document && get().verification) {
        await get().verify();
      }
    } catch (error) {
      set({ error: errorMessage(error) });
    }
  },

  setCrlEnabled: async (fingerprint, enabled) => {
    try {
      const storedCrls = await toggleCrl(fingerprint, enabled);
      set({ storedCrls, trustStoreNotice: null });
      if (get().document && get().verification) {
        await get().verify();
      }
    } catch (error) {
      set({ error: errorMessage(error) });
    }
  },

  deleteCrl: async (fingerprint) => {
    try {
      const storedCrls = await removeCrl(fingerprint);
      set({ storedCrls, trustStoreNotice: null });
      if (get().document && get().verification) {
        await get().verify();
      }
    } catch (error) {
      set({ error: errorMessage(error) });
    }
  },

  syncOfficialTrust: async (target, force = false) => {
    if (get().trustSyncing) {
      return;
    }
    const request: TrustSyncRequest = {
      roots: target === "all" || target === "roots",
      appCas: target === "all" || target === "appCas",
      crls: target === "all" || target === "crls",
      force,
    };
    set({
      trustSyncing: true,
      trustSyncTarget: target,
      trustStoreNotice: null,
    });
    try {
      const summary = await syncTrustStore(request);
      const parts: string[] = [];
      if (request.roots) {
        parts.push(`根证书 +${summary.rootsAdded}`);
      }
      if (request.appCas) {
        parts.push(
          `应用证书 +${summary.appCasAdded}${summary.appCasRejected > 0 ? `（拒绝 ${summary.appCasRejected}）` : ""}`,
        );
      }
      if (request.crls) {
        parts.push(
          `注销列表更新 ${summary.crlsUpdated}${summary.crlsRejected > 0 ? `（拒绝 ${summary.crlsRejected}）` : ""}`,
        );
      }
      const warnSuffix =
        summary.warnings.length > 0
          ? ` · ${summary.warnings.length} 条提示`
          : "";
      set({
        trustAnchors: summary.anchors,
        storedCrls: summary.crls,
        trustSyncState: summary.syncState,
        trustSyncing: false,
        trustSyncTarget: null,
        trustStoreNotice: `官方同步完成：${parts.join("，")}${warnSuffix}`,
      });
      if (get().document && get().verification) {
        await get().verify();
      }
    } catch (error) {
      set({
        trustSyncing: false,
        trustSyncTarget: null,
        error: errorMessage(error),
      });
    }
  },

  toggleAutoSync: async (enabled) => {
    try {
      const trustSyncState = await setTrustAutoSync(enabled);
      set({ trustSyncState });
    } catch (error) {
      set({ error: errorMessage(error) });
    }
  },

  applyTrustSyncSummary: (summary) => {
    set({
      trustAnchors: summary.anchors,
      storedCrls: summary.crls,
      trustSyncState: summary.syncState,
    });
    if (get().document && get().verification) {
      void get().verify();
    }
  },

  exportReport: async (format) => {
    const doc = get().document;
    if (!doc) {
      return;
    }
    try {
      const dest = await chooseExportDestination(
        doc.fileName,
        format,
        "-验签报告",
      );
      if (!dest) {
        return;
      }
      const result = await exportVerificationReport(dest, format);
      set({ exportResult: result });
    } catch (error) {
      set({ error: errorMessage(error) });
    }
  },

  openSearch: () => {
    if (!get().document) {
      return;
    }
    set({ searchOpen: true });
  },

  closeSearch: () => {
    ++searchGeneration;
    set({
      searchOpen: false,
      searching: false,
      searchHits: [],
      activeHitIndex: -1,
    });
  },

  setSearchQuery: (searchQuery) => set({ searchQuery }),

  toggleSearchCaseSensitive: () => {
    const next = !get().searchCaseSensitive;
    set({ searchCaseSensitive: next });
    if (get().searchQuery.trim().length > 0) {
      void get().runSearch();
    }
  },

  runSearch: async (overrideQuery) => {
    const query = (overrideQuery ?? get().searchQuery).trim();
    if (!get().document || query.length === 0) {
      ++searchGeneration;
      set({ searchHits: [], activeHitIndex: -1, searching: false });
      return;
    }
    const gen = ++searchGeneration;
    const docGen = operationGeneration;
    set({ searching: true, error: null });
    try {
      const hits = await searchDocumentText(query, get().searchCaseSensitive);
      if (gen !== searchGeneration || docGen !== operationGeneration) {
        return;
      }
      if (hits.length === 0) {
        set({ searching: false, searchHits: [], activeHitIndex: -1 });
        return;
      }
      const currentPage = get().pageIndex;
      const firstOnOrAfter = hits.findIndex((h) => h.pageIndex >= currentPage);
      const activeIdx = firstOnOrAfter >= 0 ? firstOnOrAfter : 0;
      set({
        searching: false,
        searchHits: hits,
        activeHitIndex: activeIdx,
        pageIndex: hits[activeIdx].pageIndex,
      });
    } catch (error) {
      if (gen !== searchGeneration) {
        return;
      }
      set({ searching: false, error: errorMessage(error) });
    }
  },

  nextSearchHit: () => {
    const { searchHits, activeHitIndex } = get();
    if (searchHits.length === 0) {
      return;
    }
    const next = (activeHitIndex + 1) % searchHits.length;
    set({ activeHitIndex: next, pageIndex: searchHits[next].pageIndex });
  },

  prevSearchHit: () => {
    const { searchHits, activeHitIndex } = get();
    if (searchHits.length === 0) {
      return;
    }
    const prev = (activeHitIndex - 1 + searchHits.length) % searchHits.length;
    set({ activeHitIndex: prev, pageIndex: searchHits[prev].pageIndex });
  },

  openExportDialog: () => {
    if (!get().document || get().exporting) {
      return;
    }
    set({ exportDialogOpen: true });
  },

  closeExportDialog: () => set({ exportDialogOpen: false }),

  runExport: async ({ mode, dpi, quality, pageRange }) => {
    const doc = get().document;
    if (!doc || get().exporting) {
      return;
    }
    const ext = mode === "png" ? "png" : "pdf";
    const suffix = mode === "png" ? `-p${get().pageIndex + 1}` : "";
    let destination: string | null = null;
    try {
      destination = await chooseExportDestination(doc.fileName, ext, suffix);
    } catch (error) {
      set({ error: errorMessage(error) });
      return;
    }
    if (!destination) {
      return;
    }

    const jobId = nextJobId("export");
    const generation = operationGeneration;
    set({
      exportDialogOpen: false,
      exporting: true,
      activeExportJobId: jobId,
      exportProgress: {
        jobId,
        current: 0,
        total: mode === "png" ? 1 : doc.pageCount,
      },
      exportResult: null,
      error: null,
    });

    try {
      const exportResult = await exportDocumentPdf({
        jobId,
        path: destination,
        dpi,
        quality,
        mode,
        pageRange: mode === "png" ? null : pageRange,
        pageIndex: mode === "png" ? get().pageIndex : null,
      });
      if (generation !== operationGeneration) {
        return;
      }
      set({
        exporting: false,
        activeExportJobId: null,
        exportProgress: null,
        exportResult,
      });
    } catch (error) {
      if (generation !== operationGeneration) {
        return;
      }
      const msg = errorMessage(error);
      set({
        exporting: false,
        activeExportJobId: null,
        exportProgress: null,
        error: msg.includes("已取消") ? null : msg,
      });
    }
  },

  cancelCurrentExport: async () => {
    const jobId = get().activeExportJobId;
    if (!jobId) {
      return;
    }
    try {
      await cancelExportJob(jobId);
    } catch {
      // Ignore cancellation race if job just finished.
    }
  },

  setExportProgress: (progress) => {
    if (get().exporting && get().activeExportJobId === progress.jobId) {
      set({ exportProgress: progress });
    }
  },

  clearExportResult: () => set({ exportResult: null }),

  printCurrentDocument: async () => {
    if (!get().document || get().printing) {
      return;
    }
    set({ printing: true, error: null });
    try {
      await printDocument(null, 300);
      set({ printing: false });
    } catch (error) {
      set({ printing: false, error: errorMessage(error) });
    }
  },

  openBatchQueue: (initialPaths) => {
    set({ batchQueueOpen: true });
    if (initialPaths && initialPaths.length > 0) {
      get().addBatchFiles(initialPaths);
    }
  },

  closeBatchQueue: () => {
    if (get().batchRunning) {
      return;
    }
    set({ batchQueueOpen: false });
  },

  addBatchFiles: (paths) => {
    const valid = ofdPaths(paths);
    if (valid.length === 0) {
      return;
    }
    set((state) => {
      const existing = new Set(state.batchItems.map((i) => i.inputPath));
      const added: BatchQueueItem[] = valid
        .filter((p) => !existing.has(p))
        .map((inputPath) => ({
          inputPath,
          fileName: fileNameFromPath(inputPath),
          status: "queued",
          outputPath: null,
          pageCount: null,
          fileSize: null,
          error: null,
        }));
      return { batchItems: [...state.batchItems, ...added] };
    });
  },

  pickBatchFiles: async () => {
    try {
      const paths = await chooseMultipleDocuments();
      get().addBatchFiles(paths);
    } catch (error) {
      set({ error: errorMessage(error) });
    }
  },

  pickBatchOutputDir: async () => {
    try {
      const dir = await chooseOutputDirectory();
      if (dir) {
        set({ batchOutputDir: dir });
      }
    } catch (error) {
      set({ error: errorMessage(error) });
    }
  },

  clearBatchOutputDir: () => set({ batchOutputDir: null }),

  removeBatchItem: (index) => {
    if (get().batchRunning) {
      return;
    }
    set((state) => ({
      batchItems: state.batchItems.filter((_, i) => i !== index),
    }));
  },

  clearCompletedBatchItems: () => {
    if (get().batchRunning) {
      return;
    }
    set((state) => ({
      batchItems: state.batchItems.filter(
        (i) => i.status !== "done" && i.status !== "skipped",
      ),
    }));
  },

  setBatchConflictPolicy: (batchConflictPolicy) => set({ batchConflictPolicy }),
  setBatchDpi: (batchDpi) => set({ batchDpi }),
  setBatchSearchable: (batchSearchable) => set({ batchSearchable }),

  startBatchQueue: async () => {
    const state = get();
    if (state.batchRunning || state.batchItems.length === 0) {
      return;
    }
    const jobId = nextJobId("batch");
    const paths = state.batchItems.map((item) => item.inputPath);
    set({
      batchRunning: true,
      batchJobId: jobId,
      error: null,
      batchItems: state.batchItems.map((item) => ({
        ...item,
        status: "queued",
        error: null,
      })),
    });

    try {
      await startBatchExport({
        jobId,
        paths,
        outputDir: state.batchOutputDir,
        conflictPolicy: state.batchConflictPolicy,
        dpi: state.batchDpi,
        quality: 92,
        searchable: state.batchSearchable,
      });
    } catch (error) {
      set({ error: errorMessage(error) });
    } finally {
      set({ batchRunning: false, batchJobId: null });
    }
  },

  retryFailedBatchItems: async () => {
    const state = get();
    if (state.batchRunning) {
      return;
    }
    const failedPaths = state.batchItems
      .filter((i) => i.status === "failed" || i.status === "cancelled")
      .map((i) => i.inputPath);
    if (failedPaths.length === 0) {
      return;
    }
    set({
      batchItems: failedPaths.map((inputPath) => ({
        inputPath,
        fileName: fileNameFromPath(inputPath),
        status: "queued",
        outputPath: null,
        pageCount: null,
        fileSize: null,
        error: null,
      })),
    });
    await get().startBatchQueue();
  },

  cancelBatchQueue: async () => {
    const jobId = get().batchJobId;
    if (!jobId) {
      return;
    }
    try {
      await cancelExportJob(jobId);
    } catch {
      // Ignore cancellation race.
    }
  },

  applyBatchItemUpdate: (update) => {
    if (get().batchJobId !== update.jobId) {
      return;
    }
    set((state) => {
      const next = [...state.batchItems];
      if (update.index >= 0 && update.index < next.length) {
        next[update.index] = {
          inputPath: update.inputPath,
          fileName: update.fileName,
          status: update.status,
          outputPath: update.outputPath,
          pageCount: update.pageCount,
          fileSize: update.fileSize,
          error: update.error,
        };
      }
      return { batchItems: next };
    });
  },

  setError: (error) => set({ error: errorMessage(error) }),
  clearError: () => set({ error: null }),
}));
