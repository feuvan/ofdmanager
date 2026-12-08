import initWasm, {
  OfdWebSession,
  ofd_wasm_version,
} from "./wasm/ofd_wasm.js";

export { OfdWebSession };

export interface SampleDocMeta {
  id: string;
  name: string;
  fileName: string;
  description: string;
  badge: string;
}

export const SAMPLE_DOCS: SampleDocMeta[] = [
  {
    id: "v4-ride-right",
    name: "国密电子签章示例",
    fileName: "v4-ride-right.ofd",
    description: "含 GM/T 0031 SES v4 电子印章与 SM2 签名，可直接体验四层离线验签",
    badge: "含 SM2 签章",
  },
  {
    id: "invoice-like",
    name: "电子发票版式示例",
    fileName: "invoice-like.ofd",
    description: "表格线条、混合中英文字体、模板层与矢量图形综合测试文档",
    badge: "发票版式",
  },
  {
    id: "multi-999",
    name: "多页公文排版示例",
    fileName: "multi-999.ofd",
    description: "多页中文排版文档，可体验目录跳转、全文检索与可检索 PDF 导出",
    badge: "多页排版",
  },
];

let wasmReadyPromise: Promise<string> | null = null;
let fallbackFontsPromise: Promise<Uint8Array[]> | null = null;

export function ensureWasmReady(): Promise<string> {
  if (!wasmReadyPromise) {
    wasmReadyPromise = initWasm().then(() => ofd_wasm_version());
  }
  return wasmReadyPromise;
}

/**
 * Lazy-fetch SIL OFL 1.1 Noto Serif SC & Noto Sans SC fallback fonts once per
 * browser session (browser HTTP cache persists them across reloads).
 */
export function loadFallbackFonts(
  onProgress?: (label: string) => void,
): Promise<Uint8Array[]> {
  if (fallbackFontsPromise) {
    return fallbackFontsPromise;
  }
  const base = import.meta.env.BASE_URL;
  const files = [
    { file: "NotoSerifSC-Regular.otf", label: "思源宋体 (SIL OFL)" },
    { file: "NotoSansSC-Regular.otf", label: "思源黑体 (SIL OFL)" },
  ];

  fallbackFontsPromise = (async () => {
    const loaded: Uint8Array[] = [];
    for (const item of files) {
      onProgress?.(`正在加载离线中文字体：${item.label}…`);
      try {
        const res = await fetch(`${base}fonts/${item.file}`);
        if (!res.ok) continue;
        const buf = await res.arrayBuffer();
        if (buf.byteLength > 0) {
          loaded.push(new Uint8Array(buf));
        }
      } catch {
        // Non-fatal: embedded fonts still render cleanly.
      }
    }
    return loaded;
  })();

  return fallbackFontsPromise;
}

export async function fetchSampleOfd(fileName: string): Promise<Uint8Array> {
  const base = import.meta.env.BASE_URL;
  const res = await fetch(`${base}samples/${fileName}`);
  if (!res.ok) {
    throw new Error(`无法加载示例文件 ${fileName} (HTTP ${res.status})`);
  }
  return new Uint8Array(await res.arrayBuffer());
}

export function downloadBytes(
  bytes: Uint8Array,
  filename: string,
  mimeType: string,
): void {
  const copy = new Uint8Array(bytes.byteLength);
  copy.set(bytes);
  const blob = new Blob([copy], { type: mimeType });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / (1024 * 1024)).toFixed(2)} MB`;
}
