import {
  AlertCircle,
  Download,
  FileText,
  Info,
  ListTree,
  Paperclip,
  Search,
} from "lucide-react";

import { formatBytes } from "../engine";
import type { DocSummary, OutlineNode, SearchHit } from "../types";

export type SidebarTab = "pages" | "outline" | "search" | "info";

interface SidebarProps {
  tab: SidebarTab;
  onTabChange: (tab: SidebarTab) => void;
  summary: DocSummary;
  activePage: number;
  onJumpPage: (pageIndex: number) => void;
  searchQuery: string;
  searchCaseSensitive: boolean;
  searchHits: SearchHit[];
  onSearchQueryChange: (q: string) => void;
  onSearchCaseChange: (cs: boolean) => void;
  onSelectView: (docIndex: number, versionId: string | null) => void;
  onDownloadAttachment: (id: string, name: string) => void;
}

function OutlineTree({
  nodes,
  depth,
  onJumpPage,
}: {
  nodes: OutlineNode[];
  depth: number;
  onJumpPage: (idx: number) => void;
}) {
  return (
    <ul className="space-y-0.5">
      {nodes.map((node, i) => (
        <li key={`${depth}-${i}-${node.title}`}>
          <button
            type="button"
            disabled={node.pageIndex === null}
            onClick={() => {
              if (node.pageIndex !== null) onJumpPage(node.pageIndex);
            }}
            style={{ paddingLeft: `${depth * 14 + 10}px` }}
            className="flex w-full items-center justify-between gap-2 rounded-md py-1.5 pr-2 text-left text-xs text-stone-700 hover:bg-stone-100 disabled:opacity-60 dark:text-stone-300 dark:hover:bg-stone-800"
          >
            <span className="truncate">{node.title}</span>
            {node.pageIndex !== null && (
              <span className="shrink-0 font-mono text-[10px] text-stone-400">
                P.{node.pageIndex + 1}
              </span>
            )}
          </button>
          {node.children.length > 0 && (
            <OutlineTree
              nodes={node.children}
              depth={depth + 1}
              onJumpPage={onJumpPage}
            />
          )}
        </li>
      ))}
    </ul>
  );
}

export function Sidebar({
  tab,
  onTabChange,
  summary,
  activePage,
  onJumpPage,
  searchQuery,
  searchCaseSensitive,
  searchHits,
  onSearchQueryChange,
  onSearchCaseChange,
  onSelectView,
  onDownloadAttachment,
}: SidebarProps) {
  const tabs: { id: SidebarTab; label: string; icon: typeof FileText }[] = [
    { id: "pages", label: "页面", icon: FileText },
    { id: "outline", label: "大纲", icon: ListTree },
    { id: "search", label: "搜索", icon: Search },
    { id: "info", label: "信息", icon: Info },
  ];

  return (
    <aside className="flex h-full w-64 shrink-0 flex-col border-r border-stone-200 bg-white dark:border-stone-800 dark:bg-stone-900">
      <div className="grid grid-cols-4 border-b border-stone-200 px-1.5 pt-1.5 dark:border-stone-800">
        {tabs.map((t) => {
          const Icon = t.icon;
          const active = tab === t.id;
          return (
            <button
              key={t.id}
              type="button"
              onClick={() => onTabChange(t.id)}
              className={`flex flex-col items-center gap-0.5 border-b-2 py-2 text-[11px] font-medium transition-colors ${
                active
                  ? "border-stone-900 text-stone-900 dark:border-stone-100 dark:text-stone-100"
                  : "border-transparent text-stone-500 hover:text-stone-800 dark:text-stone-400 dark:hover:text-stone-200"
              }`}
            >
              <Icon className="h-3.5 w-3.5" />
              {t.label}
            </button>
          );
        })}
      </div>

      <div className="flex-1 overflow-y-auto p-3 text-xs">
        {tab === "pages" && (
          <div className="space-y-1.5">
            {summary.pages.map((p) => {
              const isCurrent = p.index === activePage;
              return (
                <button
                  key={p.index}
                  type="button"
                  onClick={() => onJumpPage(p.index)}
                  className={`flex w-full items-center justify-between rounded-lg border px-3 py-2 text-left transition-colors ${
                    isCurrent
                      ? "border-stone-900 bg-stone-900 text-white dark:border-stone-100 dark:bg-stone-100 dark:text-stone-900"
                      : "border-stone-200 bg-stone-50/70 text-stone-700 hover:bg-stone-100 dark:border-stone-800 dark:bg-stone-950/40 dark:text-stone-300 dark:hover:bg-stone-800"
                  }`}
                >
                  <span className="font-medium">第 {p.index + 1} 页</span>
                  <span
                    className={`font-mono text-[10px] ${
                      isCurrent
                        ? "opacity-80"
                        : "text-stone-400 dark:text-stone-500"
                    }`}
                  >
                    {Math.round(p.widthMm)}×{Math.round(p.heightMm)}mm
                  </span>
                </button>
              );
            })}
          </div>
        )}

        {tab === "outline" && (
          <div>
            {summary.outline.length === 0 ? (
              <p className="py-6 text-center text-stone-400">该文档无书签大纲</p>
            ) : (
              <OutlineTree
                nodes={summary.outline}
                depth={0}
                onJumpPage={onJumpPage}
              />
            )}
          </div>
        )}

        {tab === "search" && (
          <div className="space-y-3">
            <div className="space-y-2">
              <div className="relative">
                <Search className="pointer-events-none absolute top-2.5 left-2.5 h-3.5 w-3.5 text-stone-400" />
                <input
                  type="search"
                  value={searchQuery}
                  onChange={(e) => onSearchQueryChange(e.target.value)}
                  placeholder="全文搜索文字…"
                  className="w-full rounded-lg border border-stone-300 bg-white py-1.5 pr-2.5 pl-8 text-xs text-stone-900 placeholder:text-stone-400 focus:border-stone-600 focus:outline-none dark:border-stone-700 dark:bg-stone-950 dark:text-stone-100"
                />
              </div>
              <label className="flex items-center gap-1.5 text-[11px] text-stone-500 dark:text-stone-400">
                <input
                  type="checkbox"
                  checked={searchCaseSensitive}
                  onChange={(e) => onSearchCaseChange(e.target.checked)}
                  className="rounded border-stone-300"
                />
                区分大小写
              </label>
            </div>

            {searchQuery.trim() && (
              <div className="text-[11px] text-stone-500 dark:text-stone-400">
                共找到 {searchHits.length} 处匹配
              </div>
            )}

            <div className="space-y-1.5">
              {searchHits.map((hit, idx) => (
                <button
                  key={`${hit.pageIndex}-${idx}`}
                  type="button"
                  onClick={() => onJumpPage(hit.pageIndex)}
                  className="w-full rounded-lg border border-stone-200 bg-stone-50/70 p-2 text-left hover:bg-amber-50 dark:border-stone-800 dark:bg-stone-950/40 dark:hover:bg-stone-800"
                >
                  <div className="mb-0.5 font-mono text-[10px] font-medium text-amber-700 dark:text-amber-400">
                    第 {hit.pageIndex + 1} 页
                  </div>
                  <div className="line-clamp-2 text-[11px] leading-relaxed text-stone-700 dark:text-stone-300">
                    {hit.snippet}
                  </div>
                </button>
              ))}
            </div>
          </div>
        )}

        {tab === "info" && (
          <div className="space-y-4">
            {/* Multi-DocBody & Version switcher */}
            {(summary.docCount > 1 || summary.versions.length > 0) && (
              <div className="space-y-2 rounded-lg border border-stone-200 bg-stone-50 p-2.5 dark:border-stone-800 dark:bg-stone-950/50">
                {summary.docCount > 1 && (
                  <div>
                    <label className="mb-1 block text-[11px] font-medium text-stone-500">
                      多文档体 (DocBody)
                    </label>
                    <select
                      value={summary.docIndex}
                      onChange={(e) =>
                        onSelectView(Number(e.target.value), null)
                      }
                      className="w-full rounded border border-stone-300 bg-white px-2 py-1 text-xs dark:border-stone-700 dark:bg-stone-900"
                    >
                      {Array.from({ length: summary.docCount }).map((_, i) => (
                        <option key={i} value={i}>
                          文档 #{i + 1}
                        </option>
                      ))}
                    </select>
                  </div>
                )}
                {summary.versions.length > 0 && (
                  <div>
                    <label className="mb-1 block text-[11px] font-medium text-stone-500">
                      历史版本 (Versions)
                    </label>
                    <select
                      value={summary.activeVersionId ?? ""}
                      onChange={(e) =>
                        onSelectView(
                          summary.docIndex,
                          e.target.value || null,
                        )
                      }
                      className="w-full rounded border border-stone-300 bg-white px-2 py-1 text-xs dark:border-stone-700 dark:bg-stone-900"
                    >
                      {summary.versions.map((v) => (
                        <option key={v.id} value={v.id}>
                          {v.name || v.id}
                          {v.current ? " (当前)" : ""}
                        </option>
                      ))}
                    </select>
                  </div>
                )}
              </div>
            )}

            {/* Metadata */}
            <div>
              <h3 className="mb-1.5 font-semibold text-stone-800 dark:text-stone-200">
                文档元数据
              </h3>
              <dl className="space-y-1 text-[11px]">
                {[
                  ["标准版本", summary.version],
                  ["类型", summary.docType],
                  ["标题", summary.title],
                  ["作者", summary.author],
                  ["生成软件", summary.creator],
                  ["创建日期", summary.creationDate],
                  ["修改日期", summary.modDate],
                  ["页数", `${summary.pages.length} 页`],
                  [
                    "签章 / 印章",
                    `${summary.signatureCount} 签名 · ${summary.sealCount} 印章`,
                  ],
                ]
                  .filter(([, val]) => Boolean(val))
                  .map(([label, val]) => (
                    <div key={label} className="flex justify-between gap-2">
                      <dt className="shrink-0 text-stone-400">{label}</dt>
                      <dd className="truncate text-right text-stone-700 dark:text-stone-300">
                        {val}
                      </dd>
                    </div>
                  ))}
              </dl>
            </div>

            {/* Fonts */}
            <div>
              <h3 className="mb-1.5 font-semibold text-stone-800 dark:text-stone-200">
                字体解析 ({summary.fonts.length})
              </h3>
              <div className="space-y-1">
                {summary.fonts.map((f) => (
                  <div
                    key={f.id}
                    className="flex items-center justify-between gap-2 rounded bg-stone-50 px-2 py-1 text-[11px] dark:bg-stone-950/60"
                  >
                    <span className="truncate text-stone-700 dark:text-stone-300">
                      {f.declaredFamily || `Font#${f.id}`}
                    </span>
                    <span
                      className={`shrink-0 rounded px-1.5 py-0.5 text-[10px] ${
                        f.status === "embedded"
                          ? "bg-emerald-100 text-emerald-700 dark:bg-emerald-950 dark:text-emerald-300"
                          : f.status === "substituted"
                            ? "bg-sky-100 text-sky-700 dark:bg-sky-950 dark:text-sky-300"
                            : "bg-amber-100 text-amber-700 dark:bg-amber-950 dark:text-amber-300"
                      }`}
                    >
                      {f.status === "embedded"
                        ? "内嵌"
                        : f.status === "substituted"
                          ? "OFL回退"
                          : f.status === "exact"
                            ? "精确"
                            : "缺失"}
                    </span>
                  </div>
                ))}
              </div>
            </div>

            {/* Attachments */}
            {summary.attachments.length > 0 && (
              <div>
                <h3 className="mb-1.5 flex items-center gap-1 font-semibold text-stone-800 dark:text-stone-200">
                  <Paperclip className="h-3.5 w-3.5" />
                  附件 ({summary.attachments.length})
                </h3>
                <div className="space-y-1.5">
                  {summary.attachments.map((att) => (
                    <div
                      key={att.id}
                      className="flex items-center justify-between gap-2 rounded-lg border border-stone-200 p-2 dark:border-stone-800"
                    >
                      <div className="min-w-0">
                        <div className="truncate font-medium text-stone-800 dark:text-stone-200">
                          {att.name}
                        </div>
                        <div className="text-[10px] text-stone-400">
                          {formatBytes(att.sizeBytes)}
                          {att.format ? ` · ${att.format}` : ""}
                        </div>
                      </div>
                      <button
                        type="button"
                        onClick={() => onDownloadAttachment(att.id, att.name)}
                        className="shrink-0 rounded p-1 text-stone-500 hover:bg-stone-100 hover:text-stone-900 dark:hover:bg-stone-800 dark:hover:text-stone-100"
                        title="下载附件"
                      >
                        <Download className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  ))}
                </div>
              </div>
            )}

            {/* CustomData */}
            {summary.customDatas.length > 0 && (
              <div>
                <h3 className="mb-1.5 font-semibold text-stone-800 dark:text-stone-200">
                  自定义标引 ({summary.customDatas.length})
                </h3>
                <dl className="space-y-1 text-[11px]">
                  {summary.customDatas.map(([k, v], i) => (
                    <div key={`${k}-${i}`} className="flex justify-between gap-2">
                      <dt className="shrink-0 text-stone-400">{k}</dt>
                      <dd className="truncate text-right text-stone-700 dark:text-stone-300">
                        {v}
                      </dd>
                    </div>
                  ))}
                </dl>
              </div>
            )}

            {/* Warnings */}
            {summary.warnings.length > 0 && (
              <div className="rounded-lg border border-amber-200 bg-amber-50 p-2.5 text-[11px] text-amber-800 dark:border-amber-900/60 dark:bg-amber-950/40 dark:text-amber-300">
                <div className="mb-1 flex items-center gap-1 font-semibold">
                  <AlertCircle className="h-3.5 w-3.5" />
                  解析提示 ({summary.warnings.length})
                </div>
                <ul className="space-y-0.5">
                  {summary.warnings.map((w, i) => (
                    <li key={i}>• {w}</li>
                  ))}
                </ul>
              </div>
            )}
          </div>
        )}
      </div>
    </aside>
  );
}
