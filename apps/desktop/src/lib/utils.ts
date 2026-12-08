import { clsx, type ClassValue } from "clsx";
import { twMerge } from "tailwind-merge";

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}

export function formatFileSize(bytes: number) {
  if (bytes < 1024) {
    return `${bytes} B`;
  }

  const units = ["KB", "MB", "GB"];
  let value = bytes / 1024;
  let unitIndex = 0;

  while (value >= 1024 && unitIndex < units.length - 1) {
    value /= 1024;
    unitIndex += 1;
  }

  return `${value.toFixed(value >= 10 ? 1 : 2)} ${units[unitIndex]}`;
}

export function formatPageSize(widthMm: number, heightMm: number) {
  return `${widthMm.toFixed(1)} × ${heightMm.toFixed(1)} mm`;
}

export function validatePageRangeInput(
  spec: string,
  pageCount: number,
): string | null {
  const trimmed = spec.trim();
  if (!trimmed) {
    return "请输入页码范围，例如 1-3, 5";
  }
  const parts = trimmed.split(/[,，]/);
  for (const raw of parts) {
    const token = raw.trim();
    if (!token) {
      continue;
    }
    if (token.includes("-")) {
      const segs = token.split("-");
      if (segs.length !== 2) {
        return `无效范围：${token}`;
      }
      const start = Number(segs[0].trim());
      const end = Number(segs[1].trim());
      if (
        !Number.isInteger(start) ||
        !Number.isInteger(end) ||
        start < 1 ||
        end > pageCount ||
        start > end
      ) {
        return `页码范围 ${token} 超出 1-${pageCount}`;
      }
    } else {
      const p = Number(token);
      if (!Number.isInteger(p) || p < 1 || p > pageCount) {
        return `页码 ${token} 超出 1-${pageCount}`;
      }
    }
  }
  return null;
}
