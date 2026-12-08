export interface RecentFileRecord {
  path: string;
  fileName: string;
  pageCount: number;
  openedAt: string;
  pinned: boolean;
  /**
   * Reserved for macOS App Sandbox Security-Scoped Bookmark (Base64) so pinned
   * and recent files remain re-openable across sandboxed MAS restarts.
   */
  bookmark?: string;
}

const STORAGE_KEY = "ofdmanager.recentFiles.v1";
const MAX_RECENTS = 16;

function sortRecents(items: RecentFileRecord[]): RecentFileRecord[] {
  return [...items].sort((a, b) => {
    if (a.pinned !== b.pinned) return a.pinned ? -1 : 1;
    return b.openedAt.localeCompare(a.openedAt);
  });
}

export function loadRecentFiles(): RecentFileRecord[] {
  try {
    if (typeof window === "undefined" || !window.localStorage) return [];
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return sortRecents(
      parsed.filter(
        (x): x is RecentFileRecord =>
          x &&
          typeof x.path === "string" &&
          typeof x.fileName === "string" &&
          typeof x.pageCount === "number",
      ),
    ).slice(0, MAX_RECENTS);
  } catch {
    return [];
  }
}

export function saveRecentFiles(items: RecentFileRecord[]): RecentFileRecord[] {
  const sorted = sortRecents(items).slice(0, MAX_RECENTS);
  try {
    window.localStorage?.setItem(STORAGE_KEY, JSON.stringify(sorted));
  } catch {
    // ignore storage quota / headless errors
  }
  return sorted;
}

export function upsertRecentFile(
  current: RecentFileRecord[],
  entry: {
    path: string;
    fileName: string;
    pageCount: number;
    bookmark?: string;
  },
): RecentFileRecord[] {
  const existing = current.find((item) => item.path === entry.path);
  const nextRecord: RecentFileRecord = {
    path: entry.path,
    fileName: entry.fileName,
    pageCount: entry.pageCount,
    openedAt: new Date().toISOString(),
    pinned: existing?.pinned ?? false,
    bookmark: entry.bookmark ?? existing?.bookmark,
  };
  const rest = current.filter((item) => item.path !== entry.path);
  return saveRecentFiles([nextRecord, ...rest]);
}

export function toggleRecentPin(
  current: RecentFileRecord[],
  path: string,
): RecentFileRecord[] {
  return saveRecentFiles(
    current.map((item) =>
      item.path === path ? { ...item, pinned: !item.pinned } : item,
    ),
  );
}

export function removeRecentFile(
  current: RecentFileRecord[],
  path: string,
): RecentFileRecord[] {
  return saveRecentFiles(current.filter((item) => item.path !== path));
}

export function clearUnpinnedRecents(
  current: RecentFileRecord[],
): RecentFileRecord[] {
  return saveRecentFiles(current.filter((item) => item.pinned));
}
