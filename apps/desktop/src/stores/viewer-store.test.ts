import { beforeEach, describe, expect, it } from "vitest";

import { useI18nStore } from "@/lib/i18n";
import {
  clearUnpinnedRecents,
  removeRecentFile,
  toggleRecentPin,
  upsertRecentFile,
} from "@/lib/recents";
import { validatePageRangeInput } from "@/lib/utils";
import {
  clampZoom,
  MAX_ZOOM,
  MIN_ZOOM,
  useViewerStore,
} from "@/stores/viewer-store";

beforeEach(() => {
  useViewerStore.setState({
    document: null,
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
    batchQueueOpen: false,
    batchItems: [],
    batchRunning: false,
    error: null,
  });
});

describe("clampZoom", () => {
  it("keeps viewer zoom inside the supported range", () => {
    expect(clampZoom(0.1)).toBe(MIN_ZOOM);
    expect(clampZoom(1.25)).toBe(1.25);
    expect(clampZoom(8)).toBe(MAX_ZOOM);
  });
});

describe("fit-mode zoom controls", () => {
  it("starts from the displayed fit scale when zooming", () => {
    useViewerStore.setState({
      fitMode: "page",
      fitScale: 1.7,
      zoom: 1,
    });

    useViewerStore.getState().zoomIn();

    expect(useViewerStore.getState().zoom).toBeCloseTo(1.8);
    expect(useViewerStore.getState().fitMode).toBeNull();
  });
});

describe("drag-and-drop semantics", () => {
  it("opens the batch queue modal instead of silently writing when multiple OFDs are dropped", async () => {
    await useViewerStore
      .getState()
      .handleDroppedFiles(["/tmp/a.ofd", "/tmp/b.ofd"]);

    const state = useViewerStore.getState();
    expect(state.batchQueueOpen).toBe(true);
    expect(state.batchItems.map((i) => i.fileName)).toEqual(["a.ofd", "b.ofd"]);
    expect(state.batchRunning).toBe(false);
  });

  it("shows a clear error when non-OFD files are dropped", async () => {
    await useViewerStore.getState().handleDroppedFiles(["/tmp/readme.pdf"]);

    expect(useViewerStore.getState().error).toContain(".ofd");
    expect(useViewerStore.getState().batchQueueOpen).toBe(false);
  });
});

describe("search navigation", () => {
  it("cycles across multi-page hits and updates pageIndex", () => {
    useViewerStore.setState({
      document: {
        filePath: "/tmp/a.ofd",
        fileName: "a.ofd",
        fileSize: 100,
        version: "1.1",
        docType: "OFD",
        docIndex: 0,
        documents: [{ index: 0, title: null, pageCount: 5 }],
        activeVersionId: null,
        versions: [],
        extensions: [],
        pageCount: 5,
        title: null,
        author: null,
        subject: null,
        abstractText: null,
        creator: null,
        creationDate: null,
        modDate: null,
        docId: null,
        docUsage: null,
        keywords: [],
        customDatas: [],
        permissions: null,
        vPreferences: null,
        attachments: [],
        customTags: [],
        annotations: [],
        pageLinks: [],
        warningCount: 0,
        signatureCount: 0,
        sealCount: 0,
        annotationCount: 0,
        warnings: [],
        fontSubstitutions: [],
        pages: [],
        outline: [],
      },
      searchHits: [
        { pageIndex: 0, lineIndex: 0, snippet: "hit 1", rects: [] },
        { pageIndex: 3, lineIndex: 2, snippet: "hit 2", rects: [] },
      ],
      activeHitIndex: 0,
      pageIndex: 0,
    });

    useViewerStore.getState().nextSearchHit();
    expect(useViewerStore.getState().activeHitIndex).toBe(1);
    expect(useViewerStore.getState().pageIndex).toBe(3);

    useViewerStore.getState().prevSearchHit();
    expect(useViewerStore.getState().activeHitIndex).toBe(0);
    expect(useViewerStore.getState().pageIndex).toBe(0);
  });
});

describe("validatePageRangeInput", () => {
  it("accepts valid ranges and rejects out-of-bounds input", () => {
    expect(validatePageRangeInput("1-3, 5", 5)).toBeNull();
    expect(validatePageRangeInput("2", 5)).toBeNull();
    expect(validatePageRangeInput("0", 5)).not.toBeNull();
    expect(validatePageRangeInput("4-2", 5)).not.toBeNull();
    expect(validatePageRangeInput("6", 5)).not.toBeNull();
  });
});

describe("recent files & sandbox bookmarks", () => {
  it("pins favorites to the top, preserves sandbox bookmarks, and clears only unpinned entries", () => {
    let list = upsertRecentFile([], {
      path: "/docs/invoice1.ofd",
      fileName: "invoice1.ofd",
      pageCount: 1,
      bookmark: "b64-bookmark-1",
    });
    list = upsertRecentFile(list, {
      path: "/docs/invoice2.ofd",
      fileName: "invoice2.ofd",
      pageCount: 3,
    });
    list = toggleRecentPin(list, "/docs/invoice1.ofd");
    expect(list[0].path).toBe("/docs/invoice1.ofd");
    expect(list[0].pinned).toBe(true);
    expect(list[0].bookmark).toBe("b64-bookmark-1");

    // Re-opening preserves pinned flag and bookmark.
    list = upsertRecentFile(list, {
      path: "/docs/invoice1.ofd",
      fileName: "invoice1.ofd",
      pageCount: 2,
    });
    expect(list[0].pinned).toBe(true);
    expect(list[0].bookmark).toBe("b64-bookmark-1");
    expect(list[0].pageCount).toBe(2);

    const afterClear = clearUnpinnedRecents(list);
    expect(afterClear.map((x) => x.path)).toEqual(["/docs/invoice1.ofd"]);
    expect(removeRecentFile(afterClear, "/docs/invoice1.ofd")).toEqual([]);
  });
});

describe("i18n locale switching", () => {
  it("toggles cleanly between zh-CN and en-US", () => {
    useI18nStore.getState().setLocale("zh-CN");
    expect(useI18nStore.getState().locale).toBe("zh-CN");
    useI18nStore.getState().toggleLocale();
    expect(useI18nStore.getState().locale).toBe("en-US");
    useI18nStore.getState().toggleLocale();
    expect(useI18nStore.getState().locale).toBe("zh-CN");
  });
});
