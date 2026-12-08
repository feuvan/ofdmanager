import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open, save } from "@tauri-apps/plugin-dialog";

export interface PageSummary {
  index: number;
  widthMm: number;
  heightMm: number;
}

export interface OutlineNode {
  title: string;
  pageIndex: number | null;
  expanded: boolean;
  children: OutlineNode[];
}

export interface FontSubstitution {
  declaredFamily: string;
  resolvedFamily: string;
}

export interface CustomDataEntry {
  name: string;
  value: string;
}

export interface PermissionsDto {
  edit: boolean;
  annot: boolean;
  export: boolean;
  signature: boolean;
  watermark: boolean;
  printScreen: boolean;
  printable: boolean;
  printCopies: number;
  validStart: string | null;
  validEnd: string | null;
}

export interface VPreferencesDto {
  pageMode: string | null;
  pageLayout: string | null;
  tabDisplay: string | null;
  hideToolbar: boolean;
  hideMenubar: boolean;
  hideWindowUi: boolean;
  zoomMode: string | null;
  zoom: number | null;
}

export interface AttachmentDto {
  id: string;
  name: string;
  format: string | null;
  creationDate: string | null;
  modDate: string | null;
  sizeBytes: number;
  visible: boolean;
  usage: string;
  fileLoc: string;
}

export interface CustomTagDto {
  namespace: string;
  schemaLoc: string | null;
  fileLoc: string;
  preview: string | null;
}

export interface AnnotationDto {
  id: number;
  pageIndex: number | null;
  annotType: string;
  subtype: string | null;
  creator: string;
  lastModDate: string;
  remark: string | null;
  visible: boolean;
  print: boolean;
}

export interface PageLinkDto {
  pageIndex: number;
  rects: RectMm[];
  kind: "goto" | "uri" | "gotoA";
  targetPageIndex: number | null;
  uri: string | null;
  attachId: string | null;
}

export interface DocBodySummaryDto {
  index: number;
  title: string | null;
  pageCount: number;
}

export interface DocVersionDto {
  id: string;
  index: number;
  current: boolean;
  version: string | null;
  name: string | null;
  creationDate: string | null;
  docRoot: string | null;
  fileCount: number;
}

export interface ExtensionPropertyDto {
  name: string;
  valueType: string | null;
  value: string;
}

export interface ExtensionDto {
  appName: string;
  company: string | null;
  appVersion: string | null;
  date: string | null;
  refId: number;
  properties: ExtensionPropertyDto[];
  extendDataLocs: string[];
}

export interface DocumentSummary {
  filePath: string;
  fileName: string;
  fileSize: number;
  version: string | null;
  docType: string | null;
  docIndex: number;
  documents: DocBodySummaryDto[];
  activeVersionId: string | null;
  versions: DocVersionDto[];
  extensions: ExtensionDto[];
  pageCount: number;
  title: string | null;
  author: string | null;
  subject: string | null;
  abstractText: string | null;
  creator: string | null;
  creationDate: string | null;
  modDate: string | null;
  docId: string | null;
  docUsage: string | null;
  keywords: string[];
  customDatas: CustomDataEntry[];
  permissions: PermissionsDto | null;
  vPreferences: VPreferencesDto | null;
  attachments: AttachmentDto[];
  customTags: CustomTagDto[];
  annotations: AnnotationDto[];
  pageLinks: PageLinkDto[];
  warningCount: number;
  signatureCount: number;
  sealCount: number;
  annotationCount: number;
  warnings: string[];
  fontSubstitutions: FontSubstitution[];
  pages: PageSummary[];
  outline: OutlineNode[];
}

export interface RectMm {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface TextSpanDto {
  text: string;
  x: number;
  y: number;
  w: number;
  h: number;
  fontSizeMm: number;
  vertical: boolean;
}

export interface PageTextDto {
  pageIndex: number;
  widthMm: number;
  heightMm: number;
  fullText: string;
  spans: TextSpanDto[];
}

export interface SearchHitDto {
  pageIndex: number;
  lineIndex: number;
  snippet: string;
  rects: RectMm[];
}

export type DigestStatus =
  | "ok"
  | "mismatch"
  | "fileMissing"
  | "resourceLimit"
  | "readError"
  | "unsupportedMethod"
  | "badCheckValue";

export interface ReferenceReport {
  fileRef: string;
  method: string;
  status: DigestStatus;
}

export interface CertificateInfo {
  subjectCn: string | null;
  subjectOrg: string | null;
  subjectOu: string | null;
  issuerCn: string | null;
  issuerOrg: string | null;
  serialHex: string;
  notBefore: string;
  notAfter: string;
  publicKeyAlg: string;
  selfSigned: boolean;
  sha256Fingerprint: string;
  isCa: boolean;
}

export interface CertChainNode {
  cert: CertificateInfo;
  isTrustAnchor: boolean;
  issuerVerified: boolean;
  revokedReason: string | null;
}

export type AnchorCategory = "root" | "appCa";
export type TrustOrigin = "builtin" | "synced" | "manual";

export interface StoredAnchorRecord {
  fingerprint: string;
  fileName: string;
  sourceName: string;
  enabled: boolean;
  addedAt: string;
  subjectCn: string | null;
  subjectOrg: string | null;
  subjectOu: string | null;
  issuerCn: string | null;
  issuerOrg: string | null;
  serialHex: string;
  notBefore: string;
  notAfter: string;
  publicKeyAlg: string;
  selfSigned: boolean;
  isCa: boolean;
  category: AnchorCategory;
  origin: TrustOrigin;
  sourceUrl: string | null;
  immutable: boolean;
}

export interface ImportTrustAnchorsResult {
  added: number;
  skippedDuplicates: number;
  anchors: StoredAnchorRecord[];
}

export interface StoredCrlRecord {
  fingerprint: string;
  fileName: string;
  sourceName: string;
  enabled: boolean;
  addedAt: string;
  issuerCn: string | null;
  issuerOrg: string | null;
  thisUpdate: string;
  nextUpdate: string | null;
  revokedCount: number;
  signatureAlg: string;
  origin: TrustOrigin;
  sourceUrl: string | null;
}

export interface ImportCrlsResult {
  added: number;
  skippedDuplicates: number;
  crls: StoredCrlRecord[];
}

export interface TrustSyncState {
  lastRootsSyncAt: string | null;
  lastAppCasSyncAt: string | null;
  lastCrlsSyncAt: string | null;
  lastSyncEpochSecs: number | null;
  lastError: string | null;
  autoSyncEnabled: boolean;
}

export interface TrustSyncRequest {
  roots: boolean;
  appCas: boolean;
  crls: boolean;
  force?: boolean;
}

export interface TrustSyncSummary {
  rootsAdded: number;
  rootsSkipped: number;
  appCasAdded: number;
  appCasSkipped: number;
  appCasRejected: number;
  crlsUpdated: number;
  crlsSkipped: number;
  crlsRejected: number;
  warnings: string[];
  syncState: TrustSyncState;
  anchors: StoredAnchorRecord[];
  crls: StoredCrlRecord[];
}

export interface SealMetadata {
  version: number | null;
  vid: string | null;
  esId: string | null;
  name: string | null;
  validStart: string | null;
  validEnd: string | null;
}

export type CryptoStatus =
  | "verified"
  | "dataHashMismatch"
  | "signatureInvalid"
  | "unsupportedAlgorithm"
  | "missingSignedValue"
  | "malformedSignedValue";

export type TrustStatus =
  | "trusted"
  | "certRevoked"
  | "untrustedNoAnchor"
  | "certInvalid"
  | "noCertificate";

export interface SignatureReport {
  id: string;
  signatureType: "seal" | "sign";
  signatureXmlPath: string;
  format: "sesV4" | "sesV1" | "cms" | "unknown";
  provider: string | null;
  signatureMethod: string | null;
  signatureDateTime: string | null;
  integrityOk: boolean;
  dataHashOk: boolean | null;
  cryptoStatus: CryptoStatus;
  cryptoDetail: string | null;
  sealCryptoStatus: CryptoStatus | null;
  trustStatus: TrustStatus;
  trustDetail: string | null;
  sealCertAuthorized: boolean | null;
  validityWarnings: string[];
  uncoveredFiles: string[];
  signerCert: CertificateInfo | null;
  certChain?: CertChainNode[];
  sealInfo: SealMetadata | null;
  references: ReferenceReport[];
}

export interface ExportProgress {
  jobId: string;
  current: number;
  total: number;
}

export type ExportMode = "searchable" | "image" | "image-printpdf" | "png";

export interface ExportPdfRequest {
  jobId: string;
  path: string;
  dpi: number;
  quality: number;
  mode: ExportMode;
  pageRange: string | null;
  pageIndex: number | null;
}

export interface ExportResult {
  path: string;
  pageCount: number;
  fileSize: number;
  dpi: number;
  searchable: boolean;
  mode: string;
}

export type ConflictPolicy = "rename" | "skip" | "overwrite";

export interface BatchExportRequest {
  jobId: string;
  paths: string[];
  outputDir: string | null;
  conflictPolicy: ConflictPolicy;
  dpi: number;
  quality: number;
  searchable: boolean;
}

export type BatchItemStatus =
  | "queued"
  | "running"
  | "done"
  | "skipped"
  | "failed"
  | "cancelled";

export interface BatchItemUpdate {
  jobId: string;
  index: number;
  inputPath: string;
  fileName: string;
  status: BatchItemStatus;
  outputPath: string | null;
  pageCount: number | null;
  fileSize: number | null;
  error: string | null;
}

export interface BatchExportSummary {
  total: number;
  succeeded: number;
  skipped: number;
  failed: number;
  cancelled: boolean;
  items: BatchItemUpdate[];
}

export function isTauriRuntime() {
  return "__TAURI_INTERNALS__" in window;
}

export async function chooseDocument() {
  const path = await open({
    multiple: false,
    directory: false,
    filters: [{ name: "OFD 文档", extensions: ["ofd"] }],
  });
  return typeof path === "string" ? path : null;
}

export async function chooseMultipleDocuments() {
  const selected = await open({
    multiple: true,
    directory: false,
    filters: [{ name: "OFD 文档", extensions: ["ofd"] }],
  });
  if (Array.isArray(selected)) {
    return selected.filter((p): p is string => typeof p === "string");
  }
  return typeof selected === "string" ? [selected] : [];
}

export async function chooseOutputDirectory() {
  const selected = await open({
    multiple: false,
    directory: true,
  });
  return typeof selected === "string" ? selected : null;
}

export async function openDocument(path: string) {
  return invoke<DocumentSummary>("open_document", { path });
}

export async function openLaunchDocument() {
  return invoke<DocumentSummary | null>("open_launch_document");
}

export async function selectDocumentView(
  docIndex: number,
  versionId: string | null,
) {
  return invoke<DocumentSummary>("select_document_view", {
    docIndex,
    versionId,
  });
}

export async function chooseTrustAnchorFiles() {
  const selected = await open({
    multiple: true,
    directory: false,
    filters: [
      {
        name: "X.509 / PKCS#7 证书",
        extensions: ["p7b", "p7c", "cer", "crt", "pem", "der"],
      },
    ],
  });
  if (Array.isArray(selected)) {
    return selected.filter((p): p is string => typeof p === "string");
  }
  return typeof selected === "string" ? [selected] : [];
}

export async function listTrustAnchors() {
  return invoke<StoredAnchorRecord[]>("list_trust_anchors");
}

export async function importTrustAnchors(paths: string[]) {
  return invoke<ImportTrustAnchorsResult>("import_trust_anchors", { paths });
}

export async function toggleTrustAnchor(fingerprint: string, enabled: boolean) {
  return invoke<StoredAnchorRecord[]>("toggle_trust_anchor", {
    fingerprint,
    enabled,
  });
}

export async function removeTrustAnchor(fingerprint: string) {
  return invoke<StoredAnchorRecord[]>("remove_trust_anchor", { fingerprint });
}

export async function chooseCrlFiles() {
  const selected = await open({
    multiple: true,
    directory: false,
    filters: [{ name: "X.509 证书注销列表", extensions: ["crl", "pem"] }],
  });
  if (Array.isArray(selected)) {
    return selected.filter((p): p is string => typeof p === "string");
  }
  return typeof selected === "string" ? [selected] : [];
}

export async function listCrls() {
  return invoke<StoredCrlRecord[]>("list_crls");
}

export async function importCrls(paths: string[]) {
  return invoke<ImportCrlsResult>("import_crls", { paths });
}

export async function toggleCrl(fingerprint: string, enabled: boolean) {
  return invoke<StoredCrlRecord[]>("toggle_crl", { fingerprint, enabled });
}

export async function removeCrl(fingerprint: string) {
  return invoke<StoredCrlRecord[]>("remove_crl", { fingerprint });
}

export async function getTrustSyncState() {
  return invoke<TrustSyncState>("get_trust_sync_state");
}

export async function setTrustAutoSync(enabled: boolean) {
  return invoke<TrustSyncState>("set_trust_auto_sync", { enabled });
}

export async function syncTrustStore(request?: TrustSyncRequest) {
  return invoke<TrustSyncSummary>("sync_trust_store", {
    request: request ?? { roots: true, appCas: true, crls: true, force: false },
  });
}

export async function listenForTrustStoreSynced(
  onSynced: (summary: TrustSyncSummary) => void,
) {
  return listen<TrustSyncSummary>("trust-store-synced", (event) => {
    onSynced(event.payload);
  });
}

export async function closeDocument() {
  return invoke<void>("close_document");
}

export async function renderPage(pageIndex: number, dpi: number) {
  const bytes = await invoke<ArrayBuffer | Uint8Array>("render_page", {
    pageIndex,
    dpi,
  });
  const buffer = bytes instanceof Uint8Array ? bytes.slice().buffer : bytes;
  return new Blob([buffer as ArrayBuffer], { type: "image/png" });
}

export async function getPageText(pageIndex: number) {
  return invoke<PageTextDto>("get_page_text", { pageIndex });
}

export async function searchDocumentText(
  query: string,
  caseSensitive = false,
) {
  return invoke<SearchHitDto[]>("search_document", { query, caseSensitive });
}

export async function verifyDocument(caPaths?: string[]) {
  return invoke<SignatureReport[]>("verify_document", {
    caPaths: caPaths && caPaths.length > 0 ? caPaths : null,
  });
}

export async function exportVerificationReport(
  path: string,
  format: "pdf" | "json",
  caPaths?: string[],
) {
  return invoke<ExportResult>("export_verification_report", {
    path,
    format,
    caPaths: caPaths && caPaths.length > 0 ? caPaths : null,
  });
}

export async function chooseExportDestination(
  fileName: string,
  ext: "pdf" | "png" | "json" = "pdf",
  suffix = "",
) {
  const stem = fileName.replace(/\.ofd$/i, "");
  const defaultName = `${stem}${suffix}.${ext}`;
  const label =
    ext === "png"
      ? "PNG 图像"
      : ext === "json"
        ? "JSON 报告"
        : "PDF 文档";
  return save({
    defaultPath: defaultName,
    filters: [{ name: label, extensions: [ext] }],
  });
}

export async function exportDocumentPdf(request: ExportPdfRequest) {
  return invoke<ExportResult>("export_pdf", { request });
}

export async function cancelExportJob(jobId: string) {
  return invoke<boolean>("cancel_export", { jobId });
}

export async function printDocument(
  pageRange: string | null = null,
  dpi = 300,
) {
  return invoke<void>("print_document", { pageRange, dpi });
}

export async function startBatchExport(request: BatchExportRequest) {
  return invoke<BatchExportSummary>("start_batch_export", { request });
}

export async function revealExportedFile(path: string) {
  return invoke<void>("reveal_item_in_dir", { path });
}

export async function openExportedFile(path: string) {
  return invoke<void>("open_path", { path });
}

export async function chooseAttachmentSaveDestination(
  name: string,
  format: string | null,
) {
  const hasExt = /\.[a-z0-9]{1,8}$/i.test(name);
  const ext = format?.replace(/^\./, "").trim();
  const defaultPath = !hasExt && ext ? `${name}.${ext}` : name;
  return save({
    defaultPath,
  });
}

export async function saveAttachment(attachmentId: string, destPath: string) {
  return invoke<number>("save_attachment", { attachmentId, destPath });
}

export async function openExternalUrl(url: string) {
  return invoke<void>("open_external_url", { url });
}

export async function listenForExportProgress(
  onProgress: (progress: ExportProgress) => void,
) {
  return listen<ExportProgress>("export-progress", (event) => {
    onProgress(event.payload);
  });
}

export async function listenForBatchItemUpdated(
  onUpdate: (update: BatchItemUpdate) => void,
) {
  return listen<BatchItemUpdate>("batch-item-updated", (event) => {
    onUpdate(event.payload);
  });
}

export async function listenForOpenDocumentRequest(
  onRequest: (path: string) => void,
) {
  return listen<string>("open-document-request", (event) => {
    onRequest(event.payload);
  });
}

export async function listenForMenuAction(onAction: (id: string) => void) {
  return listen<string>("menu-action", (event) => {
    onAction(event.payload);
  });
}

export async function listenForFileDrop(
  onDrop: (paths: string[]) => void,
  onDragChange?: (dragging: boolean) => void,
) {
  return getCurrentWebview().onDragDropEvent((event) => {
    if (event.payload.type === "enter" || event.payload.type === "over") {
      onDragChange?.(true);
    } else if (event.payload.type === "leave") {
      onDragChange?.(false);
    } else if (event.payload.type === "drop") {
      onDragChange?.(false);
      onDrop(event.payload.paths);
    }
  });
}
