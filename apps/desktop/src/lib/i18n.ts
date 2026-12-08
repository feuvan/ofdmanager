import { create } from "zustand";

export type Locale = "zh-CN" | "en-US";

const STORAGE_KEY = "ofdmanager.locale";

const DICT = {
  "zh-CN": {
    appTagline: "安全、准确地阅读与交付 OFD 版式文档",
    open: "打开",
    exportPdf: "导出 PDF",
    exporting: "导出中",
    batch: "批量",
    batchRunning: "批量转换中",
    batchTooltip: "批量转换队列 (Cmd+Shift+B)",
    searchTooltip: "在文档中查找 (Cmd+F)",
    printTooltip: "1:1 原寸打印 (Cmd+P)",
    toggleSidebarCollapse: "收起导航栏",
    toggleSidebarExpand: "展开导航栏",
    toggleInspectorCollapse: "收起检查器",
    toggleInspectorExpand: "展开检查器",
    switchLanguage: "切换为 English",
    sigUnverified: (n: number) => `检测到 ${n} 个签名（未验签）`,
    sigInvalid: "签名校验异常",
    sigTrusted: "签名与证书链有效",
    sigUntrustedCa: "数学有效 · 未核验 CA",
    pagesCreator: (pages: number, creator: string) => `${pages} 页 · ${creator}`,
    unknownCreator: "未知创建者",
    emptyTitle: "打开一份 OFD 文档",
    emptySubtitle:
      "准确呈现电子发票、证书与公文，并在本机完成文档解析和四层国密/RSA 签名校验。",
    chooseFile: "选择文件",
    dropHint: "或将一个或多个 .ofd 文件拖放到窗口中",
    featureRender: "高保真渲染",
    featureLocal: "本地安全处理",
    featureVerify: "四层国密/RSA 验签",
    recentTitle: "最近打开与收藏",
    recentClear: "清空未收藏",
    recentPin: "收藏固定",
    recentUnpin: "取消收藏",
    recentRemove: "从列表移除",
    recentPages: (n: number) => `${n} 页`,
    newTabTooltip: "打开新文档标签",
    closeTabTooltip: "关闭标签 (Cmd+W)",
  },
  "en-US": {
    appTagline: "Fast, faithful local OFD viewing, verification & PDF delivery",
    open: "Open",
    exportPdf: "Export PDF",
    exporting: "Exporting",
    batch: "Batch",
    batchRunning: "Converting",
    batchTooltip: "Batch conversion queue (Cmd+Shift+B)",
    searchTooltip: "Find in document (Cmd+F)",
    printTooltip: "Print 1:1 (Cmd+P)",
    toggleSidebarCollapse: "Hide sidebar",
    toggleSidebarExpand: "Show sidebar",
    toggleInspectorCollapse: "Hide inspector",
    toggleInspectorExpand: "Show inspector",
    switchLanguage: "Switch to 中文",
    sigUnverified: (n: number) => `${n} signature(s) (unverified)`,
    sigInvalid: "Signature invalid",
    sigTrusted: "Signed & CA trusted",
    sigUntrustedCa: "Math valid · CA untrusted",
    pagesCreator: (pages: number, creator: string) =>
      `${pages} page${pages === 1 ? "" : "s"} · ${creator}`,
    unknownCreator: "Unknown creator",
    emptyTitle: "Open an OFD Document",
    emptySubtitle:
      "Render e-invoices, certificates, and official documents locally with 4-layer SM2/RSA signature verification.",
    chooseFile: "Choose File",
    dropHint: "Or drag and drop one or more .ofd files here",
    featureRender: "High-Fidelity Render",
    featureLocal: "100% Local & Private",
    featureVerify: "4-Layer SM2/RSA Verify",
    recentTitle: "Recent & Pinned",
    recentClear: "Clear unpinned",
    recentPin: "Pin to top",
    recentUnpin: "Unpin",
    recentRemove: "Remove from recents",
    recentPages: (n: number) => `${n}p`,
    newTabTooltip: "Open another OFD in a new tab",
    closeTabTooltip: "Close tab (Cmd+W)",
  },
} as const;

export type TranslationTable = (typeof DICT)[Locale];

function detectInitialLocale(): Locale {
  try {
    if (typeof window !== "undefined" && window.localStorage) {
      const saved = window.localStorage.getItem(STORAGE_KEY);
      if (saved === "zh-CN" || saved === "en-US") {
        return saved;
      }
    }
    if (typeof navigator !== "undefined" && navigator.language) {
      return navigator.language.toLowerCase().startsWith("zh")
        ? "zh-CN"
        : "en-US";
    }
  } catch {
    // Ignore storage access errors in headless/sandboxed environments.
  }
  return "zh-CN";
}

interface I18nState {
  locale: Locale;
  setLocale: (locale: Locale) => void;
  toggleLocale: () => void;
}

export const useI18nStore = create<I18nState>((set, get) => ({
  locale: detectInitialLocale(),
  setLocale: (locale) => {
    try {
      window.localStorage?.setItem(STORAGE_KEY, locale);
    } catch {
      // ignore
    }
    set({ locale });
  },
  toggleLocale: () => {
    const next: Locale = get().locale === "zh-CN" ? "en-US" : "zh-CN";
    get().setLocale(next);
  },
}));

export function useT(): TranslationTable {
  const locale = useI18nStore((s) => s.locale);
  return DICT[locale];
}
