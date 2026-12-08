import { useMemo, useState } from "react";
import {
  Copy,
  ExternalLink,
  LoaderCircle,
  Lock,
  Plus,
  RefreshCw,
  Search,
  ShieldCheck,
  Trash2,
  X,
} from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  openExternalUrl,
  type StoredAnchorRecord,
  type TrustOrigin,
} from "@/lib/tauri";
import { useViewerStore } from "@/stores/viewer-store";

const OFFICIAL_CA_SOURCES = [
  {
    label: "国家电子认证根证书 (NRCAC SM2)",
    url: "https://www.rootca.gov.cn/CAzs/gCAzs/gjdzrzgzsyqh/list.shtml",
  },
  {
    label: "国家电子认证应用 CA（各地政务/电子签章运营 CA）",
    url: "https://www.rootca.gov.cn/CAzs/yyCAzs/list.shtml",
  },
  {
    label: "国家电子认证证书注销列表 (CRL)",
    url: "https://www.rootca.gov.cn/CAzs/zszxlb/list.shtml",
  },
  {
    label: "国家税务总局查验平台 RSA 根证书包 (taxca.p7b)",
    url: "https://inv-veri.chinatax.gov.cn/fpcygzfw/static_res/files/download/zhfwpt/taxca.p7b",
  },
];

function originBadge(origin: TrustOrigin, isAppCa = false) {
  if (origin === "builtin") {
    return (
      <Badge variant="success" className="gap-1">
        <Lock className="size-2.5" />
        内置防篡改
      </Badge>
    );
  }
  if (origin === "synced") {
    return (
      <Badge variant="secondary">
        {isAppCa ? "官方同步 · 根签已验" : "官方同步"}
      </Badge>
    );
  }
  return <Badge variant="outline">本地导入</Badge>;
}

function formatSyncTime(iso: string | null | undefined) {
  if (!iso) {
    return "尚未同步";
  }
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) {
    return iso;
  }
  return d.toLocaleString("zh-CN", {
    hour12: false,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function TrustStoreModal() {
  const open = useViewerStore((state) => state.trustStoreOpen);
  const anchors = useViewerStore((state) => state.trustAnchors);
  const crls = useViewerStore((state) => state.storedCrls);
  const syncState = useViewerStore((state) => state.trustSyncState);
  const syncing = useViewerStore((state) => state.trustSyncing);
  const syncTarget = useViewerStore((state) => state.trustSyncTarget);
  const notice = useViewerStore((state) => state.trustStoreNotice);
  const closeTrustStore = useViewerStore((state) => state.closeTrustStore);
  const importTrustAnchorFiles = useViewerStore(
    (state) => state.importTrustAnchorFiles,
  );
  const setTrustAnchorEnabled = useViewerStore(
    (state) => state.setTrustAnchorEnabled,
  );
  const deleteTrustAnchor = useViewerStore((state) => state.deleteTrustAnchor);
  const importCrlFiles = useViewerStore((state) => state.importCrlFiles);
  const setCrlEnabled = useViewerStore((state) => state.setCrlEnabled);
  const deleteCrl = useViewerStore((state) => state.deleteCrl);
  const syncOfficialTrust = useViewerStore((state) => state.syncOfficialTrust);
  const toggleAutoSync = useViewerStore((state) => state.toggleAutoSync);

  const [tab, setTab] = useState<"roots" | "appCas" | "crl">("roots");
  const [filter, setFilter] = useState("");
  const [copiedFp, setCopiedFp] = useState<string | null>(null);

  const rootAnchors = useMemo(
    () => anchors.filter((a) => a.category === "root"),
    [anchors],
  );
  const appCaAnchors = useMemo(
    () => anchors.filter((a) => a.category === "appCa"),
    [anchors],
  );

  const filteredAnchors = useMemo(() => {
    const source = tab === "roots" ? rootAnchors : appCaAnchors;
    const q = filter.trim().toLowerCase();
    if (!q) {
      return source;
    }
    return source.filter((a) => {
      const hay = [
        a.subjectCn,
        a.subjectOrg,
        a.subjectOu,
        a.issuerCn,
        a.issuerOrg,
        a.sourceName,
        a.fingerprint,
      ]
        .filter(Boolean)
        .join(" ")
        .toLowerCase();
      return hay.includes(q);
    });
  }, [tab, rootAnchors, appCaAnchors, filter]);

  if (!open) {
    return null;
  }

  const enabledRootCount = rootAnchors.filter((a) => a.enabled).length;
  const enabledAppCaCount = appCaAnchors.filter((a) => a.enabled).length;
  const enabledCrlCount = crls.filter((c) => c.enabled).length;
  const autoSyncEnabled = syncState?.autoSyncEnabled ?? true;

  const copyFingerprint = (fp: string) => {
    void navigator.clipboard?.writeText(fp).then(() => {
      setCopiedFp(fp);
      window.setTimeout(() => setCopiedFp(null), 1500);
    });
  };

  const renderAnchorCard = (anchor: StoredAnchorRecord) => {
    const title =
      anchor.subjectCn ??
      anchor.subjectOu ??
      anchor.subjectOrg ??
      anchor.sourceName;
    return (
      <li
        key={anchor.fingerprint}
        className={`rounded-xl border p-3 text-xs transition-opacity ${
          anchor.enabled
            ? "border-border/80 bg-muted/20"
            : "border-border/50 bg-muted/10 opacity-60"
        }`}
      >
        <div className="flex items-start justify-between gap-3">
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-1.5">
              <span className="truncate font-semibold" title={title}>
                {title}
              </span>
              {originBadge(anchor.origin, anchor.category === "appCa")}
              <Badge variant="secondary">{anchor.publicKeyAlg}</Badge>
              {anchor.selfSigned && <Badge variant="secondary">自签根</Badge>}
            </div>
            <p className="mt-1 text-[11px] text-muted-foreground">
              签发者：{anchor.issuerCn ?? anchor.issuerOrg ?? "未知"} · 来源：
              {anchor.sourceName}
            </p>
            <p className="mt-0.5 text-[11px] text-muted-foreground">
              有效期：{anchor.notBefore} ~ {anchor.notAfter}
            </p>
            <div className="mt-1 flex items-center gap-1.5">
              <span
                className="truncate font-mono text-[10px] text-muted-foreground"
                title={anchor.fingerprint}
              >
                SHA-256：{anchor.fingerprint}
              </span>
              <button
                type="button"
                onClick={() => copyFingerprint(anchor.fingerprint)}
                className="shrink-0 text-muted-foreground hover:text-foreground"
                title={
                  copiedFp === anchor.fingerprint
                    ? "已复制指纹"
                    : "复制 SHA-256 指纹"
                }
                aria-label="复制 SHA-256 指纹"
              >
                <Copy className="size-3" />
              </button>
            </div>
          </div>

          <div className="flex shrink-0 items-center gap-1.5">
            {anchor.immutable ? (
              <span
                className="inline-flex h-7 items-center gap-1 rounded-md border border-emerald-500/30 bg-emerald-500/10 px-2.5 text-[11px] font-medium text-emerald-700 dark:text-emerald-300"
                title="内置于只读程序二进制中，无法被文件系统 Hook 篡改或移除"
              >
                <Lock className="size-3" />
                永久受保护
              </span>
            ) : (
              <>
                <Button
                  variant={anchor.enabled ? "outline" : "secondary"}
                  size="sm"
                  onClick={() =>
                    void setTrustAnchorEnabled(
                      anchor.fingerprint,
                      !anchor.enabled,
                    )
                  }
                  className="h-7 px-2.5 text-[11px]"
                >
                  {anchor.enabled ? "已启用" : "已停用"}
                </Button>
                <Button
                  variant="ghost"
                  size="icon-sm"
                  onClick={() => void deleteTrustAnchor(anchor.fingerprint)}
                  aria-label={`删除证书 ${title}`}
                  title="从信任库移除"
                  className="text-muted-foreground hover:text-destructive"
                >
                  <Trash2 />
                </Button>
              </>
            )}
          </div>
        </div>
      </li>
    );
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="trust-store-title"
      className="absolute inset-0 z-50 grid place-items-center bg-background/75 p-6 backdrop-blur-sm"
    >
      <div className="flex max-h-[85vh] w-full max-w-3xl flex-col overflow-hidden rounded-2xl border bg-background shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between gap-3 border-b px-5 py-4">
          <div className="flex items-center gap-2.5">
            <div className="grid size-9 place-items-center rounded-xl bg-primary/10 text-primary">
              <ShieldCheck className="size-5" />
            </div>
            <div>
              <h2 id="trust-store-title" className="text-sm font-semibold">
                国家根证书与信任库管理
              </h2>
              <p className="text-[11px] text-muted-foreground">
                内置防篡改国家根证书 · 根证书 {enabledRootCount}/
                {rootAnchors.length} · 应用证书 {enabledAppCaCount}/
                {appCaAnchors.length} · 注销列表 {enabledCrlCount}/{crls.length}
              </p>
            </div>
          </div>
          <Button
            variant="ghost"
            size="icon-sm"
            onClick={closeTrustStore}
            aria-label="关闭根证书管理"
          >
            <X />
          </Button>
        </div>

        {/* Official Sync Bar */}
        <div className="border-b bg-muted/30 px-5 py-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-center gap-1.5">
              <Button
                size="sm"
                disabled={syncing}
                onClick={() => void syncOfficialTrust("all")}
                className="text-xs"
              >
                {syncing && syncTarget === "all" ? (
                  <LoaderCircle className="animate-spin" />
                ) : (
                  <RefreshCw />
                )}
                {syncing && syncTarget === "all"
                  ? "正在同步全部…"
                  : "一键同步全部"}
              </Button>
              <Button
                size="sm"
                variant="outline"
                disabled={syncing}
                onClick={() => void syncOfficialTrust("roots")}
                className="bg-background text-xs"
              >
                {syncing && syncTarget === "roots" ? (
                  <LoaderCircle className="animate-spin" />
                ) : (
                  <RefreshCw />
                )}
                同步根证书
              </Button>
              <Button
                size="sm"
                variant="outline"
                disabled={syncing}
                onClick={() => void syncOfficialTrust("appCas")}
                className="bg-background text-xs"
              >
                {syncing && syncTarget === "appCas" ? (
                  <LoaderCircle className="animate-spin" />
                ) : (
                  <RefreshCw />
                )}
                同步应用证书
              </Button>
              <Button
                size="sm"
                variant="outline"
                disabled={syncing}
                onClick={() => void syncOfficialTrust("crls")}
                className="bg-background text-xs"
              >
                {syncing && syncTarget === "crls" ? (
                  <LoaderCircle className="animate-spin" />
                ) : (
                  <RefreshCw />
                )}
                同步注销列表
              </Button>
            </div>

            <label className="flex cursor-pointer items-center gap-1.5 text-[11px] text-muted-foreground select-none">
              <input
                type="checkbox"
                checked={autoSyncEnabled}
                onChange={(e) => void toggleAutoSync(e.target.checked)}
                className="size-3.5 rounded border-border accent-primary"
              />
              启动时自动同步（每 24 小时）
            </label>
          </div>
          <div className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1 text-[10px] text-muted-foreground">
            <span>根证书：{formatSyncTime(syncState?.lastRootsSyncAt)}</span>
            <span>应用证书：{formatSyncTime(syncState?.lastAppCasSyncAt)}</span>
            <span>注销列表：{formatSyncTime(syncState?.lastCrlsSyncAt)}</span>
            <span className="text-emerald-700 dark:text-emerald-400">
              同步的运营 CA 与 CRL 均通过内置国家根证书密码学验签
            </span>
          </div>
        </div>

        {/* Category Tabs + Local Import */}
        <div className="flex flex-wrap items-center justify-between gap-2 border-b bg-muted/15 px-5 py-2.5">
          <div className="flex items-center gap-1.5">
            <Button
              variant={tab === "roots" ? "default" : "outline"}
              size="sm"
              onClick={() => {
                setTab("roots");
                setFilter("");
              }}
              className="text-xs"
            >
              根证书 ({rootAnchors.length})
            </Button>
            <Button
              variant={tab === "appCas" ? "default" : "outline"}
              size="sm"
              onClick={() => {
                setTab("appCas");
                setFilter("");
              }}
              className="text-xs"
            >
              应用证书 ({appCaAnchors.length})
            </Button>
            <Button
              variant={tab === "crl" ? "default" : "outline"}
              size="sm"
              onClick={() => {
                setTab("crl");
                setFilter("");
              }}
              className="text-xs"
            >
              注销列表 CRL ({crls.length})
            </Button>
          </div>

          <div className="flex items-center gap-2">
            {tab !== "crl" && (
              <div className="relative">
                <Search className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground" />
                <input
                  type="text"
                  value={filter}
                  onChange={(e) => setFilter(e.target.value)}
                  placeholder="筛选证书名称 / 机构…"
                  className="h-8 w-44 rounded-md border bg-background pr-2.5 pl-7 text-xs outline-none focus:border-primary"
                />
              </div>
            )}
            {tab === "crl" ? (
              <Button
                size="sm"
                variant="outline"
                onClick={() => void importCrlFiles()}
                className="bg-background text-xs"
              >
                <Plus />
                本地导入 .crl
              </Button>
            ) : (
              <Button
                size="sm"
                variant="outline"
                onClick={() => void importTrustAnchorFiles()}
                className="bg-background text-xs"
              >
                <Plus />
                本地导入 (.p7b/.cer/.pem)
              </Button>
            )}
          </div>
        </div>

        {notice && (
          <div className="border-b bg-emerald-500/[0.06] px-5 py-2 text-xs text-emerald-700 dark:text-emerald-300">
            {notice}
          </div>
        )}
        {syncState?.lastError && !notice && (
          <div className="border-b bg-amber-500/[0.08] px-5 py-2 text-[11px] text-amber-800 dark:text-amber-300">
            上次同步提示：{syncState.lastError}
          </div>
        )}

        {/* Content List */}
        <div className="min-h-0 flex-1 overflow-y-auto p-5">
          {tab === "crl" ? (
            crls.length === 0 ? (
              <div className="rounded-xl border border-dashed border-border p-8 text-center">
                <ShieldCheck className="mx-auto mb-2.5 size-7 text-muted-foreground/50" />
                <p className="text-xs font-medium">尚未同步证书注销列表 (CRL)</p>
                <p className="mt-1 text-[11px] leading-5 text-muted-foreground">
                  点击上方「同步注销列表」从国家电子认证根证书库拉取官方 SM2 /
                  RSA 注销列表，验签时将自动拦截已被吊销的 CA 或签章证书。
                </p>
              </div>
            ) : (
              <ul className="space-y-2.5">
                {crls.map((crl) => {
                  const title =
                    crl.issuerCn ?? crl.issuerOrg ?? crl.sourceName;
                  return (
                    <li
                      key={crl.fingerprint}
                      className={`rounded-xl border p-3 text-xs transition-opacity ${
                        crl.enabled
                          ? "border-border/80 bg-muted/20"
                          : "border-border/50 bg-muted/10 opacity-60"
                      }`}
                    >
                      <div className="flex items-start justify-between gap-3">
                        <div className="min-w-0 flex-1">
                          <div className="flex flex-wrap items-center gap-1.5">
                            <span className="truncate font-semibold" title={title}>
                              {title}
                            </span>
                            {originBadge(crl.origin)}
                            <Badge variant="secondary">{crl.signatureAlg}</Badge>
                            <Badge variant="warning">
                              已吊销 {crl.revokedCount} 项
                            </Badge>
                          </div>
                          <p className="mt-1 text-[11px] text-muted-foreground">
                            来源：{crl.sourceName} · 发布：{crl.thisUpdate}
                            {crl.nextUpdate ? ` · 下次更新：${crl.nextUpdate}` : ""}
                          </p>
                          <div className="mt-1 flex items-center gap-1.5">
                            <span
                              className="truncate font-mono text-[10px] text-muted-foreground"
                              title={crl.fingerprint}
                            >
                              SHA-256：{crl.fingerprint}
                            </span>
                            <button
                              type="button"
                              onClick={() => copyFingerprint(crl.fingerprint)}
                              className="shrink-0 text-muted-foreground hover:text-foreground"
                              title={
                                copiedFp === crl.fingerprint
                                  ? "已复制指纹"
                                  : "复制 SHA-256 指纹"
                              }
                              aria-label="复制 SHA-256 指纹"
                            >
                              <Copy className="size-3" />
                            </button>
                          </div>
                        </div>

                        <div className="flex shrink-0 items-center gap-1.5">
                          <Button
                            variant={crl.enabled ? "outline" : "secondary"}
                            size="sm"
                            onClick={() =>
                              void setCrlEnabled(crl.fingerprint, !crl.enabled)
                            }
                            className="h-7 px-2.5 text-[11px]"
                          >
                            {crl.enabled ? "已启用" : "已停用"}
                          </Button>
                          <Button
                            variant="ghost"
                            size="icon-sm"
                            onClick={() => void deleteCrl(crl.fingerprint)}
                            aria-label={`删除 CRL ${title}`}
                            title="从信任库移除"
                            className="text-muted-foreground hover:text-destructive"
                          >
                            <Trash2 />
                          </Button>
                        </div>
                      </div>
                    </li>
                  );
                })}
              </ul>
            )
          ) : filteredAnchors.length === 0 ? (
            <div className="rounded-xl border border-dashed border-border p-8 text-center">
              <ShieldCheck className="mx-auto mb-2.5 size-7 text-muted-foreground/50" />
              <p className="text-xs font-medium">
                {filter.trim()
                  ? "未匹配到符合条件的证书"
                  : tab === "appCas"
                    ? "尚未同步应用 CA 证书"
                    : "暂无根证书"}
              </p>
              <p className="mt-1 text-[11px] leading-5 text-muted-foreground">
                {tab === "appCas"
                  ? "点击上方「同步应用证书」从 www.rootca.gov.cn 自动拉取各省市/税务/电子签章运营 CA，并由内置国家根证书密码学验签入库。"
                  : "内置国家电子认证根证书已随程序编译并启用；也可同步最新官方根证书或导入企业私有根证书。"}
              </p>
            </div>
          ) : (
            <ul className="space-y-2.5">
              {filteredAnchors.map(renderAnchorCard)}
            </ul>
          )}
        </div>

        {/* Footer: Official References */}
        <div className="border-t bg-muted/20 px-5 py-3">
          <p className="mb-1.5 text-[10px] font-medium tracking-wider text-muted-foreground uppercase">
            官方权威同步源（HTTPS 白名单）
          </p>
          <div className="flex flex-wrap gap-2">
            {OFFICIAL_CA_SOURCES.map((src) => (
              <button
                key={src.url}
                type="button"
                onClick={() => void openExternalUrl(src.url)}
                className="inline-flex items-center gap-1 rounded-md border bg-background px-2 py-1 text-[11px] text-muted-foreground transition-colors hover:border-primary/40 hover:text-foreground"
              >
                <span>{src.label}</span>
                <ExternalLink className="size-3 shrink-0" />
              </button>
            ))}
          </div>
        </div>
      </div>
    </div>
  );
}
