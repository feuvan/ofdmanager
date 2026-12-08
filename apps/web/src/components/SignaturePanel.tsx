import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Download,
  FileCheck2,
  KeyRound,
  ShieldAlert,
  ShieldCheck,
  ShieldQuestion,
  Upload,
  X,
} from "lucide-react";
import { useRef, useState } from "react";

import type { DocSummary, SignatureReport } from "../types";

interface SignaturePanelProps {
  summary: DocSummary;
  reports: SignatureReport[];
  busyReport: boolean;
  onClose: () => void;
  onImportCa: (bytes: Uint8Array, fileName: string) => void;
  onImportCrl: (bytes: Uint8Array, fileName: string) => void;
  onExportReport: (format: "json" | "pdf") => void;
}

function formatSigFormat(fmt: SignatureReport["format"]): string {
  switch (fmt) {
    case "sesV4":
      return "GM/T 0031 SES v4";
    case "sesV1":
      return "GM/T 0031 SES v1";
    case "cms":
      return "GM/T 0010 CMS";
    default:
      return "未知格式";
  }
}

function formatCryptoStatus(report: SignatureReport): {
  label: string;
  ok: boolean;
} {
  switch (report.cryptoStatus) {
    case "verified":
      return { label: "密码学签名验证通过", ok: true };
    case "dataHashMismatch":
      return { label: "Signature.xml 绑定摘要不匹配", ok: false };
    case "signatureInvalid":
      return { label: "签名验签失败（篡改或密钥不匹配）", ok: false };
    case "unsupportedAlgorithm":
      return {
        label: `暂不支持的算法${report.cryptoDetail ? ` (${report.cryptoDetail})` : ""}`,
        ok: false,
      };
    case "missingSignedValue":
      return { label: "缺少 SignedValue 文件", ok: false };
    case "malformedSignedValue":
      return {
        label: `签章 ASN.1 结构异常${report.cryptoDetail ? `: ${report.cryptoDetail}` : ""}`,
        ok: false,
      };
  }
}

function formatTrustStatus(report: SignatureReport): {
  label: string;
  tone: "good" | "warn" | "bad";
} {
  switch (report.trustStatus) {
    case "trusted":
      return { label: "证书链已通过受信任 CA 校验", tone: "good" };
    case "certRevoked":
      return {
        label: `证书已被 CRL 吊销${report.trustDetail ? ` (${report.trustDetail})` : ""}`,
        tone: "bad",
      };
    case "untrustedNoAnchor":
      return {
        label: "密码学有效，但颁发机构不在当前信任库中",
        tone: "warn",
      };
    case "certInvalid":
      return {
        label: `证书校验失败${report.trustDetail ? `: ${report.trustDetail}` : ""}`,
        tone: "bad",
      };
    case "noCertificate":
      return { label: "未提取到签名者证书", tone: "warn" };
  }
}

export function SignaturePanel({
  summary,
  reports,
  busyReport,
  onClose,
  onImportCa,
  onImportCrl,
  onExportReport,
}: SignaturePanelProps) {
  const caInputRef = useRef<HTMLInputElement | null>(null);
  const crlInputRef = useRef<HTMLInputElement | null>(null);
  const [expandedRefs, setExpandedRefs] = useState<Record<string, boolean>>({});

  const allCryptoOk =
    reports.length > 0 &&
    reports.every(
      (r) =>
        r.integrityOk &&
        r.cryptoStatus === "verified" &&
        r.trustStatus !== "certRevoked",
    );
  const allTrusted =
    allCryptoOk && reports.every((r) => r.trustStatus === "trusted");

  const handleFilePick = async (
    files: FileList | null,
    handler: (bytes: Uint8Array, name: string) => void,
  ) => {
    if (!files || files.length === 0) return;
    for (const file of Array.from(files)) {
      const bytes = new Uint8Array(await file.arrayBuffer());
      handler(bytes, file.name);
    }
  };

  return (
    <aside className="flex h-full w-full shrink-0 flex-col border-l border-stone-200 bg-white sm:w-[370px] dark:border-stone-800 dark:bg-stone-900">
      <div className="flex items-center justify-between border-b border-stone-200 px-4 py-3 dark:border-stone-800">
        <div className="flex items-center gap-2">
          <ShieldCheck className="h-4 w-4 text-emerald-600 dark:text-emerald-400" />
          <h2 className="text-sm font-semibold text-stone-900 dark:text-stone-100">
            四层电子签章校验
          </h2>
        </div>
        <button
          type="button"
          onClick={onClose}
          className="rounded-md p-1 text-stone-500 hover:bg-stone-100 hover:text-stone-800 dark:text-stone-400 dark:hover:bg-stone-800 dark:hover:text-stone-200"
          aria-label="关闭验签面板"
        >
          <X className="h-4 w-4" />
        </button>
      </div>

      <div className="flex-1 space-y-4 overflow-y-auto p-4 text-xs">
        {/* Trust store summary */}
        <div className="rounded-lg border border-stone-200 bg-stone-50 p-3 dark:border-stone-800 dark:bg-stone-950/60">
          <div className="flex items-center justify-between font-medium text-stone-800 dark:text-stone-200">
            <span className="flex items-center gap-1.5">
              <KeyRound className="h-3.5 w-3.5 text-stone-500" />
              浏览器本地信任库
            </span>
            <span className="rounded-full bg-emerald-100 px-2 py-0.5 text-[11px] font-medium text-emerald-800 dark:bg-emerald-900/40 dark:text-emerald-300">
              纯离线
            </span>
          </div>
          <p className="mt-1.5 leading-relaxed text-stone-600 dark:text-stone-400">
            已内置{" "}
            <strong className="text-stone-900 dark:text-stone-100">
              {summary.builtinAnchorCount}
            </strong>{" "}
            张国家级电子政务根 CA、税务 CA 与国密二级 CA
            {summary.customAnchorCount > 0 && (
              <>
                ，另已导入{" "}
                <strong className="text-stone-900 dark:text-stone-100">
                  {summary.customAnchorCount}
                </strong>{" "}
                张会话 CA
              </>
            )}
            {summary.customCrlCount > 0 && (
              <>
                、{" "}
                <strong className="text-stone-900 dark:text-stone-100">
                  {summary.customCrlCount}
                </strong>{" "}
                份 CRL
              </>
            )}
            。
          </p>
          <div className="mt-2.5 flex flex-wrap gap-2">
            <input
              ref={caInputRef}
              type="file"
              multiple
              accept=".cer,.crt,.pem,.der,.p7b,.p7c"
              className="hidden"
              onChange={(e) => {
                void handleFilePick(e.target.files, onImportCa);
                e.target.value = "";
              }}
            />
            <button
              type="button"
              onClick={() => caInputRef.current?.click()}
              className="inline-flex items-center gap-1 rounded-md border border-stone-300 bg-white px-2.5 py-1 text-[11px] font-medium text-stone-700 hover:bg-stone-100 dark:border-stone-700 dark:bg-stone-900 dark:text-stone-200 dark:hover:bg-stone-800"
            >
              <Upload className="h-3 w-3" />
              导入 CA 证书
            </button>

            <input
              ref={crlInputRef}
              type="file"
              multiple
              accept=".crl,.pem,.der"
              className="hidden"
              onChange={(e) => {
                void handleFilePick(e.target.files, onImportCrl);
                e.target.value = "";
              }}
            />
            <button
              type="button"
              onClick={() => crlInputRef.current?.click()}
              className="inline-flex items-center gap-1 rounded-md border border-stone-300 bg-white px-2.5 py-1 text-[11px] font-medium text-stone-700 hover:bg-stone-100 dark:border-stone-700 dark:bg-stone-900 dark:text-stone-200 dark:hover:bg-stone-800"
            >
              <Upload className="h-3 w-3" />
              导入 CRL 吊销列表
            </button>
          </div>
        </div>

        {/* Overall verdict */}
        {reports.length === 0 ? (
          <div className="rounded-lg border border-dashed border-stone-300 p-5 text-center text-stone-500 dark:border-stone-700 dark:text-stone-400">
            <FileCheck2 className="mx-auto mb-2 h-6 w-6 opacity-60" />
            <p className="font-medium text-stone-700 dark:text-stone-300">
              当前文档不包含电子签章或数字签名
            </p>
            <p className="mt-1 text-[11px]">
              可点击首页的「国密电子签章示例」体验 SM2 / SES v4 四层验签。
            </p>
          </div>
        ) : (
          <>
            <div
              className={`flex items-start gap-2.5 rounded-lg border p-3 ${
                allTrusted
                  ? "border-emerald-200 bg-emerald-50 text-emerald-900 dark:border-emerald-900/60 dark:bg-emerald-950/40 dark:text-emerald-200"
                  : allCryptoOk
                    ? "border-amber-200 bg-amber-50 text-amber-900 dark:border-amber-900/60 dark:bg-amber-950/40 dark:text-amber-200"
                    : "border-red-200 bg-red-50 text-red-900 dark:border-red-900/60 dark:bg-red-950/40 dark:text-red-200"
              }`}
            >
              {allTrusted ? (
                <ShieldCheck className="mt-0.5 h-4 w-4 shrink-0" />
              ) : allCryptoOk ? (
                <ShieldQuestion className="mt-0.5 h-4 w-4 shrink-0" />
              ) : (
                <ShieldAlert className="mt-0.5 h-4 w-4 shrink-0" />
              )}
              <div>
                <div className="font-semibold">
                  {allTrusted
                    ? `全部 ${reports.length} 处签章完整有效且证书链受信任`
                    : allCryptoOk
                      ? `${reports.length} 处签章密码学有效，但存在未授信 CA`
                      : `检测到签章校验异常，请核对下方详情`}
                </div>
                <div className="mt-0.5 text-[11px] opacity-85">
                  校验涵盖文档摘要、Signature.xml 绑定、SM2/RSA 密码学及 X.509 信任链/CRL。
                </div>
              </div>
            </div>

            {/* Individual signature reports */}
            <div className="space-y-3">
              {reports.map((report, idx) => {
                const crypto = formatCryptoStatus(report);
                const trust = formatTrustStatus(report);
                const refOpen = !!expandedRefs[report.id];

                return (
                  <div
                    key={report.id || idx}
                    className="rounded-lg border border-stone-200 bg-white p-3 dark:border-stone-800 dark:bg-stone-950/40"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <div className="font-semibold text-stone-900 dark:text-stone-100">
                        签章 #{idx + 1} · {report.sealName || report.id}
                      </div>
                      <span className="rounded bg-stone-100 px-1.5 py-0.5 font-mono text-[10px] text-stone-600 dark:bg-stone-800 dark:text-stone-300">
                        {formatSigFormat(report.format)}
                      </span>
                    </div>

                    {(report.signatureDateTime || report.provider) && (
                      <div className="mt-1 text-[11px] text-stone-500 dark:text-stone-400">
                        {report.signatureDateTime && (
                          <span>签章时间：{report.signatureDateTime}</span>
                        )}
                        {report.signatureDateTime && report.provider && " · "}
                        {report.provider && <span>厂商：{report.provider}</span>}
                      </div>
                    )}

                    {/* Layer status list */}
                    <div className="mt-2.5 space-y-1.5 border-t border-stone-100 pt-2.5 dark:border-stone-800">
                      <div className="flex items-center gap-1.5">
                        {report.integrityOk ? (
                          <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-emerald-600 dark:text-emerald-400" />
                        ) : (
                          <ShieldAlert className="h-3.5 w-3.5 shrink-0 text-red-600 dark:text-red-400" />
                        )}
                        <span className="text-stone-700 dark:text-stone-300">
                          L1 完整性：
                          {report.integrityOk
                            ? `${report.references.length} 项文件摘要全部一致`
                            : "存在文件被修改或缺失"}
                        </span>
                      </div>

                      <div className="flex items-center gap-1.5">
                        {crypto.ok ? (
                          <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-emerald-600 dark:text-emerald-400" />
                        ) : (
                          <ShieldAlert className="h-3.5 w-3.5 shrink-0 text-red-600 dark:text-red-400" />
                        )}
                        <span className="text-stone-700 dark:text-stone-300">
                          L2 密码学：{crypto.label}
                        </span>
                      </div>

                      <div className="flex items-center gap-1.5">
                        {trust.tone === "good" ? (
                          <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-emerald-600 dark:text-emerald-400" />
                        ) : trust.tone === "warn" ? (
                          <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-amber-600 dark:text-amber-400" />
                        ) : (
                          <ShieldAlert className="h-3.5 w-3.5 shrink-0 text-red-600 dark:text-red-400" />
                        )}
                        <span className="text-stone-700 dark:text-stone-300">
                          L3 信任链：{trust.label}
                        </span>
                      </div>

                      {report.sealCertAuthorized !== null && (
                        <div className="flex items-center gap-1.5">
                          {report.sealCertAuthorized ? (
                            <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-emerald-600 dark:text-emerald-400" />
                          ) : (
                            <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-amber-600 dark:text-amber-400" />
                          )}
                          <span className="text-stone-700 dark:text-stone-300">
                            印章授权列表：
                            {report.sealCertAuthorized
                              ? "签章人证书在印章 certList 授权内"
                              : "签章人证书未匹配印章 certList"}
                          </span>
                        </div>
                      )}
                    </div>

                    {/* Certificate details */}
                    {report.signerCert && (
                      <div className="mt-2.5 rounded bg-stone-50 p-2 text-[11px] leading-relaxed text-stone-600 dark:bg-stone-900 dark:text-stone-400">
                        <div>
                          <span className="text-stone-400">签发给：</span>
                          <span className="font-medium text-stone-800 dark:text-stone-200">
                            {report.signerCert.subjectCn ||
                              report.signerCert.subjectOrg ||
                              "未知主体"}
                          </span>
                        </div>
                        <div>
                          <span className="text-stone-400">颁发者：</span>
                          {report.signerCert.issuerCn ||
                            report.signerCert.issuerOrg ||
                            "未知 CA"}
                        </div>
                        <div>
                          <span className="text-stone-400">算法 / 有效期：</span>
                          {report.signerCert.publicKeyAlg} ·{" "}
                          {report.signerCert.notBefore.slice(0, 10)} ~{" "}
                          {report.signerCert.notAfter.slice(0, 10)}
                        </div>
                        <div className="truncate font-mono text-[10px] text-stone-400">
                          SHA-256: {report.signerCert.sha256Fingerprint}
                        </div>
                      </div>
                    )}

                    {/* Multi-hop certificate chain tree */}
                    {report.certChain && report.certChain.length > 0 && (
                      <div className="mt-2.5 rounded border border-stone-200/80 bg-stone-50/70 p-2 text-[11px] dark:border-stone-800 dark:bg-stone-900/60">
                        <div className="mb-1.5 font-medium text-stone-700 dark:text-stone-300">
                          证书信任链（{report.certChain.length} 级）
                        </div>
                        <div className="space-y-1.5">
                          {report.certChain.map((node, hopIdx) => (
                            <div
                              key={`${node.cert.sha256Fingerprint}-${hopIdx}`}
                              style={{ paddingLeft: `${hopIdx * 10}px` }}
                              className="flex items-start gap-1.5"
                            >
                              <span className="mt-0.5 shrink-0 font-mono text-[10px] text-stone-400">
                                {hopIdx === 0 ? "•" : "↳"}
                              </span>
                              <div className="min-w-0 flex-1">
                                <div className="flex flex-wrap items-center gap-1">
                                  <span className="truncate font-medium text-stone-800 dark:text-stone-200">
                                    {node.cert.subjectCn ||
                                      node.cert.subjectOrg ||
                                      "未知证书"}
                                  </span>
                                  {node.isTrustAnchor && (
                                    <span className="rounded bg-emerald-100 px-1 py-0.2 text-[9px] font-medium text-emerald-700 dark:bg-emerald-950 dark:text-emerald-300">
                                      信任锚
                                    </span>
                                  )}
                                  {node.revokedReason && (
                                    <span className="rounded bg-red-100 px-1 py-0.2 text-[9px] font-medium text-red-700 dark:bg-red-950 dark:text-red-300">
                                      已吊销
                                    </span>
                                  )}
                                  {!node.revokedReason && node.issuerVerified && (
                                    <span className="rounded bg-stone-200/80 px-1 py-0.2 text-[9px] text-stone-600 dark:bg-stone-800 dark:text-stone-300">
                                      已验签
                                    </span>
                                  )}
                                </div>
                                <div className="text-[10px] text-stone-400">
                                  {node.cert.publicKeyAlg} ·{" "}
                                  {node.cert.notBefore.slice(0, 10)} ~{" "}
                                  {node.cert.notAfter.slice(0, 10)}
                                </div>
                              </div>
                            </div>
                          ))}
                        </div>
                      </div>
                    )}

                    {/* Warnings & uncovered files */}
                    {report.validityWarnings.length > 0 && (
                      <div className="mt-2 space-y-1 rounded bg-amber-50 p-2 text-[11px] text-amber-800 dark:bg-amber-950/40 dark:text-amber-300">
                        {report.validityWarnings.map((w, i) => (
                          <div key={i}>• {w}</div>
                        ))}
                      </div>
                    )}
                    {report.uncoveredFiles.length > 0 && (
                      <div className="mt-2 rounded bg-amber-50 p-2 text-[11px] text-amber-800 dark:bg-amber-950/40 dark:text-amber-300">
                        存在 {report.uncoveredFiles.length} 个未被本次签名保护的包内文件。
                      </div>
                    )}

                    {/* Expandable reference digests */}
                    {report.references.length > 0 && (
                      <div className="mt-2">
                        <button
                          type="button"
                          onClick={() =>
                            setExpandedRefs((prev) => ({
                              ...prev,
                              [report.id]: !prev[report.id],
                            }))
                          }
                          className="inline-flex items-center gap-1 text-[11px] font-medium text-stone-500 hover:text-stone-800 dark:text-stone-400 dark:hover:text-stone-200"
                        >
                          {refOpen ? (
                            <ChevronDown className="h-3.5 w-3.5" />
                          ) : (
                            <ChevronRight className="h-3.5 w-3.5" />
                          )}
                          查看保护文件清单（{report.references.length}）
                        </button>
                        {refOpen && (
                          <div className="mt-1.5 max-h-36 space-y-1 overflow-y-auto rounded border border-stone-100 bg-stone-50 p-2 font-mono text-[10px] dark:border-stone-800 dark:bg-stone-900">
                            {report.references.map((rf, i) => (
                              <div
                                key={i}
                                className="flex items-center justify-between gap-2"
                              >
                                <span className="truncate text-stone-600 dark:text-stone-300">
                                  {rf.fileRef}
                                </span>
                                <span
                                  className={
                                    rf.status === "ok"
                                      ? "shrink-0 text-emerald-600 dark:text-emerald-400"
                                      : "shrink-0 text-red-600 dark:text-red-400"
                                  }
                                >
                                  {rf.status}
                                </span>
                              </div>
                            ))}
                          </div>
                        )}
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          </>
        )}
      </div>

      {/* Export verification report footer */}
      <div className="border-t border-stone-200 p-3 dark:border-stone-800">
        <div className="grid grid-cols-2 gap-2">
          <button
            type="button"
            disabled={busyReport}
            onClick={() => onExportReport("json")}
            className="inline-flex items-center justify-center gap-1.5 rounded-lg border border-stone-300 bg-white px-3 py-2 text-xs font-medium text-stone-700 hover:bg-stone-50 disabled:opacity-50 dark:border-stone-700 dark:bg-stone-900 dark:text-stone-200 dark:hover:bg-stone-800"
          >
            <Download className="h-3.5 w-3.5" />
            导出 JSON 报告
          </button>
          <button
            type="button"
            disabled={busyReport}
            onClick={() => onExportReport("pdf")}
            className="inline-flex items-center justify-center gap-1.5 rounded-lg bg-stone-900 px-3 py-2 text-xs font-medium text-white hover:bg-stone-800 disabled:opacity-50 dark:bg-stone-100 dark:text-stone-900 dark:hover:bg-stone-200"
          >
            <Download className="h-3.5 w-3.5" />
            导出 PDF 报告
          </button>
        </div>
      </div>
    </aside>
  );
}
