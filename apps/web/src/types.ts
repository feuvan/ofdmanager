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

export interface FontInfo {
  id: number;
  declaredFamily: string;
  status: "embedded" | "exact" | "substituted" | "missing";
  resolvedFamily: string | null;
}

export interface AttachmentInfo {
  id: string;
  name: string;
  format: string | null;
  sizeBytes: number;
  usage: string;
  fileLoc: string;
}

export interface DocVersion {
  id: string;
  name: string | null;
  current: boolean;
  creationDate: string | null;
}

export interface DocSummary {
  version: string | null;
  docType: string | null;
  docCount: number;
  docIndex: number;
  activeVersionId: string | null;
  versions: DocVersion[];
  title: string | null;
  author: string | null;
  creator: string | null;
  creationDate: string | null;
  modDate: string | null;
  pages: PageSummary[];
  outline: OutlineNode[];
  fonts: FontInfo[];
  needsFallbackFonts: boolean;
  attachments: AttachmentInfo[];
  customDatas: [string, string][];
  customTags: string[];
  signatureCount: number;
  sealCount: number;
  warnings: string[];
  builtinAnchorCount: number;
  customAnchorCount: number;
  customCrlCount: number;
}

export interface RectMm {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface TextLine {
  text: string;
  bbox: RectMm;
  vertical: boolean;
}

export interface PageText {
  pageIndex: number;
  widthMm: number;
  heightMm: number;
  fullText: string;
  lines: TextLine[];
}

export interface SearchHit {
  pageIndex: number;
  snippet: string;
  rects: RectMm[];
}

export interface CertInfo {
  subjectCn: string | null;
  subjectOrg: string | null;
  issuerCn: string | null;
  issuerOrg: string | null;
  serialHex: string;
  notBefore: string;
  notAfter: string;
  publicKeyAlg: string;
  sha256Fingerprint: string;
}

export interface CertChainNode {
  cert: CertInfo;
  isTrustAnchor: boolean;
  issuerVerified: boolean;
  revokedReason: string | null;
}

export interface RefReport {
  fileRef: string;
  method: string;
  status:
    | "ok"
    | "mismatch"
    | "fileMissing"
    | "resourceLimit"
    | "readError"
    | "unsupportedMethod"
    | "badCheckValue";
}

export interface SignatureReport {
  id: string;
  signatureType: "seal" | "sign";
  format: "sesV4" | "sesV1" | "cms" | "unknown";
  provider: string | null;
  signatureMethod: string | null;
  signatureDateTime: string | null;
  integrityOk: boolean;
  dataHashOk: boolean | null;
  cryptoStatus:
    | "verified"
    | "dataHashMismatch"
    | "signatureInvalid"
    | "unsupportedAlgorithm"
    | "missingSignedValue"
    | "malformedSignedValue";
  cryptoDetail: string | null;
  sealCryptoStatus: string | null;
  trustStatus:
    | "trusted"
    | "certRevoked"
    | "untrustedNoAnchor"
    | "certInvalid"
    | "noCertificate";
  trustDetail: string | null;
  sealCertAuthorized: boolean | null;
  validityWarnings: string[];
  uncoveredFiles: string[];
  signerCert: CertInfo | null;
  certChain?: CertChainNode[];
  sealName: string | null;
  references: RefReport[];
}
