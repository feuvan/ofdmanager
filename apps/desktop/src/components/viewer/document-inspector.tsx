import { useEffect, useState } from "react";
import {
  BadgeCheck,
  ChevronDown,
  ChevronRight,
  CircleAlert,
  Copy,
  Download,
  FileDown,
  FileWarning,
  Fingerprint,
  History,
  Info,
  Layers,
  LoaderCircle,
  Lock,
  MessageSquare,
  Paperclip,
  Puzzle,
  ShieldAlert,
  ShieldCheck,
  ShieldQuestion,
  Tag,
  Type,
  UserRound,
} from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Separator } from "@/components/ui/separator";
import {
  chooseAttachmentSaveDestination,
  saveAttachment,
  type AttachmentDto,
  type CryptoStatus,
  type CustomTagDto,
  type DigestStatus,
  type SignatureReport,
  type TrustStatus,
} from "@/lib/tauri";
import { formatFileSize, formatPageSize } from "@/lib/utils";
import { useViewerStore } from "@/stores/viewer-store";

function Property({
  label,
  value,
  mono = false,
}: {
  label: string;
  value: string;
  mono?: boolean;
}) {
  return (
    <div className="grid grid-cols-[74px_minmax(0,1fr)] gap-3 py-1.5 text-xs">
      <dt className="text-muted-foreground">{label}</dt>
      <dd
        className={mono ? "truncate font-mono text-[11px]" : "truncate"}
        title={value}
      >
        {value}
      </dd>
    </div>
  );
}

function formatSignatureType(fmt: SignatureReport["format"]) {
  switch (fmt) {
    case "sesV4":
      return "GB/T 38540 SES v4";
    case "sesV1":
      return "GM/T 0031 SES v1";
    case "cms":
      return "GM/T 0010 CMS";
    default:
      return "未知格式";
  }
}

function cryptoStatusLabel(status: CryptoStatus, detail: string | null) {
  switch (status) {
    case "verified":
      return "SM2 数学验签通过";
    case "dataHashMismatch":
      return "Signature.xml 摘要不匹配";
    case "signatureInvalid":
      return "密码学签名无效";
    case "unsupportedAlgorithm":
      return `暂不支持算法${detail ? ` (${detail})` : ""}`;
    case "missingSignedValue":
      return "缺少 SignedValue 数据";
    case "malformedSignedValue":
      return `签名结构无法解析${detail ? `：${detail}` : ""}`;
  }
}

function trustStatusLabel(status: TrustStatus) {
  switch (status) {
    case "trusted":
      return "已通过可信 CA 根证书验证";
    case "certRevoked":
      return "签名证书或签发 CA 已被 CRL 注销列表吊销";
    case "untrustedNoAnchor":
      return "未核验 CA 信任链（仅本地数学验签）";
    case "certInvalid":
      return "证书格式无效";
    case "noCertificate":
      return "未附带签名者证书";
  }
}

function digestStatusLabel(status: DigestStatus) {
  switch (status) {
    case "ok":
      return "一致";
    case "mismatch":
      return "已篡改";
    case "fileMissing":
      return "缺失";
    case "resourceLimit":
      return "超限";
    case "readError":
      return "读取错误";
    case "unsupportedMethod":
      return "不支持算法";
    case "badCheckValue":
      return "格式无效";
  }
}

function SignatureCard({ report }: { report: SignatureReport }) {
  const [expanded, setExpanded] = useState(false);

  const mathOk = report.integrityOk && report.cryptoStatus === "verified";
  const revoked = report.trustStatus === "certRevoked";
  const badgeVariant: "success" | "warning" | "destructive" =
    !mathOk || revoked
      ? "destructive"
      : report.trustStatus === "trusted"
        ? "success"
        : "warning";

  const badgeLabel = !report.integrityOk
    ? "文件已修改"
    : revoked
      ? "证书已吊销"
      : report.cryptoStatus !== "verified"
        ? "验签失败"
        : report.trustStatus === "trusted"
          ? "有效且可信"
          : "数学有效";

  return (
    <div className="rounded-xl border border-border/70 bg-muted/25 p-3">
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0">
          <p className="truncate text-xs font-medium">
            {report.signerCert?.subjectCn ??
              report.sealInfo?.name ??
              report.provider ??
              `签名 ${report.id}`}
          </p>
          <p className="mt-0.5 text-[11px] text-muted-foreground">
            {formatSignatureType(report.format)} · {report.references.length}{" "}
            个受保护文件
          </p>
        </div>
        <Badge variant={badgeVariant}>{badgeLabel}</Badge>
      </div>

      {/* Four-layer concise breakdown */}
      <dl className="mt-2.5 space-y-1 border-t border-border/60 pt-2 text-[11px]">
        <div className="flex justify-between gap-2">
          <dt className="text-muted-foreground">① 文件摘要</dt>
          <dd className={report.integrityOk ? "text-emerald-600" : "text-destructive"}>
            {report.integrityOk ? "全部一致" : "检测到改动"}
          </dd>
        </div>
        <div className="flex justify-between gap-2">
          <dt className="text-muted-foreground">② 数学验签</dt>
          <dd
            className={
              report.cryptoStatus === "verified"
                ? "text-emerald-600"
                : "text-destructive"
            }
          >
            {cryptoStatusLabel(report.cryptoStatus, report.cryptoDetail)}
          </dd>
        </div>
        {report.sealCryptoStatus && (
          <div className="flex justify-between gap-2">
            <dt className="text-muted-foreground">③ 印章签发</dt>
            <dd
              className={
                report.sealCryptoStatus === "verified"
                  ? "text-emerald-600"
                  : "text-amber-600"
              }
            >
              {report.sealCryptoStatus === "verified"
                ? "制章签名通过"
                : "制章签名异常"}
            </dd>
          </div>
        )}
        <div className="flex justify-between gap-2">
          <dt className="text-muted-foreground">④ 信任链</dt>
          <dd
            className={
              report.trustStatus === "certRevoked"
                ? "text-right font-medium text-destructive"
                : report.trustStatus === "trusted"
                  ? "text-right text-emerald-600"
                  : "text-right text-amber-600 dark:text-amber-400"
            }
            title={report.trustDetail ?? undefined}
          >
            {report.trustStatus === "certRevoked"
              ? "证书已吊销"
              : report.trustStatus === "trusted"
                ? "CA 可信"
                : "未核验 CA"}
          </dd>
        </div>
        {report.sealCertAuthorized !== null && (
          <div className="flex justify-between gap-2">
            <dt className="text-muted-foreground">⑤ 印章授权</dt>
            <dd
              className={
                report.sealCertAuthorized
                  ? "text-emerald-600"
                  : "text-destructive"
              }
            >
              {report.sealCertAuthorized
                ? "签章人在 certList 内"
                : "签章人不在 certList 内"}
            </dd>
          </div>
        )}
      </dl>

      {report.validityWarnings.length > 0 && (
        <div className="mt-2 rounded-md bg-amber-500/10 p-2 text-[10px] leading-4 text-amber-700 dark:text-amber-300">
          {report.validityWarnings.map((w, i) => (
            <p key={i}>⚠ {w}</p>
          ))}
        </div>
      )}

      {report.uncoveredFiles.length > 0 && (
        <div className="mt-2 rounded-md bg-amber-500/10 p-2 text-[10px] leading-4 text-amber-700 dark:text-amber-300">
          <p className="font-medium">
            ⚠ 包覆盖范围：{report.uncoveredFiles.length} 个文件未纳入签名保护
          </p>
          <p className="mt-0.5 truncate font-mono" title={report.uncoveredFiles.join("\n")}>
            {report.uncoveredFiles.slice(0, 3).join(", ")}
            {report.uncoveredFiles.length > 3 ? " …" : ""}
          </p>
        </div>
      )}

      <button
        type="button"
        onClick={() => setExpanded((v) => !v)}
        className="mt-2 flex w-full items-center gap-1 text-[11px] font-medium text-primary hover:underline"
      >
        {expanded ? (
          <ChevronDown className="size-3.5" />
        ) : (
          <ChevronRight className="size-3.5" />
        )}
        {expanded ? "收起证书与文件明细" : "查看证书与文件明细"}
      </button>

      {expanded && (
        <div className="mt-2 space-y-2 border-t border-border/60 pt-2 text-[11px]">
          {report.signatureDateTime && (
            <div>
              <span className="text-muted-foreground">签名时间：</span>
              <span className="font-mono">{report.signatureDateTime}</span>
            </div>
          )}
          {report.provider && (
            <div>
              <span className="text-muted-foreground">签章组件：</span>
              <span>{report.provider}</span>
            </div>
          )}
          {report.signerCert && (
            <div className="space-y-0.5 rounded-lg bg-background/70 p-2">
              <p className="font-medium">签名者证书</p>
              <p className="text-muted-foreground">
                主体：{report.signerCert.subjectCn ?? "-"}
                {report.signerCert.subjectOrg
                  ? ` (${report.signerCert.subjectOrg})`
                  : ""}
              </p>
              <p className="text-muted-foreground">
                签发：{report.signerCert.issuerCn ?? "-"}
              </p>
              <p className="text-muted-foreground">
                算法：{report.signerCert.publicKeyAlg}
              </p>
              <p className="text-muted-foreground">
                有效：{report.signerCert.notBefore} ~{" "}
                {report.signerCert.notAfter}
              </p>
              <p className="truncate font-mono text-[10px] text-muted-foreground">
                序列号：{report.signerCert.serialHex}
              </p>
            </div>
          )}
          {report.certChain && report.certChain.length > 0 && (
            <div className="space-y-1.5 rounded-lg bg-background/70 p-2">
              <p className="font-medium">
                证书信任链（{report.certChain.length} 级）
              </p>
              <div className="space-y-1.5">
                {report.certChain.map((node, hopIdx) => (
                  <div
                    key={`${node.cert.sha256Fingerprint}-${hopIdx}`}
                    style={{ paddingLeft: `${hopIdx * 10}px` }}
                    className="flex items-start gap-1.5"
                  >
                    <span className="mt-0.5 shrink-0 font-mono text-[10px] text-muted-foreground">
                      {hopIdx === 0 ? "•" : "↳"}
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-1">
                        <span className="truncate font-medium">
                          {node.cert.subjectCn ??
                            node.cert.subjectOrg ??
                            "未知证书"}
                        </span>
                        {node.isTrustAnchor && (
                          <span className="rounded bg-emerald-500/15 px-1 py-0.5 text-[9px] font-medium text-emerald-700 dark:text-emerald-300">
                            受信任 CA
                          </span>
                        )}
                        {node.revokedReason && (
                          <span className="rounded bg-destructive/15 px-1 py-0.5 text-[9px] font-medium text-destructive">
                            已吊销
                          </span>
                        )}
                        {!node.revokedReason && node.issuerVerified && (
                          <span className="rounded bg-muted px-1 py-0.5 text-[9px] text-muted-foreground">
                            签名已校验
                          </span>
                        )}
                      </div>
                      <p className="text-[10px] text-muted-foreground">
                        {node.cert.publicKeyAlg} ·{" "}
                        {node.cert.notBefore.slice(0, 10)} ~{" "}
                        {node.cert.notAfter.slice(0, 10)}
                      </p>
                      {node.revokedReason && (
                        <p className="text-[10px] text-destructive">
                          {node.revokedReason}
                        </p>
                      )}
                    </div>
                  </div>
                ))}
              </div>
            </div>
          )}
          <div>
            <p className="mb-1 font-medium text-muted-foreground">
              受保护文件 ({report.references.length})
            </p>
            <ul className="max-h-36 space-y-1 overflow-y-auto rounded-lg bg-background/70 p-2 font-mono text-[10px]">
              {report.references.map((rf) => (
                <li
                  key={`${rf.fileRef}-${rf.method}`}
                  className="flex items-center justify-between gap-2"
                >
                  <span className="truncate" title={rf.fileRef}>
                    {rf.fileRef}
                  </span>
                  <span
                    className={
                      rf.status === "ok"
                        ? "shrink-0 text-emerald-600"
                        : "shrink-0 text-destructive"
                    }
                  >
                    {rf.method} · {digestStatusLabel(rf.status)}
                  </span>
                </li>
              ))}
            </ul>
          </div>
          <p className="text-[10px] leading-4 text-muted-foreground">
            {trustStatusLabel(report.trustStatus)}
          </p>
        </div>
      )}
    </div>
  );
}

function VerificationSummary() {
  const verification = useViewerStore((state) => state.verification);
  const verifying = useViewerStore((state) => state.verifying);
  const verify = useViewerStore((state) => state.verify);
  const trustAnchors = useViewerStore((state) => state.trustAnchors);
  const storedCrls = useViewerStore((state) => state.storedCrls);
  const openTrustStore = useViewerStore((state) => state.openTrustStore);
  const refreshTrustAnchors = useViewerStore(
    (state) => state.refreshTrustAnchors,
  );
  const exportReport = useViewerStore((state) => state.exportReport);
  const signatureCount =
    useViewerStore((state) => state.document?.signatureCount) ?? 0;
  const sealCount = useViewerStore((state) => state.document?.sealCount) ?? 0;

  useEffect(() => {
    void refreshTrustAnchors();
  }, [refreshTrustAnchors]);

  const enabledAnchorCount = trustAnchors.filter((a) => a.enabled).length;
  const enabledCrlCount = storedCrls.filter((c) => c.enabled).length;

  const trustAnchorBar = (
    <button
      type="button"
      onClick={() => void openTrustStore()}
      className="flex w-full items-center justify-between gap-2 rounded-lg border border-border/70 bg-background/70 px-2.5 py-1.5 text-left text-[11px] transition-colors hover:bg-accent/60"
      title="管理持久化本地 CA 根证书与 CRL 注销列表（支持 .p7b / .cer / .pem / .crl）"
    >
      <span className="truncate font-medium text-primary">
        根证书与注销列表
      </span>
      <Badge variant="secondary">
        {enabledAnchorCount} CA · {enabledCrlCount} CRL
      </Badge>
    </button>
  );

  if (signatureCount === 0) {
    return (
      <div className="rounded-xl border border-border/70 bg-muted/35 p-3.5">
        <div className="flex items-center gap-2 text-xs font-medium">
          <ShieldQuestion className="size-4 text-muted-foreground" />
          未发现数字签名
        </div>
        <p className="mt-2 text-[11px] leading-5 text-muted-foreground">
          {sealCount > 0
            ? `检测到 ${sealCount} 枚电子印章外观，但文档不包含可供校验的数字签名记录。`
            : "文档中没有可供核验的数字签名信息。"}
        </p>
        <div className="mt-3">{trustAnchorBar}</div>
      </div>
    );
  }

  if (!verification) {
    return (
      <div className="rounded-xl border border-border/80 bg-muted/30 p-3.5">
        <div className="flex items-center gap-2 text-xs font-medium">
          <ShieldCheck className="size-4 text-muted-foreground" />
          检测到 {signatureCount} 个签名（尚未校验）
        </div>
        <p className="mt-2 text-[11px] leading-5 text-muted-foreground">
          可本地核验受保护文件摘要、Signature.xml 绑定与 SM2
          密码学签名，并解析签名者证书信息。
        </p>
        <Button
          variant="outline"
          size="sm"
          onClick={() => void verify()}
          disabled={verifying}
          className="mt-3 w-full bg-background"
        >
          {verifying ? (
            <LoaderCircle className="animate-spin" />
          ) : (
            <Fingerprint />
          )}
          {verifying ? "正在验签..." : "开始本地验签"}
        </Button>
        <div className="mt-2">{trustAnchorBar}</div>
      </div>
    );
  }

  return (
    <div className="space-y-2.5">
      {trustAnchorBar}
      {verification.map((report) => (
        <SignatureCard key={report.id} report={report} />
      ))}

      <div className="flex items-start gap-1.5 rounded-lg border border-amber-500/25 bg-amber-500/[0.06] p-2 text-[11px] leading-4 text-muted-foreground">
        <ShieldAlert className="mt-0.5 size-3.5 shrink-0 text-amber-600" />
        <span>
          本地数学验签不替代官方 CA 信任链或税务查验平台，归档请保留原始 OFD。
        </span>
      </div>

      <div className="grid grid-cols-2 gap-1.5">
        <Button
          variant="outline"
          size="sm"
          onClick={() => void exportReport("pdf")}
          className="bg-background text-xs"
        >
          <FileDown />
          验签报告 PDF
        </Button>
        <Button
          variant="outline"
          size="sm"
          onClick={() => void exportReport("json")}
          className="bg-background text-xs"
        >
          <FileDown />
          JSON 报告
        </Button>
      </div>

      <Button
        variant="ghost"
        size="sm"
        onClick={() => void verify()}
        disabled={verifying}
        className="w-full"
      >
        {verifying && <LoaderCircle className="animate-spin" />}
        重新验签
      </Button>
    </div>
  );
}

function CustomTagCard({ tag }: { tag: CustomTagDto }) {
  const [expanded, setExpanded] = useState(false);

  return (
    <div className="rounded-lg border border-border/70 bg-muted/25 p-2.5 text-[11px]">
      <div className="flex items-center justify-between gap-2">
        <span className="truncate font-medium" title={tag.namespace || tag.fileLoc}>
          {tag.namespace || "未命名标引"}
        </span>
        {tag.preview && (
          <button
            type="button"
            onClick={() => setExpanded((v) => !v)}
            className="shrink-0 text-[10px] font-medium text-primary hover:underline"
          >
            {expanded ? "收起 XML" : "查看 XML"}
          </button>
        )}
      </div>
      <p className="mt-0.5 truncate font-mono text-[10px] text-muted-foreground" title={tag.fileLoc}>
        {tag.fileLoc}
      </p>
      {expanded && tag.preview && (
        <pre className="mt-2 max-h-40 overflow-auto rounded bg-background/80 p-2 font-mono text-[10px] leading-4 whitespace-pre-wrap break-all text-foreground/85">
          {tag.preview}
        </pre>
      )}
    </div>
  );
}

export function DocumentInspector() {
  const document = useViewerStore((state) => state.document);
  const pageIndex = useViewerStore((state) => state.pageIndex);
  const goToPage = useViewerStore((state) => state.goToPage);
  const switchDocumentView = useViewerStore(
    (state) => state.switchDocumentView,
  );
  const loading = useViewerStore((state) => state.loading);
  const [showAllWarnings, setShowAllWarnings] = useState(false);
  const [copiedWarnings, setCopiedWarnings] = useState(false);
  const [savingAttachmentId, setSavingAttachmentId] = useState<string | null>(
    null,
  );
  const [attachmentNotice, setAttachmentNotice] = useState<string | null>(null);

  if (!document) {
    return null;
  }

  const page = document.pages[pageIndex];
  const visibleWarnings = showAllWarnings
    ? document.warnings
    : document.warnings.slice(0, 5);

  const handleCopyWarnings = () => {
    void navigator.clipboard
      ?.writeText(document.warnings.join("\n"))
      .then(() => {
        setCopiedWarnings(true);
        window.setTimeout(() => setCopiedWarnings(false), 1800);
      });
  };

  const handleSaveAttachment = async (attachment: AttachmentDto) => {
    try {
      const dest = await chooseAttachmentSaveDestination(
        attachment.name || attachment.id || "attachment",
        attachment.format,
      );
      if (!dest) {
        return;
      }
      setSavingAttachmentId(attachment.id);
      setAttachmentNotice(null);
      const written = await saveAttachment(attachment.id, dest);
      setAttachmentNotice(`已保存 ${attachment.name} (${formatFileSize(written)})`);
    } catch (error) {
      setAttachmentNotice(
        error instanceof Error ? error.message : String(error),
      );
    } finally {
      setSavingAttachmentId(null);
    }
  };

  return (
    <aside className="flex min-h-0 w-[292px] shrink-0 flex-col border-l border-border/80 bg-sidebar">
      <div className="border-b border-border/70 px-4 py-[15px]">
        <h2 className="text-xs font-semibold">文档检查器</h2>
        <p className="mt-1 text-[11px] text-muted-foreground">
          签章验签、字体与元数据
        </p>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto">
        <section className="p-4">
          <div className="mb-3 flex items-center gap-2">
            <BadgeCheck className="size-3.5 text-primary" />
            <h3 className="text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
              签章与完整性校验
            </h3>
          </div>
          <VerificationSummary />
        </section>

        {document.fontSubstitutions.length > 0 && (
          <>
            <Separator />
            <section className="p-4">
              <div className="mb-2 flex items-center gap-2">
                <Type className="size-3.5 text-amber-600" />
                <h3 className="text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
                  字体替代提示
                </h3>
                <Badge variant="warning" className="ml-auto">
                  {document.fontSubstitutions.length}
                </Badge>
              </div>
              <p className="mb-2 flex items-start gap-1.5 text-[11px] leading-4 text-muted-foreground">
                <Info className="mt-0.5 size-3 shrink-0" />
                <span>
                  以下未内嵌字体在本机未找到精确同名体，已按显式定位坐标使用后备字体渲染：
                </span>
              </p>
              <ul className="space-y-1 text-[11px]">
                {document.fontSubstitutions.map((sub) => (
                  <li
                    key={`${sub.declaredFamily}-${sub.resolvedFamily}`}
                    className="flex items-center justify-between gap-2 rounded-md bg-muted/50 px-2 py-1"
                  >
                    <span className="truncate font-medium">
                      {sub.declaredFamily}
                    </span>
                    <span className="shrink-0 text-muted-foreground">
                      → {sub.resolvedFamily}
                    </span>
                  </li>
                ))}
              </ul>
            </section>
          </>
        )}

        <Separator />

        <section className="p-4">
          <div className="mb-2 flex items-center gap-2">
            <UserRound className="size-3.5 text-muted-foreground" />
            <h3 className="text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
              文档属性
            </h3>
          </div>
          <dl>
            <Property label="标题" value={document.title ?? "未命名"} />
            <Property label="作者" value={document.author ?? "未知"} />
            {document.subject && (
              <Property label="主题" value={document.subject} />
            )}
            {document.abstractText && (
              <Property label="摘要" value={document.abstractText} />
            )}
            <Property label="创建工具" value={document.creator ?? "未知"} />
            <Property label="创建日期" value={document.creationDate ?? "未知"} />
            {document.modDate && (
              <Property label="修改日期" value={document.modDate} />
            )}
            {document.docUsage && (
              <Property label="文档分类" value={document.docUsage} />
            )}
            <Property
              label="文档 ID"
              value={document.docId ?? "未提供"}
              mono
            />
            {document.keywords.length > 0 && (
              <Property
                label="关键词"
                value={document.keywords.join("、")}
              />
            )}
          </dl>
          {document.customDatas.length > 0 && (
            <div className="mt-2 border-t border-border/60 pt-2">
              <p className="mb-1 text-[11px] font-medium text-muted-foreground">
                自定义元数据
              </p>
              <dl>
                {document.customDatas.map((item, idx) => (
                  <Property
                    key={`${idx}-${item.name}`}
                    label={item.name}
                    value={item.value || "-"}
                  />
                ))}
              </dl>
            </div>
          )}
        </section>

        {document.permissions && (
          <>
            <Separator />
            <section className="p-4">
              <div className="mb-2 flex items-center gap-2">
                <Lock className="size-3.5 text-muted-foreground" />
                <h3 className="text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
                  文档权限
                </h3>
              </div>
              <div className="flex flex-wrap gap-1.5 text-[11px]">
                <Badge variant={document.permissions.printable ? "secondary" : "warning"}>
                  {document.permissions.printable
                    ? document.permissions.printCopies >= 0
                      ? `允许打印 (${document.permissions.printCopies} 份)`
                      : "允许打印"
                    : "禁止打印"}
                </Badge>
                <Badge variant={document.permissions.export ? "secondary" : "warning"}>
                  {document.permissions.export ? "允许导出" : "禁止导出"}
                </Badge>
                <Badge variant={document.permissions.edit ? "secondary" : "warning"}>
                  {document.permissions.edit ? "允许编辑" : "只读"}
                </Badge>
                <Badge variant={document.permissions.annot ? "secondary" : "warning"}>
                  {document.permissions.annot ? "允许批注" : "禁止批注"}
                </Badge>
                <Badge variant={document.permissions.printScreen ? "secondary" : "warning"}>
                  {document.permissions.printScreen ? "允许截屏" : "禁止截屏"}
                </Badge>
              </div>
              {(document.permissions.validStart || document.permissions.validEnd) && (
                <p className="mt-2 text-[11px] text-muted-foreground">
                  有效期：{document.permissions.validStart ?? "不限"} ~{" "}
                  {document.permissions.validEnd ?? "不限"}
                </p>
              )}
            </section>
          </>
        )}

        {document.attachments.length > 0 && (
          <>
            <Separator />
            <section className="p-4">
              <div className="mb-2 flex items-center gap-2">
                <Paperclip className="size-3.5 text-muted-foreground" />
                <h3 className="text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
                  嵌入附件
                </h3>
                <Badge variant="secondary" className="ml-auto">
                  {document.attachments.length}
                </Badge>
              </div>
              <ul className="space-y-1.5">
                {document.attachments.map((att) => (
                  <li
                    key={`${att.id}-${att.fileLoc}`}
                    className="flex items-center justify-between gap-2 rounded-lg border border-border/70 bg-muted/25 px-2.5 py-2 text-[11px]"
                  >
                    <div className="min-w-0">
                      <p className="truncate font-medium" title={att.name}>
                        {att.name || att.id}
                      </p>
                      <p className="text-[10px] text-muted-foreground">
                        {formatFileSize(att.sizeBytes)}
                        {att.format ? ` · ${att.format.toUpperCase()}` : ""}
                        {!att.visible ? " · 隐藏" : ""}
                      </p>
                    </div>
                    <Button
                      variant="outline"
                      size="icon-sm"
                      disabled={savingAttachmentId === att.id}
                      onClick={() => void handleSaveAttachment(att)}
                      title="另存为附件"
                      aria-label={`保存附件 ${att.name}`}
                    >
                      {savingAttachmentId === att.id ? (
                        <LoaderCircle className="animate-spin" />
                      ) : (
                        <Download />
                      )}
                    </Button>
                  </li>
                ))}
              </ul>
              {attachmentNotice && (
                <p className="mt-2 text-[11px] text-muted-foreground">
                  {attachmentNotice}
                </p>
              )}
            </section>
          </>
        )}

        {document.customTags.length > 0 && (
          <>
            <Separator />
            <section className="p-4">
              <div className="mb-2 flex items-center gap-2">
                <Tag className="size-3.5 text-muted-foreground" />
                <h3 className="text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
                  自定义标引
                </h3>
                <Badge variant="secondary" className="ml-auto">
                  {document.customTags.length}
                </Badge>
              </div>
              <div className="space-y-1.5">
                {document.customTags.map((tag, idx) => (
                  <CustomTagCard key={`${idx}-${tag.fileLoc}`} tag={tag} />
                ))}
              </div>
            </section>
          </>
        )}

        {(document.documents.length > 1 || document.versions.length > 0) && (
          <>
            <Separator />
            <section className="p-4">
              {document.documents.length > 1 && (
                <div className={document.versions.length > 0 ? "mb-3" : ""}>
                  <div className="mb-2 flex items-center gap-2">
                    <Layers className="size-3.5 text-muted-foreground" />
                    <h3 className="text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
                      子文档切换 (DocBody)
                    </h3>
                    <Badge variant="secondary" className="ml-auto">
                      {document.documents.length}
                    </Badge>
                  </div>
                  <div className="space-y-1">
                    {document.documents.map((docItem) => {
                      const active =
                        docItem.index === document.docIndex &&
                        document.activeVersionId === null;
                      return (
                        <button
                          key={docItem.index}
                          type="button"
                          disabled={loading || active}
                          onClick={() =>
                            void switchDocumentView(docItem.index, null)
                          }
                          className={`flex w-full items-center justify-between gap-2 rounded-lg border px-2.5 py-1.5 text-left text-[11px] transition-colors ${
                            active
                              ? "border-primary/40 bg-primary/10 font-medium text-primary"
                              : "border-border/70 bg-muted/25 hover:bg-accent/60"
                          }`}
                        >
                          <span className="truncate">
                            #{docItem.index + 1}{" "}
                            {docItem.title ?? `子文档 ${docItem.index + 1}`}
                          </span>
                          <span className="shrink-0 text-[10px] text-muted-foreground">
                            {docItem.pageCount} 页
                          </span>
                        </button>
                      );
                    })}
                  </div>
                </div>
              )}

              {document.versions.length > 0 && (
                <div>
                  <div className="mb-2 flex items-center gap-2">
                    <History className="size-3.5 text-muted-foreground" />
                    <h3 className="text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
                      历史版本 (Versions)
                    </h3>
                    <Badge variant="secondary" className="ml-auto">
                      {document.versions.length}
                    </Badge>
                  </div>
                  <div className="space-y-1">
                    <button
                      type="button"
                      disabled={loading || document.activeVersionId === null}
                      onClick={() =>
                        void switchDocumentView(document.docIndex, null)
                      }
                      className={`flex w-full items-center justify-between gap-2 rounded-lg border px-2.5 py-1.5 text-left text-[11px] transition-colors ${
                        document.activeVersionId === null
                          ? "border-primary/40 bg-primary/10 font-medium text-primary"
                          : "border-border/70 bg-muted/25 hover:bg-accent/60"
                      }`}
                    >
                      <span>当前最新版本</span>
                      <Badge variant="secondary">默认</Badge>
                    </button>
                    {document.versions.map((ver) => {
                      const active = document.activeVersionId === ver.id;
                      return (
                        <button
                          key={ver.id}
                          type="button"
                          disabled={loading || active || !ver.docRoot}
                          onClick={() =>
                            void switchDocumentView(document.docIndex, ver.id)
                          }
                          className={`flex w-full items-center justify-between gap-2 rounded-lg border px-2.5 py-1.5 text-left text-[11px] transition-colors disabled:opacity-60 ${
                            active
                              ? "border-primary/40 bg-primary/10 font-medium text-primary"
                              : "border-border/70 bg-muted/25 hover:bg-accent/60"
                          }`}
                        >
                          <div className="min-w-0">
                            <p className="truncate">
                              {ver.name ?? ver.version ?? `版本 ${ver.id}`}
                            </p>
                            {ver.creationDate && (
                              <p className="text-[10px] text-muted-foreground">
                                {ver.creationDate}
                              </p>
                            )}
                          </div>
                          {ver.current && <Badge variant="secondary">当前</Badge>}
                        </button>
                      );
                    })}
                  </div>
                </div>
              )}
            </section>
          </>
        )}

        {document.extensions.length > 0 && (
          <>
            <Separator />
            <section className="p-4">
              <div className="mb-2 flex items-center gap-2">
                <Puzzle className="size-3.5 text-muted-foreground" />
                <h3 className="text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
                  扩展信息 (Extensions)
                </h3>
                <Badge variant="secondary" className="ml-auto">
                  {document.extensions.length}
                </Badge>
              </div>
              <div className="space-y-1.5">
                {document.extensions.map((ext, idx) => (
                  <div
                    key={`${idx}-${ext.appName}-${ext.refId}`}
                    className="rounded-lg border border-border/70 bg-muted/25 p-2.5 text-[11px]"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="truncate font-medium">
                        {ext.appName}
                        {ext.appVersion ? ` ${ext.appVersion}` : ""}
                      </span>
                      <span className="shrink-0 font-mono text-[10px] text-muted-foreground">
                        Ref #{ext.refId}
                      </span>
                    </div>
                    {(ext.company || ext.date) && (
                      <p className="mt-0.5 text-[10px] text-muted-foreground">
                        {[ext.company, ext.date].filter(Boolean).join(" · ")}
                      </p>
                    )}
                    {ext.properties.length > 0 && (
                      <dl className="mt-1.5 space-y-0.5 border-t border-border/50 pt-1.5 text-[10px]">
                        {ext.properties.map((p, pIdx) => (
                          <div key={pIdx} className="flex justify-between gap-2">
                            <dt className="text-muted-foreground">{p.name}</dt>
                            <dd className="truncate font-mono" title={p.value}>
                              {p.value || "-"}
                            </dd>
                          </div>
                        ))}
                      </dl>
                    )}
                  </div>
                ))}
              </div>
            </section>
          </>
        )}

        {document.annotations.length > 0 && (
          <>
            <Separator />
            <section className="p-4">
              <div className="mb-2 flex items-center gap-2">
                <MessageSquare className="size-3.5 text-muted-foreground" />
                <h3 className="text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
                  页面批注
                </h3>
                <Badge variant="secondary" className="ml-auto">
                  {document.annotations.length}
                </Badge>
              </div>
              <ul className="space-y-1.5">
                {document.annotations.map((annot) => (
                  <li key={`${annot.id}-${annot.pageIndex ?? "x"}`}>
                    <button
                      type="button"
                      disabled={annot.pageIndex === null}
                      onClick={() =>
                        annot.pageIndex !== null && goToPage(annot.pageIndex)
                      }
                      className="w-full rounded-lg border border-border/70 bg-muted/25 p-2 text-left text-[11px] transition-colors hover:bg-accent/60 disabled:cursor-default"
                    >
                      <div className="flex items-center justify-between gap-1.5">
                        <span className="font-medium">
                          {annot.annotType}
                          {annot.subtype ? ` (${annot.subtype})` : ""}
                        </span>
                        <span className="shrink-0 text-[10px] text-muted-foreground">
                          {annot.pageIndex !== null
                            ? `第 ${annot.pageIndex + 1} 页`
                            : "未知页"}
                        </span>
                      </div>
                      {annot.remark && (
                        <p className="mt-1 line-clamp-2 text-[11px] text-foreground/85">
                          {annot.remark}
                        </p>
                      )}
                      <div className="mt-1 flex flex-wrap items-center gap-1.5 text-[10px] text-muted-foreground">
                        {annot.creator && <span>{annot.creator}</span>}
                        {annot.lastModDate && <span>{annot.lastModDate}</span>}
                        {!annot.visible && <Badge variant="secondary">隐藏</Badge>}
                        {!annot.print && <Badge variant="warning">不打印</Badge>}
                      </div>
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          </>
        )}

        <Separator />

        <section className="p-4">
          <div className="mb-2 flex items-center gap-2">
            <CircleAlert className="size-3.5 text-muted-foreground" />
            <h3 className="text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
              文件信息
            </h3>
          </div>
          <dl>
            <Property label="格式" value={`OFD ${document.version ?? ""}`} />
            <Property label="文件大小" value={formatFileSize(document.fileSize)} />
            <Property label="页数" value={`${document.pageCount} 页`} />
            <Property
              label="签章/批注"
              value={`${document.sealCount} 枚印章 · ${document.annotationCount} 处批注`}
            />
            {page && (
              <Property
                label="当前页面"
                value={formatPageSize(page.widthMm, page.heightMm)}
              />
            )}
            <Property label="路径" value={document.filePath} />
          </dl>
        </section>

        {document.warnings.length > 0 && (
          <>
            <Separator />
            <section className="p-4">
              <div className="mb-3 flex items-center gap-2">
                <FileWarning className="size-3.5 text-amber-600" />
                <h3 className="text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
                  解析提示
                </h3>
                <Badge variant="warning" className="ml-auto">
                  {document.warnings.length}
                </Badge>
                <Button
                  variant="ghost"
                  size="icon-sm"
                  onClick={handleCopyWarnings}
                  aria-label="复制全部解析提示"
                  title={copiedWarnings ? "已复制" : "复制全部解析提示"}
                >
                  <Copy />
                </Button>
              </div>
              <div className="space-y-2">
                {visibleWarnings.map((warning, idx) => (
                  <p
                    key={`${idx}-${warning}`}
                    className="rounded-lg bg-amber-50/80 p-2.5 text-[11px] leading-4 text-amber-900 dark:bg-amber-950/40 dark:text-amber-200"
                  >
                    {warning}
                  </p>
                ))}
              </div>
              {document.warnings.length > 5 && (
                <Button
                  variant="ghost"
                  size="sm"
                  onClick={() => setShowAllWarnings((v) => !v)}
                  className="mt-2 w-full text-xs"
                >
                  {showAllWarnings
                    ? "收起部分提示"
                    : `展开全部 ${document.warnings.length} 条提示`}
                </Button>
              )}
            </section>
          </>
        )}
      </div>
    </aside>
  );
}
