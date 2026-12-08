//! Signature verification (GB/T 33190-2016 §18, GB/T 38540-2020, GM/T 0031-2014,
//! GM/T 0010-2012).
//!
//! Performs honest, multi-layer verification without performing any filesystem
//! or network I/O (keeping `ofd-core` pure and `wasm32`-compatible):
//!
//! 1. **Protected file digest integrity** (`SignedInfo/References/Reference`):
//!    Recomputes every referenced file's digest (`SM3`, `SHA-1`, `SHA-256`, `MD5`)
//!    against `CheckValue`.
//! 2. **`Signature.xml` digest binding (`dataHash` / `messageDigest`)**:
//!    Compares the hash inside `SignedValue.dat` against the actual bytes of
//!    `Signature.xml`.
//! 3. **SM2 cryptographic signature authenticity (`sm3WithSM2`)**:
//!    Verifies the `SES_Signature` (v1/v4) or CMS `SignedData` signature over
//!    `TBS_Sign` / `signedAttrs` using the embedded X.509 signer certificate's
//!    SM2 public key (GM/T 0009 default user ID `1234567812345678`), and also
//!    verifies the inner `SESeal` maker signature when present.
//! 4. **X.509 certificate metadata & optional CA trust chain**:
//!    Parses subject, issuer, serial number, validity period, and checks whether
//!    the signer certificate chains to caller-supplied `trust_anchors`. When no
//!    trust anchors are supplied, the report honestly distinguishes
//!    `TrustStatus::UntrustedNoAnchor` from CA-trusted verification.

use base64::Engine;
use der::{Decode, Encode, Tagged};
use digest::Digest;
use sm2::dsa::{signature::Verifier, Signature as Sm2Signature, VerifyingKey as Sm2VerifyingKey};
use x509_cert::{crl::CertificateList, Certificate};

use crate::container::{Container, ContainerLimits};
use crate::error::{OfdError, Result};
use crate::model::{Signature, SignatureType};
use crate::ses::{
    decode_cms_signed_data, decode_oid_bytes, decode_pkcs7_certificates, decode_ses_seal_der,
    decode_ses_signature, decode_sm2_rs_64, CmsSignerId,
};

/// Default SM2 distinguishing identifier per GM/T 0009-2012 §10.
const SM2_DEFAULT_DISTID: &str = "1234567812345678";
const OID_SM3_WITH_SM2: &str = "1.2.156.10197.1.501";
const OID_SM2_SIGN: &str = "1.2.156.10197.1.301.1";
const OID_SM2_CURVE: &str = "1.2.156.10197.1.301";
const OID_EC_PUBLIC_KEY: &str = "1.2.840.10045.2.1";
const OID_RSA_ENCRYPTION: &str = "1.2.840.113549.1.1.1";
const OID_MD5_WITH_RSA: &str = "1.2.840.113549.1.1.4";
const OID_SHA1_WITH_RSA: &str = "1.2.840.113549.1.1.5";
const OID_SHA256_WITH_RSA: &str = "1.2.840.113549.1.1.11";
const OID_SHA384_WITH_RSA: &str = "1.2.840.113549.1.1.12";
const OID_SHA512_WITH_RSA: &str = "1.2.840.113549.1.1.13";
const OID_CN: &str = "2.5.4.3";
const OID_O: &str = "2.5.4.10";
const OID_OU: &str = "2.5.4.11";

/// Per-reference digest check outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DigestStatus {
    /// File present and its digest matches `CheckValue`.
    Ok,
    /// File present but the digest differs — the file was modified.
    Mismatch,
    /// The protected file is missing from the package.
    FileMissing,
    /// Reading the protected files exceeded the configured container budget.
    ResourceLimit,
    /// The entry exists but ZIP decoding, CRC validation, or I/O failed.
    ReadError,
    /// The declared digest algorithm is not supported here.
    UnsupportedMethod,
    /// `CheckValue` was not valid base64.
    BadCheckValue,
}

/// Result of checking one protected file.
#[derive(Debug, Clone)]
pub struct ReferenceReport {
    pub file_ref: String,
    pub method: String,
    pub status: DigestStatus,
}

/// Recognized cryptographic envelope format of `SignedValue.dat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureFormat {
    /// GB/T 38540-2020 electronic seal signature (v4).
    SesV4,
    /// GM/T 0031-2014 electronic seal signature (v1).
    SesV1,
    /// GM/T 0010-2012 / RFC 5652 CMS SignedData.
    CmsSignedData,
    /// Unrecognized or absent `SignedValue.dat`.
    Unknown,
}

/// Outcome of the mathematical cryptographic signature check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CryptoStatus {
    /// `Signature.xml` binding hash and cryptographic signature both verified.
    Verified,
    /// `SignedValue` hash does not match the actual `Signature.xml` bytes.
    DataHashMismatch,
    /// Cryptographic signature verification failed against the signer's public key.
    SignatureInvalid,
    /// Signature algorithm is not currently supported for local verification.
    UnsupportedAlgorithm(String),
    /// `Signature.xml` has no `SignedValue` path or the entry is missing.
    MissingSignedValue,
    /// `SignedValue` bytes could not be parsed as SES or CMS.
    MalformedSignedValue(String),
}

/// Outcome of X.509 certificate trust-chain assessment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustStatus {
    /// Signer certificate was cryptographically verified against a caller-supplied trust anchor.
    TrustedByAnchor,
    /// Signer certificate (or an issuing CA in its chain) appears on a cryptographically
    /// verified Certificate Revocation List (CRL, RFC 5280 §5).
    CertRevoked(String),
    /// Signer certificate parsed cleanly, but no matching CA trust anchor was supplied.
    UntrustedNoAnchor,
    /// Certificate could not be parsed or had invalid structure.
    CertInvalid(String),
    /// No signer certificate was present in `SignedValue`.
    NoCertificate,
}

/// Parsed human-readable metadata from an X.509 Certificate Revocation List (CRL).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrlInfo {
    pub issuer_cn: Option<String>,
    pub issuer_org: Option<String>,
    pub this_update: String,
    pub next_update: Option<String>,
    pub revoked_count: usize,
    pub signature_alg: String,
    /// Uppercase colon-separated SHA-256 fingerprint of the DER CRL.
    pub sha256_fingerprint: String,
}

/// Parsed human-readable metadata from an X.509 certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateInfo {
    pub subject_cn: Option<String>,
    pub subject_org: Option<String>,
    pub subject_ou: Option<String>,
    pub issuer_cn: Option<String>,
    pub issuer_org: Option<String>,
    pub serial_hex: String,
    pub not_before: String,
    pub not_after: String,
    pub public_key_alg: String,
    pub self_signed: bool,
    /// Uppercase colon-separated SHA-256 fingerprint of the DER certificate.
    pub sha256_fingerprint: String,
    /// True when BasicConstraints (`2.5.29.19`) sets `cA = TRUE`.
    pub is_ca: bool,
}

/// One hop in the resolved X.509 certificate chain (leaf → intermediate CA(s) → root CA).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertChainNode {
    pub cert: CertificateInfo,
    /// True if this certificate matched a caller-supplied trust anchor.
    pub is_trust_anchor: bool,
    /// True if this certificate's signature was cryptographically verified by
    /// its issuer in the chain (or self-verified for a trusted self-signed root).
    pub issuer_verified: bool,
    /// Revocation detail when this certificate appeared on a verified CRL.
    pub revoked_reason: Option<String>,
}

/// Metadata extracted from an embedded GB/T 38540 / GM/T 0031 `SESeal`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealMetadata {
    pub version: Option<i64>,
    pub vid: Option<String>,
    pub es_id: Option<String>,
    pub name: Option<String>,
    pub seal_type: Option<i64>,
    pub valid_start: Option<String>,
    pub valid_end: Option<String>,
    pub maker_cert: Option<CertificateInfo>,
}

/// Options controlling [`verify_with_options`].
#[derive(Debug, Clone, Default)]
pub struct VerifyOptions {
    pub limits: ContainerLimits,
    /// Optional DER-encoded CA root/issuer X.509 certificates trusted by the host.
    pub trust_anchors: Vec<Vec<u8>>,
    /// Optional DER-encoded X.509 Certificate Revocation Lists (CRLs) checked
    /// against every certificate along the signer's trust chain.
    pub crls: Vec<Vec<u8>>,
}

/// Full multi-layer verification result for one signature.
#[derive(Debug, Clone)]
pub struct SignatureReport {
    pub id: String,
    pub sig_type: SignatureType,
    pub signature_xml_path: String,
    pub provider: Option<String>,
    pub signature_method: Option<String>,
    pub signature_date_time: Option<String>,
    pub references: Vec<ReferenceReport>,
    pub format: SignatureFormat,
    /// Whether `SignedValue`'s `dataHash`/`messageDigest` matched `Signature.xml`.
    pub data_hash_ok: Option<bool>,
    /// Mathematical verification status of the document signature.
    pub crypto_status: CryptoStatus,
    /// Mathematical verification status of the inner `SESeal` maker signature (if Seal).
    pub seal_crypto_status: Option<CryptoStatus>,
    /// Decoded seal metadata (when `SignedValue` is a SES envelope).
    pub seal_info: Option<SealMetadata>,
    /// Parsed signer X.509 certificate metadata.
    pub signer_cert: Option<CertificateInfo>,
    /// Resolved certificate chain from signer leaf up to the issuing/root CA(s).
    pub cert_chain: Vec<CertChainNode>,
    /// Honest CA trust-chain status (supports multi-level intermediate chains).
    pub trust_status: TrustStatus,
    /// Whether the signer certificate is authorized by `SESeal.certList`
    /// (`None` when the seal carries no `certList` or signature is not SES).
    pub seal_cert_authorized: Option<bool>,
    /// Deterministic validity-window diagnostics comparing signing time against
    /// signer certificate `[notBefore, notAfter]` and `SESeal` `[validStart, validEnd]`.
    pub validity_warnings: Vec<String>,
    /// Package files outside this signature's own envelope that are NOT covered
    /// by `SignedInfo/References` (helps detect unsigned injected pages/attachments).
    pub uncovered_files: Vec<String>,
}

impl SignatureReport {
    /// True when every protected file is present and matches its digest.
    pub fn integrity_ok(&self) -> bool {
        !self.references.is_empty() && self.references.iter().all(|r| r.status == DigestStatus::Ok)
    }

    /// True when file digests, `Signature.xml` binding, mathematical
    /// cryptographic signature verification, and (when present) inner `SESeal`
    /// maker-signature verification all succeeded.
    pub fn crypto_ok(&self) -> bool {
        self.integrity_ok()
            && self.crypto_status == CryptoStatus::Verified
            && self
                .seal_crypto_status
                .as_ref()
                .is_none_or(|status| *status == CryptoStatus::Verified)
    }
}

/// Verify file-digest integrity and cryptographic authenticity of each signature
/// against the package bytes using default limits and no trust anchors.
pub fn verify(ofd_bytes: Vec<u8>, signatures: &[Signature]) -> Result<Vec<SignatureReport>> {
    verify_with_options(ofd_bytes, signatures, VerifyOptions::default())
}

/// Verify file digests and cryptographic authenticity with caller-selected ZIP/read limits.
pub fn verify_with_limits(
    ofd_bytes: Vec<u8>,
    signatures: &[Signature],
    limits: ContainerLimits,
) -> Result<Vec<SignatureReport>> {
    verify_with_options(
        ofd_bytes,
        signatures,
        VerifyOptions {
            limits,
            trust_anchors: Vec::new(),
            crls: Vec::new(),
        },
    )
}

/// Parse one or more X.509 certificates from PEM (`-----BEGIN CERTIFICATE-----`),
/// PEM PKCS#7 (`-----BEGIN PKCS7-----`), DER PKCS#7 / `.p7b` / `.p7c` bundles
/// (such as China Tax `taxca.p7b`), or raw DER `.cer`/`.crt`/`.der` bytes for
/// use in [`VerifyOptions::trust_anchors`].
pub fn parse_trust_anchors_pem_or_der(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    fn push_valid(
        der: Vec<u8>,
        out: &mut Vec<Vec<u8>>,
        seen: &mut std::collections::HashSet<Vec<u8>>,
    ) {
        if Certificate::from_der(&der).is_ok() && seen.insert(der.clone()) {
            out.push(der);
        }
    }

    if let Ok(text) = std::str::from_utf8(bytes) {
        if text.contains("-----BEGIN CERTIFICATE-----") || text.contains("-----BEGIN PKCS7-----") {
            enum BlockKind {
                Cert,
                Pkcs7,
            }
            let mut active: Option<BlockKind> = None;
            let mut b64 = String::new();
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed == "-----BEGIN CERTIFICATE-----" {
                    active = Some(BlockKind::Cert);
                    b64.clear();
                } else if trimmed == "-----BEGIN PKCS7-----" {
                    active = Some(BlockKind::Pkcs7);
                    b64.clear();
                } else if trimmed == "-----END CERTIFICATE-----" {
                    if matches!(active, Some(BlockKind::Cert)) {
                        if let Ok(der) = base64::engine::general_purpose::STANDARD.decode(&b64) {
                            push_valid(der, &mut out, &mut seen);
                        }
                    }
                    active = None;
                    b64.clear();
                } else if trimmed == "-----END PKCS7-----" {
                    if matches!(active, Some(BlockKind::Pkcs7)) {
                        if let Ok(p7_der) = base64::engine::general_purpose::STANDARD.decode(&b64) {
                            for cert_der in decode_pkcs7_certificates(&p7_der) {
                                push_valid(cert_der, &mut out, &mut seen);
                            }
                        }
                    }
                    active = None;
                    b64.clear();
                } else if active.is_some() {
                    b64.push_str(trimmed);
                }
            }
            if !out.is_empty() {
                return out;
            }
        }
    }

    // Try DER PKCS#7 / .p7b / .p7c certificate bundle first.
    let p7_certs = decode_pkcs7_certificates(bytes);
    if !p7_certs.is_empty() {
        for cert_der in p7_certs {
            push_valid(cert_der, &mut out, &mut seen);
        }
        if !out.is_empty() {
            return out;
        }
    }

    // Fallback 1: single raw DER X.509 certificate.
    push_valid(bytes.to_vec(), &mut out, &mut seen);
    if !out.is_empty() {
        return out;
    }

    // Fallback 2: bare Base64 without PEM headers (used by China's official
    // rootca.gov.cn `.cer` files — raw `MII...` Base64-encoded DER or PKCS#7).
    let compact: Vec<u8> = bytes
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if !compact.is_empty() {
        if let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(&compact) {
            let p7 = decode_pkcs7_certificates(&decoded);
            if !p7.is_empty() {
                for cert_der in p7 {
                    push_valid(cert_der, &mut out, &mut seen);
                }
            } else {
                push_valid(decoded, &mut out, &mut seen);
            }
        }
    }
    out
}

/// Inspect a DER-encoded X.509 certificate and return its metadata (subject,
/// issuer, validity, algorithm, CA flag, and SHA-256 fingerprint).
pub fn inspect_certificate_der(der: &[u8]) -> Option<CertificateInfo> {
    let (info, _, _, _) = parse_and_check_cert(der, &[], &[], &[]);
    info
}

/// Parse one or more X.509 CRLs from DER (`.crl`), PEM (`-----BEGIN X509 CRL-----`),
/// or bare Base64 bytes for use in [`VerifyOptions::crls`].
pub fn parse_crls_pem_or_der(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    fn push_valid(
        der: Vec<u8>,
        out: &mut Vec<Vec<u8>>,
        seen: &mut std::collections::HashSet<Vec<u8>>,
    ) {
        if CertificateList::from_der(&der).is_ok() && seen.insert(der.clone()) {
            out.push(der);
        }
    }

    if let Ok(text) = std::str::from_utf8(bytes) {
        if text.contains("-----BEGIN X509 CRL-----") {
            let mut active = false;
            let mut b64 = String::new();
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed == "-----BEGIN X509 CRL-----" {
                    active = true;
                    b64.clear();
                } else if trimmed == "-----END X509 CRL-----" {
                    if active {
                        if let Ok(der) = base64::engine::general_purpose::STANDARD.decode(&b64) {
                            push_valid(der, &mut out, &mut seen);
                        }
                    }
                    active = false;
                    b64.clear();
                } else if active {
                    b64.push_str(trimmed);
                }
            }
            if !out.is_empty() {
                return out;
            }
        }
    }

    push_valid(bytes.to_vec(), &mut out, &mut seen);
    if !out.is_empty() {
        return out;
    }

    let compact: Vec<u8> = bytes
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if !compact.is_empty() {
        if let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(&compact) {
            push_valid(decoded, &mut out, &mut seen);
        }
    }
    out
}

/// Inspect a DER-encoded X.509 CRL and return its summary metadata.
pub fn inspect_crl_der(der: &[u8]) -> Option<CrlInfo> {
    let crl = CertificateList::from_der(der).ok()?;
    let issuer_cn = find_rdn_attr(&crl.tbs_cert_list.issuer, OID_CN);
    let issuer_org = find_rdn_attr(&crl.tbs_cert_list.issuer, OID_O);
    let this_update = crl.tbs_cert_list.this_update.to_string();
    let next_update = crl.tbs_cert_list.next_update.map(|t| t.to_string());
    let revoked_count = crl
        .tbs_cert_list
        .revoked_certificates
        .as_ref()
        .map_or(0, Vec::len);
    let sig_oid = crl.signature_algorithm.oid.to_string();
    let signature_alg = match sig_oid.as_str() {
        OID_SM3_WITH_SM2 => "SM3withSM2".to_string(),
        OID_SHA256_WITH_RSA => "SHA256withRSA".to_string(),
        OID_SHA1_WITH_RSA => "SHA1withRSA".to_string(),
        OID_SHA384_WITH_RSA => "SHA384withRSA".to_string(),
        OID_SHA512_WITH_RSA => "SHA512withRSA".to_string(),
        OID_MD5_WITH_RSA => "MD5withRSA".to_string(),
        _ => sig_oid,
    };
    let sha256_fingerprint = sha2::Sha256::digest(der)
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":");
    Some(CrlInfo {
        issuer_cn,
        issuer_org,
        this_update,
        next_update,
        revoked_count,
        signature_alg,
        sha256_fingerprint,
    })
}

/// An authoritative root CA certificate compiled directly into the binary via
/// `include_bytes!`, protecting the trust root against local filesystem hooks.
#[derive(Debug, Clone)]
pub struct BuiltinRootCert {
    pub label: &'static str,
    pub source_url: &'static str,
    pub der: Vec<u8>,
}

const BUILTIN_NRCAC_ROOTS: &[(&str, &str, &[u8])] = &[
    (
        "国家电子认证根证书 · 社会公众应用 (SM2, 2054)",
        "https://www.rootca.gov.cn/CAzs/gCAzs/gjdzrzgzsyqh/list.shtml",
        include_bytes!("../assets/roots/nrcac-public-sm2-2054.der"),
    ),
    (
        "国家电子认证根证书 · 公务人员应用 (SM2, 2054)",
        "https://www.rootca.gov.cn/CAzs/gCAzs/gjdzrzgzsyqh/list.shtml",
        include_bytes!("../assets/roots/nrcac-civil-servant-sm2-2054.der"),
    ),
    (
        "国家电子认证根证书 · 设备应用 (SM2, 2054)",
        "https://www.rootca.gov.cn/CAzs/gCAzs/gjdzrzgzsyqh/list.shtml",
        include_bytes!("../assets/roots/nrcac-device-sm2-2054.der"),
    ),
    (
        "国家电子认证根证书 · 社会公众应用 (RSA, 原有效期)",
        "https://www.rootca.gov.cn/CAzs/gCAzs/gjdzrzgzswyq/list.shtml",
        include_bytes!("../assets/roots/nrcac-public-rsa-2025.der"),
    ),
    (
        "国家电子认证根证书 · 社会公众应用 (SM2, 2042)",
        "https://www.rootca.gov.cn/CAzs/gCAzs/gjdzrzgzswyq/list.shtml",
        include_bytes!("../assets/roots/nrcac-public-sm2-2042.der"),
    ),
    (
        "国家电子认证根证书 · 公务人员应用 (SM2, 2044)",
        "https://www.rootca.gov.cn/CAzs/gCAzs/gjdzrzgzswyq/list.shtml",
        include_bytes!("../assets/roots/nrcac-civil-servant-sm2-2044.der"),
    ),
    (
        "国家电子认证根证书 · 设备应用 (SM2, 2044)",
        "https://www.rootca.gov.cn/CAzs/gCAzs/gjdzrzgzswyq/list.shtml",
        include_bytes!("../assets/roots/nrcac-device-sm2-2044.der"),
    ),
];

const BUILTIN_CHINATAX_P7B: &[u8] = include_bytes!("../assets/roots/chinatax-ca.p7b");

/// Return all compiled-in national root CA certificates (NRCAC SM2/RSA roots +
/// China Tax electronic invoice CA bundle).
///
/// Because these bytes live in read-only binary `.rodata`, they cannot be
/// replaced by filesystem hooks and serve as the cryptographic root of trust
/// for verifying synced operating CAs and CRLs.
pub fn builtin_root_anchors() -> Vec<BuiltinRootCert> {
    let mut out = Vec::with_capacity(BUILTIN_NRCAC_ROOTS.len() + 4);
    let mut seen = std::collections::HashSet::new();
    for &(label, source_url, der) in BUILTIN_NRCAC_ROOTS {
        if Certificate::from_der(der).is_ok() && seen.insert(der.to_vec()) {
            out.push(BuiltinRootCert {
                label,
                source_url,
                der: der.to_vec(),
            });
        }
    }
    for der in parse_trust_anchors_pem_or_der(BUILTIN_CHINATAX_P7B) {
        if seen.insert(der.clone()) {
            out.push(BuiltinRootCert {
                label: "国家税务总局电子发票 CA 证书",
                source_url: "https://inv-veri.chinatax.gov.cn/fpcygzfw/static_res/files/download/zhfwpt/taxca.p7b",
                der,
            });
        }
    }
    out
}

const BUILTIN_APP_CAS: &[(&str, &str, &[u8])] = &[
    (
        "西部安全认证中心一级运营 CA (CWCA SM2)",
        "https://www.rootca.gov.cn/CAzs/yyCAzs/list.shtml",
        include_bytes!("../assets/roots/cwca-sm2.der"),
    ),
    (
        "西部安全认证中心二级子 CA · 宁夏/民航中航信 (NXCA SM2)",
        "https://cwca.aisino.com/387239352241226944.html?no=71757ceb22369a60fd",
        include_bytes!("../assets/roots/cwca-nxca-sm2.der"),
    ),
    (
        "西部安全认证中心二级子 CA · 航天信息 (HXCA/aica SM2)",
        "https://cwca.aisino.com/387239352241226944.html?no=71757ceb22369a60fd",
        include_bytes!("../assets/roots/cwca-hxca-aisino-sm2.der"),
    ),
    (
        "西部安全认证中心二级子 CA · 政务 (ZWCA SM2)",
        "https://cwca.aisino.com/387239352241226944.html?no=71757ceb22369a60fd",
        include_bytes!("../assets/roots/cwca-zwca-sm2.der"),
    ),
    (
        "西部安全认证中心二级子 CA · 西藏 (XZCA SM2)",
        "https://cwca.aisino.com/387239352241226944.html?no=71757ceb22369a60fd",
        include_bytes!("../assets/roots/cwca-xzca-sm2.der"),
    ),
    (
        "西部安全认证中心二级子 CA · 国家粮食局 (LSCA SM2)",
        "https://cwca.aisino.com/387239352241226944.html?no=71757ceb22369a60fd",
        include_bytes!("../assets/roots/cwca-lsca-sm2.der"),
    ),
];

/// Return compiled-in operating & Level-2 sub-CA certificates that chain
/// cryptographically to [`builtin_root_anchors`] (e.g. CWCA / NXCA / AISINO
/// HXCA SM2 chains used by CAAC airline e-tickets and AISINO invoices).
pub fn builtin_app_ca_anchors() -> Vec<BuiltinRootCert> {
    let mut out = Vec::with_capacity(BUILTIN_APP_CAS.len());
    let mut seen = std::collections::HashSet::new();
    for &(label, source_url, der) in BUILTIN_APP_CAS {
        if Certificate::from_der(der).is_ok() && seen.insert(der.to_vec()) {
            out.push(BuiltinRootCert {
                label,
                source_url,
                der: der.to_vec(),
            });
        }
    }
    out
}

/// Cryptographically check whether `cert_der` is directly signed by any
/// certificate in `issuer_ders` (SM2-with-SM3 or RSA PKCS#1 v1.5).
pub fn verify_cert_signed_by_any(cert_der: &[u8], issuer_ders: &[Vec<u8>]) -> bool {
    let Ok(child) = Certificate::from_der(cert_der) else {
        return false;
    };
    issuer_ders.iter().any(|issuer_der| {
        Certificate::from_der(issuer_der)
            .map(|issuer| verify_cert_issued_by(&child, &issuer))
            .unwrap_or(false)
    })
}

/// Cryptographically check whether `cert_der` chains up (1..=6 hops) through
/// `intermediates` to any trusted root CA in `trust_roots` (SM2 or RSA).
pub fn verify_cert_chains_to_any(
    cert_der: &[u8],
    intermediates: &[Vec<u8>],
    trust_roots: &[Vec<u8>],
) -> bool {
    let Ok(leaf) = Certificate::from_der(cert_der) else {
        return false;
    };
    let root_certs: Vec<Certificate> = trust_roots
        .iter()
        .filter_map(|d| Certificate::from_der(d).ok())
        .collect();
    if root_certs.is_empty() {
        return false;
    }
    let inter_certs: Vec<Certificate> = intermediates
        .iter()
        .filter_map(|d| Certificate::from_der(d).ok())
        .collect();
    check_trust_chain(&leaf, &inter_certs, &root_certs, &[]) == TrustStatus::TrustedByAnchor
}

/// Cryptographically check whether `cert_der` is a valid self-signed X.509 certificate.
pub fn verify_cert_self_signed(cert_der: &[u8]) -> bool {
    let Ok(cert) = Certificate::from_der(cert_der) else {
        return false;
    };
    verify_cert_issued_by(&cert, &cert)
}

/// Cryptographically check whether `crl_der` is genuinely signed by any
/// certificate in `issuer_ders` (SM2-with-SM3 or RSA PKCS#1 v1.5).
pub fn verify_crl_signed_by_any(crl_der: &[u8], issuer_ders: &[Vec<u8>]) -> bool {
    let Ok(crl) = CertificateList::from_der(crl_der) else {
        return false;
    };
    issuer_ders.iter().any(|issuer_der| {
        Certificate::from_der(issuer_der)
            .map(|issuer| verify_crl_issued_by(&crl, &issuer))
            .unwrap_or(false)
    })
}

/// Verify signatures with full control over container limits, trusted CA anchors, and CRLs.
pub fn verify_with_options(
    ofd_bytes: Vec<u8>,
    signatures: &[Signature],
    options: VerifyOptions,
) -> Result<Vec<SignatureReport>> {
    let mut container = Container::open_with_limits(ofd_bytes, options.limits)?;
    let anchors: Vec<Certificate> = options
        .trust_anchors
        .iter()
        .filter_map(|der| Certificate::from_der(der).ok())
        .collect();
    let crls: Vec<CertificateList> = options
        .crls
        .iter()
        .filter_map(|der| CertificateList::from_der(der).ok())
        .collect();
    let all_entries: Vec<String> = container
        .entry_names()
        .into_iter()
        .filter(|name| !name.ends_with('/'))
        .collect();
    Ok(signatures
        .iter()
        .map(|signature| verify_one(&mut container, signature, &anchors, &crls, &all_entries))
        .collect())
}

fn verify_one(
    c: &mut Container,
    sig: &Signature,
    trust_anchors: &[Certificate],
    crls: &[CertificateList],
    all_entries: &[String],
) -> SignatureReport {
    // Layer 1: protected file digests (GB/T 33190 §18.2.2).
    let references: Vec<ReferenceReport> = sig
        .references
        .iter()
        .map(|r| {
            let status = match c.read_absolute_exact(&r.file_ref) {
                Ok(data) => match digest(&r.check_method, &data) {
                    Some(actual) => match decode_check_value(&r.check_value) {
                        Ok(expected) if expected == actual => DigestStatus::Ok,
                        Ok(_) => DigestStatus::Mismatch,
                        Err(_) => DigestStatus::BadCheckValue,
                    },
                    None => DigestStatus::UnsupportedMethod,
                },
                Err(OfdError::ResourceLimit(_)) => DigestStatus::ResourceLimit,
                Err(OfdError::MissingEntry(_)) => DigestStatus::FileMissing,
                Err(_) => DigestStatus::ReadError,
            };
            ReferenceReport {
                file_ref: r.file_ref.clone(),
                method: method_name(&r.check_method).to_string(),
                status,
            }
        })
        .collect();

    // Package integrity coverage audit: list archive files not protected by
    // this signature's References (excluding the signature's own envelope files).
    let mut covered: std::collections::HashSet<String> = sig
        .references
        .iter()
        .map(|r| normalize_coverage_path(&r.file_ref))
        .collect();
    if !sig.base_loc.is_empty() {
        covered.insert(normalize_coverage_path(&sig.base_loc));
    }
    if let Some(sv) = &sig.signed_value_loc {
        covered.insert(normalize_coverage_path(sv));
    }
    if let Some(seal) = &sig.seal_loc {
        covered.insert(normalize_coverage_path(seal));
    }
    let mut uncovered_files: Vec<String> = all_entries
        .iter()
        .filter(|entry| {
            let norm = normalize_coverage_path(entry);
            !covered.contains(&norm) && !norm.to_ascii_lowercase().ends_with("/signatures.xml")
        })
        .cloned()
        .collect();
    uncovered_files.sort();

    // Layers 2–4: Signature.xml hash binding, SM2/RSA math verification, certificate info.
    let crypto_layer = verify_crypto_layer(c, sig, trust_anchors, crls);

    SignatureReport {
        id: sig.id.clone(),
        sig_type: sig.sig_type,
        signature_xml_path: sig.base_loc.clone(),
        provider: sig.provider.clone(),
        signature_method: sig.signature_method.clone(),
        signature_date_time: sig.signature_date_time.clone(),
        references,
        format: crypto_layer.format,
        data_hash_ok: crypto_layer.data_hash_ok,
        crypto_status: crypto_layer.crypto_status,
        seal_crypto_status: crypto_layer.seal_crypto_status,
        seal_info: crypto_layer.seal_info,
        signer_cert: crypto_layer.signer_cert,
        cert_chain: crypto_layer.cert_chain,
        trust_status: crypto_layer.trust_status,
        seal_cert_authorized: crypto_layer.seal_cert_authorized,
        validity_warnings: crypto_layer.validity_warnings,
        uncovered_files,
    }
}

fn normalize_coverage_path(path: &str) -> String {
    path.trim().trim_start_matches('/').replace('\\', "/")
}

struct CryptoLayerOutcome {
    format: SignatureFormat,
    data_hash_ok: Option<bool>,
    crypto_status: CryptoStatus,
    seal_crypto_status: Option<CryptoStatus>,
    seal_info: Option<SealMetadata>,
    signer_cert: Option<CertificateInfo>,
    cert_chain: Vec<CertChainNode>,
    trust_status: TrustStatus,
    seal_cert_authorized: Option<bool>,
    validity_warnings: Vec<String>,
}

impl CryptoLayerOutcome {
    fn missing() -> Self {
        Self {
            format: SignatureFormat::Unknown,
            data_hash_ok: None,
            crypto_status: CryptoStatus::MissingSignedValue,
            seal_crypto_status: None,
            seal_info: None,
            signer_cert: None,
            cert_chain: Vec::new(),
            trust_status: TrustStatus::NoCertificate,
            seal_cert_authorized: None,
            validity_warnings: Vec::new(),
        }
    }
}

fn verify_crypto_layer(
    c: &mut Container,
    sig: &Signature,
    trust_anchors: &[Certificate],
    crls: &[CertificateList],
) -> CryptoLayerOutcome {
    let signed_value_path = sig
        .signed_value_loc
        .as_deref()
        .or(sig.signed_value.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let Some(sv_path) = signed_value_path else {
        return CryptoLayerOutcome::missing();
    };
    let Ok(sv_bytes) = read_entry_flexible(c, sv_path) else {
        return CryptoLayerOutcome::missing();
    };

    let sig_xml_bytes = if !sig.base_loc.is_empty() {
        read_entry_flexible(c, &sig.base_loc).ok()
    } else {
        None
    };

    // 1. Try GB/T 38540 v4 / GM/T 0031 v1 SES_Signature.
    if let Some(ses) = decode_ses_signature(&sv_bytes) {
        let format = if ses.version == 1 {
            SignatureFormat::SesV1
        } else {
            SignatureFormat::SesV4
        };
        let data_hash_ok = sig_xml_bytes.as_deref().map(|xml| {
            let expected = &ses.data_hash;
            matches_signature_xml_hash(expected, &ses.sign_alg_oid, xml)
        });

        let (signer_cert, trust_status, cert_parsed, cert_chain) =
            parse_and_check_cert(&ses.signer_cert_der, &[], trust_anchors, crls);

        let crypto_status = if data_hash_ok != Some(true) {
            CryptoStatus::DataHashMismatch
        } else if let Some(ref cert) = cert_parsed {
            verify_signature_with_cert(cert, &ses.sign_alg_oid, &ses.tbs_der, &ses.signature)
        } else {
            CryptoStatus::MalformedSignedValue("invalid signer X.509 certificate".into())
        };

        let (seal_info, seal_crypto_status, seal_cert_authorized) = match ses.eseal {
            Some(ref seal) => {
                let (maker_cert_info, _, maker_cert_parsed, _) =
                    match seal.maker_cert_der.as_deref() {
                        Some(der) => parse_and_check_cert(der, &[], trust_anchors, crls),
                        None => (None, TrustStatus::NoCertificate, None, Vec::new()),
                    };
                let mut seal_status =
                    match (
                        maker_cert_parsed.as_ref(),
                        seal.maker_sign_alg_oid.as_deref(),
                        seal.maker_signature.as_deref(),
                    ) {
                        (Some(cert), Some(alg), Some(sig_bytes)) => Some(
                            verify_signature_with_cert(cert, alg, &seal.maker_tbs_der, sig_bytes),
                        ),
                        _ => None,
                    };
                // Visual seal spoofing defense (§18.2.1): if a separate Seal/BaseLoc
                // (`Seal.esl`) exists alongside `SignedValue.dat`, ensure the rendered
                // `Seal.esl` matches the `SESeal` committed inside `SignedValue.dat`.
                if let Some(seal_loc) = sig
                    .seal_loc
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != sv_path)
                {
                    let matches_signed_seal = read_entry_flexible(c, seal_loc)
                        .ok()
                        .and_then(|esl_bytes| decode_ses_seal_der(&esl_bytes))
                        .is_some_and(|esl| {
                            esl.maker_tbs_der == seal.maker_tbs_der
                                && esl.maker_signature == seal.maker_signature
                        });
                    if !matches_signed_seal {
                        seal_status = Some(CryptoStatus::SignatureInvalid);
                    }
                }
                let authorized = check_seal_cert_authorized(&ses.signer_cert_der, seal);
                let meta = SealMetadata {
                    version: seal.version,
                    vid: seal.vid.clone(),
                    es_id: seal.es_id.clone(),
                    name: seal.name.clone(),
                    seal_type: seal.seal_type,
                    valid_start: seal.valid_start.clone(),
                    valid_end: seal.valid_end.clone(),
                    maker_cert: maker_cert_info,
                };
                (Some(meta), seal_status, authorized)
            }
            None => (None, None, None),
        };

        let signing_time = sig
            .signature_date_time
            .as_deref()
            .or(ses.time_info.as_deref());
        let validity_warnings =
            check_validity_windows(signing_time, signer_cert.as_ref(), seal_info.as_ref());

        return CryptoLayerOutcome {
            format,
            data_hash_ok,
            crypto_status,
            seal_crypto_status,
            seal_info,
            signer_cert,
            cert_chain,
            trust_status,
            seal_cert_authorized,
            validity_warnings,
        };
    }

    // 2. Try GM/T 0010 / RFC 5652 CMS SignedData.
    if let Some(cms) = decode_cms_signed_data(&sv_bytes) {
        let data_hash_ok = match (cms.message_digest.as_deref(), sig_xml_bytes.as_deref()) {
            (Some(md), Some(xml)) => {
                Some(matches_cms_signature_xml_hash(md, &cms.digest_alg_oid, xml))
            }
            _ => None,
        };

        let bundle_certs: Vec<Certificate> = cms
            .certificates
            .iter()
            .filter_map(|der| Certificate::from_der(der).ok())
            .collect();
        let cert_der = select_cms_signer_cert(&cms.certificates, cms.signer_id.as_ref());
        let (signer_cert, trust_status, cert_parsed, cert_chain) = match cert_der {
            Some(der) => parse_and_check_cert(der, &bundle_certs, trust_anchors, crls),
            None => (None, TrustStatus::NoCertificate, None, Vec::new()),
        };

        // When signedAttrs is present, RFC 5652 §5.3 requires messageDigest to bind
        // to Signature.xml; missing or unreadable Signature.xml must not bypass check.
        let binding_failed = if cms.signed_attrs_set_der.is_some() {
            data_hash_ok != Some(true)
        } else {
            data_hash_ok == Some(false) || (cms.encap_content.is_none() && sig_xml_bytes.is_none())
        };

        let crypto_status = if binding_failed {
            CryptoStatus::DataHashMismatch
        } else if let Some(ref cert) = cert_parsed {
            let message_to_verify: Option<&[u8]> = cms
                .signed_attrs_set_der
                .as_deref()
                .or(cms.encap_content.as_deref())
                .or(sig_xml_bytes.as_deref());
            match message_to_verify {
                Some(msg) => {
                    // Combine digest + sign OIDs if sign_alg_oid is bare SM2 or bare rsaEncryption.
                    let effective_alg = if cms.sign_alg_oid == OID_SM2_CURVE
                        || cms.sign_alg_oid == OID_SM2_SIGN
                        || cms.sign_alg_oid == OID_EC_PUBLIC_KEY
                    {
                        if matches!(resolve_method(&cms.digest_alg_oid), Method::Sm3) {
                            OID_SM3_WITH_SM2
                        } else {
                            &cms.sign_alg_oid
                        }
                    } else if cms.sign_alg_oid == OID_RSA_ENCRYPTION {
                        match resolve_method(&cms.digest_alg_oid) {
                            Method::Sha256 => OID_SHA256_WITH_RSA,
                            Method::Sha1 => OID_SHA1_WITH_RSA,
                            Method::Md5 => OID_MD5_WITH_RSA,
                            _ => match cms.digest_alg_oid.trim() {
                                "2.16.840.1.101.3.4.2.2" => OID_SHA384_WITH_RSA,
                                "2.16.840.1.101.3.4.2.3" => OID_SHA512_WITH_RSA,
                                _ => &cms.sign_alg_oid,
                            },
                        }
                    } else {
                        &cms.sign_alg_oid
                    };
                    verify_signature_with_cert(cert, effective_alg, msg, &cms.signature)
                }
                None => CryptoStatus::MalformedSignedValue(
                    "no signed message payload available for CMS verification".into(),
                ),
            }
        } else {
            CryptoStatus::MalformedSignedValue("no valid signer X.509 certificate in CMS".into())
        };

        let validity_warnings = check_validity_windows(
            sig.signature_date_time.as_deref(),
            signer_cert.as_ref(),
            None,
        );

        return CryptoLayerOutcome {
            format: SignatureFormat::CmsSignedData,
            data_hash_ok,
            crypto_status,
            seal_crypto_status: None,
            seal_info: None,
            signer_cert,
            cert_chain,
            trust_status,
            seal_cert_authorized: None,
            validity_warnings,
        };
    }

    CryptoLayerOutcome {
        format: SignatureFormat::Unknown,
        data_hash_ok: None,
        crypto_status: CryptoStatus::MalformedSignedValue(
            "SignedValue is neither SES (GB/T 38540 / GM/T 0031) nor CMS SignedData".into(),
        ),
        seal_crypto_status: None,
        seal_info: None,
        signer_cert: None,
        cert_chain: Vec::new(),
        trust_status: TrustStatus::NoCertificate,
        seal_cert_authorized: None,
        validity_warnings: Vec::new(),
    }
}

fn read_entry_flexible(c: &mut Container, path: &str) -> Result<Vec<u8>> {
    c.read_normalized(path)
}

/// Select the signer certificate matching `SignerInfo.sid` from a CMS certificate
/// bundle (RFC 5652 §5.3), falling back to the single/first certificate only when
/// `sid` is absent or cannot be matched against a single-cert bundle.
fn select_cms_signer_cert<'a>(
    certificates: &'a [Vec<u8>],
    signer_id: Option<&CmsSignerId>,
) -> Option<&'a [u8]> {
    if certificates.is_empty() {
        return None;
    }
    if let Some(sid) = signer_id {
        for der in certificates {
            let Ok(cert) = Certificate::from_der(der) else {
                continue;
            };
            let matched = match sid {
                CmsSignerId::IssuerAndSerialNumber {
                    issuer_der,
                    serial_bytes,
                } => {
                    let mut cert_serial = cert.tbs_certificate.serial_number.as_bytes();
                    while cert_serial.len() > 1 && cert_serial[0] == 0 {
                        cert_serial = &cert_serial[1..];
                    }
                    cert_serial == serial_bytes.as_slice()
                        && cert.tbs_certificate.issuer.to_der().ok().as_deref()
                            == Some(issuer_der.as_slice())
                }
                CmsSignerId::SubjectKeyIdentifier(ski) => {
                    cert.tbs_certificate
                        .extensions
                        .as_deref()
                        .unwrap_or(&[])
                        .iter()
                        .any(|ext| {
                            if ext.extn_id.to_string() != "2.5.29.14" {
                                return false;
                            }
                            // SubjectKeyIdentifier extension value is DER OCTET STRING.
                            let raw = ext.extn_value.as_bytes();
                            raw == ski.as_slice()
                                || (raw.len() >= 2 && raw[0] == 0x04 && &raw[2..] == ski.as_slice())
                        })
                }
            };
            if matched {
                return Some(der.as_slice());
            }
        }
    }
    if certificates.len() == 1 || signer_id.is_none() {
        certificates.first().map(Vec::as_slice)
    } else {
        None
    }
}

fn matches_signature_xml_hash(expected: &[u8], alg_oid: &str, xml_bytes: &[u8]) -> bool {
    let actual = if alg_oid == OID_SM3_WITH_SM2 || matches!(resolve_method(alg_oid), Method::Sm3) {
        sm3::Sm3::digest(xml_bytes).to_vec()
    } else if let Some(d) = digest(alg_oid, xml_bytes) {
        d
    } else {
        // Default to SM3 if 32 bytes (most Chinese OFD seals), else try SHA-256.
        let sm3_hash = sm3::Sm3::digest(xml_bytes).to_vec();
        if expected == sm3_hash.as_slice() {
            return true;
        }
        sha2::Sha256::digest(xml_bytes).to_vec()
    };
    expected == actual.as_slice()
}

/// Verify CMS `SignedAttrs.messageDigest` binding to `Signature.xml`.
///
/// Per RFC 5652 §5.3 and GB/T 33190-2016 §18.2.1, Chinese OFD CMS producers
/// either pass raw `Signature.xml` as detached `eContent` (`H(Signature.xml)`),
/// or first hash `Signature.xml` per §18.2.1 and pass that digest as detached
/// `eContent` (`H(H(Signature.xml))`, used by AISINO / China Tax / CAAC invoices).
fn matches_cms_signature_xml_hash(expected: &[u8], alg_oid: &str, xml_bytes: &[u8]) -> bool {
    if matches_signature_xml_hash(expected, alg_oid, xml_bytes) {
        return true;
    }
    let first_digest =
        if alg_oid == OID_SM3_WITH_SM2 || matches!(resolve_method(alg_oid), Method::Sm3) {
            sm3::Sm3::digest(xml_bytes).to_vec()
        } else if let Some(d) = digest(alg_oid, xml_bytes) {
            d
        } else {
            let sm3_first = sm3::Sm3::digest(xml_bytes).to_vec();
            if expected == sm3::Sm3::digest(&sm3_first).as_slice() {
                return true;
            }
            sha2::Sha256::digest(xml_bytes).to_vec()
        };
    matches_signature_xml_hash(expected, alg_oid, &first_digest)
}

fn verify_signature_with_cert(
    cert: &Certificate,
    alg_oid: &str,
    message: &[u8],
    sig_bytes: &[u8],
) -> CryptoStatus {
    if alg_oid == OID_SM3_WITH_SM2 || alg_oid.eq_ignore_ascii_case("SM2") {
        let spki = &cert.tbs_certificate.subject_public_key_info;
        let pub_bytes = spki.subject_public_key.raw_bytes();
        let Ok(vk) = Sm2VerifyingKey::from_sec1_bytes(SM2_DEFAULT_DISTID, pub_bytes) else {
            return CryptoStatus::MalformedSignedValue(
                "signer certificate does not contain a valid SM2 public key".into(),
            );
        };
        let Some(rs64) = decode_sm2_rs_64(sig_bytes) else {
            return CryptoStatus::MalformedSignedValue("invalid SM2 signature encoding".into());
        };
        let Ok(sig) = Sm2Signature::from_slice(&rs64) else {
            return CryptoStatus::SignatureInvalid;
        };
        if vk.verify(message, &sig).is_ok() {
            CryptoStatus::Verified
        } else {
            CryptoStatus::SignatureInvalid
        }
    } else if let Some(hash_kind) = rsa_pkcs1_hash_for_oid(alg_oid) {
        verify_rsa_pkcs1_v15_with_cert(cert, hash_kind, message, sig_bytes)
    } else {
        CryptoStatus::UnsupportedAlgorithm(alg_oid.to_string())
    }
}

#[derive(Clone, Copy)]
enum RsaHashKind {
    Md5,
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

fn rsa_pkcs1_hash_for_oid(oid: &str) -> Option<RsaHashKind> {
    match oid.trim() {
        OID_MD5_WITH_RSA => Some(RsaHashKind::Md5),
        OID_SHA1_WITH_RSA => Some(RsaHashKind::Sha1),
        OID_SHA256_WITH_RSA => Some(RsaHashKind::Sha256),
        OID_SHA384_WITH_RSA => Some(RsaHashKind::Sha384),
        OID_SHA512_WITH_RSA => Some(RsaHashKind::Sha512),
        _ => None,
    }
}

/// Pure-Rust RFC 8017 §8.2.2 RSASSA-PKCS1-v1_5 public-key signature
/// verification (modulus 512..=8192 bits, zero private-key exposure).
fn verify_rsa_pkcs1_v15_with_cert(
    cert: &Certificate,
    hash_kind: RsaHashKind,
    message: &[u8],
    sig_bytes: &[u8],
) -> CryptoStatus {
    let spki = &cert.tbs_certificate.subject_public_key_info;
    let Some((n_be, e_be)) = parse_rsa_public_key_der(spki.subject_public_key.raw_bytes()) else {
        return CryptoStatus::MalformedSignedValue(
            "certificate does not contain a valid RSA public key".into(),
        );
    };
    let k = n_be.len();
    // Accept 512..=8192 bit RSA keys; require odd modulus and odd e >= 3.
    if !(64..=1024).contains(&k)
        || n_be[k - 1] & 1 == 0
        || e_be.is_empty()
        || e_be.len() > k
        || e_be[e_be.len() - 1] & 1 == 0
        || (e_be.len() == 1 && e_be[0] < 3)
    {
        return CryptoStatus::MalformedSignedValue("unsupported RSA key parameters".into());
    }
    if sig_bytes.is_empty() || sig_bytes.len() > k {
        return CryptoStatus::SignatureInvalid;
    }
    // Check s < n numerically.
    let mut s_padded = vec![0u8; k];
    s_padded[k - sig_bytes.len()..].copy_from_slice(sig_bytes);
    if s_padded.as_slice() >= n_be {
        return CryptoStatus::SignatureInvalid;
    }

    let Some(em) = rsa_mod_pow_be(&s_padded, e_be, n_be) else {
        return CryptoStatus::SignatureInvalid;
    };
    if verify_emsa_pkcs1_v15(&em, hash_kind, message) {
        CryptoStatus::Verified
    } else {
        CryptoStatus::SignatureInvalid
    }
}

/// Parse DER `RSAPublicKey ::= SEQUENCE { modulus INTEGER, publicExponent INTEGER }`
/// returning big-endian unsigned byte slices with leading zero padding stripped.
fn parse_rsa_public_key_der(der: &[u8]) -> Option<(&[u8], &[u8])> {
    fn read_tlv(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
        if input.len() < 2 {
            return None;
        }
        let tag = input[0];
        let b = input[1];
        let (len, hdr) = if b < 0x80 {
            (b as usize, 2)
        } else {
            let n = (b & 0x7f) as usize;
            if n == 0 || n > 4 || input.len() < 2 + n {
                return None;
            }
            let mut l = 0usize;
            for &x in &input[2..2 + n] {
                l = (l << 8) | (x as usize);
            }
            (l, 2 + n)
        };
        let end = hdr.checked_add(len)?;
        if end > input.len() {
            return None;
        }
        Some((tag, &input[hdr..end], &input[end..]))
    }

    let (seq_tag, seq_body, _) = read_tlv(der)?;
    if seq_tag != 0x30 {
        return None;
    }
    let (n_tag, n_raw, rest) = read_tlv(seq_body)?;
    let (e_tag, e_raw, _) = read_tlv(rest)?;
    if n_tag != 0x02 || e_tag != 0x02 || n_raw.is_empty() || e_raw.is_empty() {
        return None;
    }
    // Negative ASN.1 INTEGER is invalid for RSA modulus/exponent.
    if n_raw[0] & 0x80 != 0 || e_raw[0] & 0x80 != 0 {
        return None;
    }
    fn strip(mut b: &[u8]) -> &[u8] {
        while b.len() > 1 && b[0] == 0 {
            b = &b[1..];
        }
        b
    }
    Some((strip(n_raw), strip(e_raw)))
}

/// Verify EMSA-PKCS1-v1_5 padding (`00 01 FF..FF 00 || DigestInfo`) per RFC 8017 §9.2.
fn verify_emsa_pkcs1_v15(em: &[u8], hash_kind: RsaHashKind, message: &[u8]) -> bool {
    if em.len() < 11 || em[0] != 0x00 || em[1] != 0x01 {
        return false;
    }
    let mut ps_end = 2;
    while ps_end < em.len() && em[ps_end] == 0xff {
        ps_end += 1;
    }
    // At least 8 bytes of 0xFF padding followed by 0x00 separator.
    if ps_end - 2 < 8 || ps_end >= em.len() || em[ps_end] != 0x00 {
        return false;
    }
    let digest_info = &em[ps_end + 1..];

    let (prefixes, digest_bytes): (&[&[u8]], Vec<u8>) = match hash_kind {
        RsaHashKind::Md5 => (
            &[
                &[
                    0x30, 0x20, 0x30, 0x0c, 0x06, 0x08, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x02,
                    0x05, 0x05, 0x00, 0x04, 0x10,
                ],
                &[
                    0x30, 0x1e, 0x30, 0x0a, 0x06, 0x08, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x02,
                    0x05, 0x04, 0x10,
                ],
            ],
            md5::Md5::digest(message).to_vec(),
        ),
        RsaHashKind::Sha1 => (
            &[
                &[
                    0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05, 0x00,
                    0x04, 0x14,
                ],
                &[
                    0x30, 0x1f, 0x30, 0x07, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x04, 0x14,
                ],
            ],
            sha1::Sha1::digest(message).to_vec(),
        ),
        RsaHashKind::Sha256 => (
            &[
                &[
                    0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04,
                    0x02, 0x01, 0x05, 0x00, 0x04, 0x20,
                ],
                &[
                    0x30, 0x2f, 0x30, 0x0b, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04,
                    0x02, 0x01, 0x04, 0x20,
                ],
            ],
            sha2::Sha256::digest(message).to_vec(),
        ),
        RsaHashKind::Sha384 => (
            &[
                &[
                    0x30, 0x41, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04,
                    0x02, 0x02, 0x05, 0x00, 0x04, 0x30,
                ],
                &[
                    0x30, 0x3f, 0x30, 0x0b, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04,
                    0x02, 0x02, 0x04, 0x30,
                ],
            ],
            sha2::Sha384::digest(message).to_vec(),
        ),
        RsaHashKind::Sha512 => (
            &[
                &[
                    0x30, 0x51, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04,
                    0x02, 0x03, 0x05, 0x00, 0x04, 0x40,
                ],
                &[
                    0x30, 0x4f, 0x30, 0x0b, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04,
                    0x02, 0x03, 0x04, 0x40,
                ],
            ],
            sha2::Sha512::digest(message).to_vec(),
        ),
    };

    prefixes.iter().any(|prefix| {
        digest_info.len() == prefix.len() + digest_bytes.len()
            && &digest_info[..prefix.len()] == *prefix
            && &digest_info[prefix.len()..] == digest_bytes.as_slice()
    })
}

/// Compute `base^exp mod modulus` for big-endian unsigned byte slices using
/// CIOS Montgomery multiplication (`modulus` must be odd and `base < modulus`).
/// Returns the result padded to `modulus.len()` big-endian bytes.
fn rsa_mod_pow_be(base_be: &[u8], exp_be: &[u8], mod_be: &[u8]) -> Option<Vec<u8>> {
    let k = mod_be.len();
    let limbs = k.div_ceil(4);
    let n = be_bytes_to_limbs(mod_be, limbs);
    if n[0] & 1 == 0 {
        return None;
    }
    let s = be_bytes_to_limbs(base_be, limbs);

    // n0_inv = -n[0]^{-1} mod 2^32 (Newton-Raphson).
    let n0 = n[0];
    let mut inv = 1u32;
    for _ in 0..5 {
        inv = inv.wrapping_mul(2u32.wrapping_sub(n0.wrapping_mul(inv)));
    }
    let n0_inv = inv.wrapping_neg();

    // Compute R^2 mod n where R = 2^(32 * limbs) via repeated doubling mod n.
    let mut r2 = vec![0u32; limbs];
    r2[0] = 1;
    for _ in 0..(limbs * 64) {
        let mut carry = 0u64;
        for limb in &mut r2 {
            let v = (u64::from(*limb) << 1) | carry;
            *limb = v as u32;
            carry = v >> 32;
        }
        if carry != 0 || limbs_ge(&r2, &n) {
            limbs_sub_assign(&mut r2, &n);
        }
    }

    let mut base_m = mont_mul(&s, &r2, &n, n0_inv);
    let mut one = vec![0u32; limbs];
    one[0] = 1;
    let mut acc_m = mont_mul(&one, &r2, &n, n0_inv);

    // Binary right-to-left modular exponentiation over exp_be bits.
    for &byte in exp_be.iter().rev() {
        for bit in 0..8 {
            if (byte >> bit) & 1 == 1 {
                acc_m = mont_mul(&acc_m, &base_m, &n, n0_inv);
            }
            base_m = mont_mul(&base_m, &base_m, &n, n0_inv);
        }
    }
    let res = mont_mul(&acc_m, &one, &n, n0_inv);
    Some(limbs_to_be_bytes(&res, k))
}

fn be_bytes_to_limbs(bytes: &[u8], limbs: usize) -> Vec<u32> {
    let mut out = vec![0u32; limbs];
    for (i, &b) in bytes.iter().rev().enumerate() {
        out[i / 4] |= u32::from(b) << ((i % 4) * 8);
    }
    out
}

fn limbs_to_be_bytes(limbs: &[u32], len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    for (i, byte) in out.iter_mut().rev().enumerate() {
        let limb = limbs.get(i / 4).copied().unwrap_or(0);
        *byte = ((limb >> ((i % 4) * 8)) & 0xff) as u8;
    }
    out
}

fn limbs_ge(a: &[u32], b: &[u32]) -> bool {
    for (&x, &y) in a.iter().rev().zip(b.iter().rev()) {
        if x != y {
            return x > y;
        }
    }
    true
}

fn limbs_sub_assign(a: &mut [u32], b: &[u32]) {
    let mut borrow = 0i64;
    for (x, &y) in a.iter_mut().zip(b.iter()) {
        let diff = i64::from(*x) - i64::from(y) - borrow;
        if diff < 0 {
            *x = (diff + (1i64 << 32)) as u32;
            borrow = 1;
        } else {
            *x = diff as u32;
            borrow = 0;
        }
    }
}

/// CIOS Montgomery multiplication: returns `(a * b * R^{-1}) mod n`.
fn mont_mul(a: &[u32], b: &[u32], n: &[u32], n0_inv: u32) -> Vec<u32> {
    let l = n.len();
    let mut t = vec![0u32; l + 2];
    for &ai in a {
        let mut c = 0u64;
        for j in 0..l {
            let sum = u64::from(t[j]) + u64::from(ai) * u64::from(b[j]) + c;
            t[j] = sum as u32;
            c = sum >> 32;
        }
        let sum = u64::from(t[l]) + c;
        t[l] = sum as u32;
        t[l + 1] = (sum >> 32) as u32;

        let m = t[0].wrapping_mul(n0_inv);
        let mut c = (u64::from(t[0]) + u64::from(m) * u64::from(n[0])) >> 32;
        for j in 1..l {
            let sum = u64::from(t[j]) + u64::from(m) * u64::from(n[j]) + c;
            t[j - 1] = sum as u32;
            c = sum >> 32;
        }
        let sum = u64::from(t[l]) + c;
        t[l - 1] = sum as u32;
        t[l] = t[l + 1].wrapping_add((sum >> 32) as u32);
        t[l + 1] = 0;
    }
    if t[l] != 0 || limbs_ge(&t[..l], n) {
        limbs_sub_assign(&mut t[..l], n);
    }
    t.truncate(l);
    t
}

fn check_seal_cert_authorized(signer_cert_der: &[u8], seal: &crate::ses::SesSeal) -> Option<bool> {
    if seal.cert_list.is_empty() {
        return None;
    }
    let sm3_digest = sm3::Sm3::digest(signer_cert_der);
    let sha256_digest = sha2::Sha256::digest(signer_cert_der);
    let sha1_digest = sha1::Sha1::digest(signer_cert_der);
    let matched = seal.cert_list.iter().any(|entry| {
        if seal.cert_list_type == Some(2) {
            entry.as_slice() == sm3_digest.as_slice()
                || entry.as_slice() == sha256_digest.as_slice()
                || entry.as_slice() == sha1_digest.as_slice()
                || entry.as_slice() == signer_cert_der
        } else {
            entry.as_slice() == signer_cert_der
                || entry.as_slice() == sm3_digest.as_slice()
                || entry.as_slice() == sha256_digest.as_slice()
        }
    });
    Some(matched)
}

/// Parse common OFD/ASN.1 UTC timestamp formats into a comparable tuple
/// `(year, month, day, hour, minute, second)`.
fn parse_utc_timestamp(raw: &str) -> Option<(i32, u8, u8, u8, u8, u8)> {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() >= 14 {
        let y: i32 = digits[0..4].parse().ok()?;
        let m: u8 = digits[4..6].parse().ok()?;
        let d: u8 = digits[6..8].parse().ok()?;
        let hh: u8 = digits[8..10].parse().ok()?;
        let mm: u8 = digits[10..12].parse().ok()?;
        let ss: u8 = digits[12..14].parse().ok()?;
        if (1..=12).contains(&m) && (1..=31).contains(&d) && hh <= 23 && mm <= 59 && ss <= 60 {
            return Some((y, m, d, hh, mm, ss));
        }
    } else if digits.len() == 12 {
        // ASN.1 UTCTime YYMMDDHHMMSS(Z) (RFC 5280 §4.1.2.5.1: 00-49 => 2000+, 50-99 => 1900+)
        let yy: i32 = digits[0..2].parse().ok()?;
        let y = if yy >= 50 { 1900 + yy } else { 2000 + yy };
        let m: u8 = digits[2..4].parse().ok()?;
        let d: u8 = digits[4..6].parse().ok()?;
        let hh: u8 = digits[6..8].parse().ok()?;
        let mm: u8 = digits[8..10].parse().ok()?;
        let ss: u8 = digits[10..12].parse().ok()?;
        if (1..=12).contains(&m) && (1..=31).contains(&d) && hh <= 23 && mm <= 59 && ss <= 60 {
            return Some((y, m, d, hh, mm, ss));
        }
    } else if digits.len() == 8 {
        let y: i32 = digits[0..4].parse().ok()?;
        let m: u8 = digits[4..6].parse().ok()?;
        let d: u8 = digits[6..8].parse().ok()?;
        if (1..=12).contains(&m) && (1..=31).contains(&d) {
            return Some((y, m, d, 0, 0, 0));
        }
    }
    None
}

fn check_validity_windows(
    signing_time: Option<&str>,
    signer_cert: Option<&CertificateInfo>,
    seal_info: Option<&SealMetadata>,
) -> Vec<String> {
    let mut warnings = Vec::new();
    let Some(sign_ts) = signing_time.and_then(parse_utc_timestamp) else {
        return warnings;
    };
    if let Some(cert) = signer_cert {
        if let Some(nb) = parse_utc_timestamp(&cert.not_before) {
            if sign_ts < nb {
                warnings.push(format!(
                    "signing time predates signer certificate validity ({})",
                    cert.not_before
                ));
            }
        }
        if let Some(na) = parse_utc_timestamp(&cert.not_after) {
            if sign_ts > na {
                warnings.push(format!(
                    "signing time exceeds signer certificate expiry ({})",
                    cert.not_after
                ));
            }
        }
    }
    if let Some(seal) = seal_info {
        if let Some(vs) = seal.valid_start.as_deref().and_then(parse_utc_timestamp) {
            if sign_ts < vs {
                warnings.push(format!(
                    "signing time predates SESeal validStart ({})",
                    seal.valid_start.as_deref().unwrap_or("")
                ));
            }
        }
        if let Some(ve) = seal.valid_end.as_deref().and_then(parse_utc_timestamp) {
            if sign_ts > ve {
                warnings.push(format!(
                    "signing time exceeds SESeal validEnd ({})",
                    seal.valid_end.as_deref().unwrap_or("")
                ));
            }
        }
    }
    warnings
}

fn verify_cert_issued_by(child: &Certificate, issuer: &Certificate) -> bool {
    if issuer.tbs_certificate.subject != child.tbs_certificate.issuer {
        return false;
    }
    let Ok(tbs_der) = child.tbs_certificate.to_der() else {
        return false;
    };
    let sig_oid = child.signature_algorithm.oid.to_string();
    let sig_bytes = child.signature.raw_bytes();
    verify_signature_with_cert(issuer, &sig_oid, &tbs_der, sig_bytes) == CryptoStatus::Verified
}

fn normalize_serial(bytes: &[u8]) -> &[u8] {
    let mut s = bytes;
    while s.len() > 1 && s[0] == 0 {
        s = &s[1..];
    }
    s
}

fn verify_crl_issued_by(crl: &CertificateList, issuer: &Certificate) -> bool {
    if crl.tbs_cert_list.issuer != issuer.tbs_certificate.subject {
        return false;
    }
    let Ok(tbs_der) = crl.tbs_cert_list.to_der() else {
        return false;
    };
    let sig_oid = crl.signature_algorithm.oid.to_string();
    let sig_bytes = crl.signature.raw_bytes();
    verify_signature_with_cert(issuer, &sig_oid, &tbs_der, sig_bytes) == CryptoStatus::Verified
}

/// Check whether `cert` is listed as revoked in any CRL cryptographically
/// signed by `issuer` (RFC 5280 §5).
fn find_revocation_in_crls(
    cert: &Certificate,
    issuer: &Certificate,
    crls: &[CertificateList],
) -> Option<String> {
    if crls.is_empty() {
        return None;
    }
    let target_serial = normalize_serial(cert.tbs_certificate.serial_number.as_bytes());
    for crl in crls {
        if !verify_crl_issued_by(crl, issuer) {
            continue;
        }
        let Some(entries) = &crl.tbs_cert_list.revoked_certificates else {
            continue;
        };
        if let Some(revoked) = entries
            .iter()
            .find(|e| normalize_serial(e.serial_number.as_bytes()) == target_serial)
        {
            let serial_hex = target_serial
                .iter()
                .map(|b| format!("{b:02X}"))
                .collect::<Vec<_>>()
                .join(":");
            let subject = find_rdn_attr(&cert.tbs_certificate.subject, OID_CN)
                .or_else(|| find_rdn_attr(&cert.tbs_certificate.subject, OID_O))
                .unwrap_or_else(|| serial_hex.clone());
            return Some(format!(
                "证书 {subject} (序列号 {serial_hex}) 已于 {} 被吊销",
                revoked.revocation_date
            ));
        }
    }
    None
}

/// Walk up to 8 levels of X.509 issuer certificates (from CMS intermediates
/// and caller-supplied trust anchors) to verify whether `leaf` chains to any
/// caller-supplied trust anchor and is not revoked by any verified CRL, returning
/// both the overall `TrustStatus` and the ordered chain nodes (leaf → root).
fn check_trust_chain_with_nodes(
    leaf: &Certificate,
    intermediates: &[Certificate],
    trust_anchors: &[Certificate],
    crls: &[CertificateList],
) -> (TrustStatus, Vec<CertChainNode>) {
    const MAX_CHAIN_DEPTH: usize = 8;
    let mut nodes: Vec<CertChainNode> = Vec::with_capacity(4);
    let mut visited: Vec<&Certificate> = Vec::with_capacity(MAX_CHAIN_DEPTH + 1);
    let mut current = leaf;
    let mut reached_anchor = false;
    let mut revoked_hit: Option<String> = None;

    for _ in 0..MAX_CHAIN_DEPTH {
        let is_anchor = trust_anchors.iter().any(|anchor| anchor == current);
        if is_anchor {
            reached_anchor = true;
        }
        let self_signed = current.tbs_certificate.subject == current.tbs_certificate.issuer;
        visited.push(current);

        // Find issuing parent (preferring trust_anchors if multiple candidates match).
        let parent = if self_signed {
            None
        } else {
            trust_anchors
                .iter()
                .chain(intermediates.iter())
                .find(|cand| !visited.contains(cand) && verify_cert_issued_by(current, cand))
        };

        let revoked_reason = if let Some(p) = parent {
            find_revocation_in_crls(current, p, crls)
        } else {
            None
        };
        if revoked_hit.is_none() {
            if let Some(ref reason) = revoked_reason {
                revoked_hit = Some(reason.clone());
            }
        }

        let issuer_verified = parent.is_some()
            || (is_anchor && self_signed && verify_cert_issued_by(current, current));
        let info = certificate_to_info(current, None);
        nodes.push(CertChainNode {
            cert: info,
            is_trust_anchor: is_anchor,
            issuer_verified,
            revoked_reason,
        });

        match parent {
            Some(issuer) => {
                current = issuer;
            }
            None => break,
        }
    }

    let status = if let Some(reason) = revoked_hit {
        TrustStatus::CertRevoked(reason)
    } else if reached_anchor {
        TrustStatus::TrustedByAnchor
    } else {
        TrustStatus::UntrustedNoAnchor
    };

    (status, nodes)
}

fn check_trust_chain(
    leaf: &Certificate,
    intermediates: &[Certificate],
    trust_anchors: &[Certificate],
    crls: &[CertificateList],
) -> TrustStatus {
    check_trust_chain_with_nodes(leaf, intermediates, trust_anchors, crls).0
}

fn certificate_to_info(cert: &Certificate, raw_der: Option<&[u8]>) -> CertificateInfo {
    let subject_cn = find_rdn_attr(&cert.tbs_certificate.subject, OID_CN);
    let subject_org = find_rdn_attr(&cert.tbs_certificate.subject, OID_O);
    let subject_ou = find_rdn_attr(&cert.tbs_certificate.subject, OID_OU);
    let issuer_cn = find_rdn_attr(&cert.tbs_certificate.issuer, OID_CN);
    let issuer_org = find_rdn_attr(&cert.tbs_certificate.issuer, OID_O);
    let serial_hex = cert
        .tbs_certificate
        .serial_number
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":");
    let not_before = cert.tbs_certificate.validity.not_before.to_string();
    let not_after = cert.tbs_certificate.validity.not_after.to_string();
    let spki = &cert.tbs_certificate.subject_public_key_info;
    let pk_oid = spki.algorithm.oid.to_string();
    let public_key_alg = if pk_oid == OID_EC_PUBLIC_KEY {
        // Check curve parameter OID for SM2 (1.2.156.10197.1.301).
        let is_sm2 = spki
            .algorithm
            .parameters
            .as_ref()
            .and_then(|p| p.to_der().ok())
            .and_then(|b| (b.len() >= 2 && b[0] == 0x06).then(|| decode_oid_bytes(&b[2..])))
            .flatten()
            .as_deref()
            == Some(OID_SM2_CURVE);
        if is_sm2 {
            "SM2 (sm2p256v1)".to_string()
        } else {
            "EC".to_string()
        }
    } else if pk_oid == "1.2.840.113549.1.1.1" {
        "RSA".to_string()
    } else {
        pk_oid
    };
    let self_signed = cert.tbs_certificate.subject == cert.tbs_certificate.issuer;
    let encoded_der;
    let der_bytes = match raw_der {
        Some(b) => b,
        None => {
            encoded_der = cert.to_der().unwrap_or_default();
            &encoded_der
        }
    };
    let sha256_fingerprint = sha2::Sha256::digest(der_bytes)
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":");
    let is_ca = cert_is_ca(cert);

    CertificateInfo {
        subject_cn,
        subject_org,
        subject_ou,
        issuer_cn,
        issuer_org,
        serial_hex,
        not_before,
        not_after,
        public_key_alg,
        self_signed,
        sha256_fingerprint,
        is_ca,
    }
}

fn parse_and_check_cert(
    der: &[u8],
    intermediates: &[Certificate],
    trust_anchors: &[Certificate],
    crls: &[CertificateList],
) -> (
    Option<CertificateInfo>,
    TrustStatus,
    Option<Certificate>,
    Vec<CertChainNode>,
) {
    let cert = match Certificate::from_der(der) {
        Ok(c) => c,
        Err(e) => {
            return (
                None,
                TrustStatus::CertInvalid(format!("X.509 decode failed: {e}")),
                None,
                Vec::new(),
            )
        }
    };

    let info = certificate_to_info(&cert, Some(der));

    // Check against caller-supplied trust anchors and CRLs, walking any intermediate
    // CAs bundled in the signature or supplied in `trust_anchors` (pure Rust, no OS I/O).
    let (trust_status, cert_chain) =
        check_trust_chain_with_nodes(&cert, intermediates, trust_anchors, crls);

    (Some(info), trust_status, Some(cert), cert_chain)
}

fn cert_is_ca(cert: &Certificate) -> bool {
    cert.tbs_certificate
        .extensions
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|ext| {
            if ext.extn_id.to_string() != "2.5.29.19" {
                return false;
            }
            // BasicConstraints ::= SEQUENCE { cA BOOLEAN DEFAULT FALSE, ... }
            let raw = ext.extn_value.as_bytes();
            // DER: 30 <len> 01 01 FF (BOOLEAN TRUE)
            raw.len() >= 5 && raw[0] == 0x30 && raw[2] == 0x01 && raw[3] == 0x01 && raw[4] != 0
        })
}

/// Decode an X.509 RDN AttributeValue, supporting UTF-8 / PrintableString /
/// IA5String, ASN.1 `BMPString` (UTF-16BE, tag `0x1E` — used by China Tax
/// `taxca.p7b`), and `UniversalString` (UTF-32BE, tag `0x1C`).
fn decode_asn1_string(value: &der::Any) -> Option<String> {
    let raw = value.value();
    match u8::from(value.tag()) {
        // ASN.1 BMPString (UTF-16BE)
        0x1e => {
            if !raw.len().is_multiple_of(2) {
                return None;
            }
            let units: Vec<u16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_be_bytes(*pair))
                .collect();
            char::decode_utf16(units)
                .collect::<std::result::Result<String, _>>()
                .ok()
        }
        // ASN.1 UniversalString (UTF-32BE)
        0x1c => {
            if !raw.len().is_multiple_of(4) {
                return None;
            }
            raw.as_chunks::<4>()
                .0
                .iter()
                .map(|quad| char::from_u32(u32::from_be_bytes(*quad)))
                .collect()
        }
        _ => std::str::from_utf8(raw).ok().map(str::to_string),
    }
}

fn find_rdn_attr(name: &x509_cert::name::Name, target_oid: &str) -> Option<String> {
    for rdn in &name.0 {
        for atv in rdn.0.iter() {
            if atv.oid.to_string() == target_oid {
                if let Some(s) = decode_asn1_string(&atv.value) {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        return Some(trimmed.to_string());
                    }
                }
            }
        }
    }
    None
}

/// XML Schema `base64Binary` permits the four XML formatting whitespace
/// characters anywhere in its lexical representation. `base64` intentionally
/// rejects them, so normalize the value before decoding.
fn decode_check_value(value: &str) -> std::result::Result<Vec<u8>, base64::DecodeError> {
    let compact: Vec<u8> = value
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    base64::engine::general_purpose::STANDARD.decode(compact)
}

/// Compute a file digest by the declared `CheckMethod` (OID or name).
fn digest(method: &str, data: &[u8]) -> Option<Vec<u8>> {
    match resolve_method(method) {
        Method::Sm3 => Some(sm3::Sm3::digest(data).to_vec()),
        Method::Sha1 => Some(sha1::Sha1::digest(data).to_vec()),
        Method::Sha256 => Some(sha2::Sha256::digest(data).to_vec()),
        Method::Md5 => Some(md5::Md5::digest(data).to_vec()),
        Method::Unknown => None,
    }
}

enum Method {
    Sm3,
    Sha1,
    Sha256,
    Md5,
    Unknown,
}

fn resolve_method(method: &str) -> Method {
    let m = method.trim();
    // GM SM3: 1.2.156.10197.1.401 (with id) / .400 (raw).
    if m.eq_ignore_ascii_case("SM3") || m == "1.2.156.10197.1.401" || m == "1.2.156.10197.1.400" {
        Method::Sm3
    } else if m.eq_ignore_ascii_case("SHA1")
        || m.eq_ignore_ascii_case("SHA-1")
        || m == "1.3.14.3.2.26"
    {
        Method::Sha1
    } else if m.eq_ignore_ascii_case("SHA-256")
        || m.eq_ignore_ascii_case("SHA256")
        || m == "2.16.840.1.101.3.4.2.1"
    {
        Method::Sha256
    } else if m.eq_ignore_ascii_case("MD5") || m == "1.2.840.113549.2.5" {
        Method::Md5
    } else {
        Method::Unknown
    }
}

fn method_name(method: &str) -> &'static str {
    match resolve_method(method) {
        Method::Sm3 => "SM3",
        Method::Sha1 => "SHA-1",
        Method::Sha256 => "SHA-256",
        Method::Md5 => "MD5",
        Method::Unknown => "unsupported",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    #[test]
    fn sm3_known_vector() {
        let d = digest("SM3", b"abc").unwrap();
        assert_eq!(
            hex(&d),
            "66c7f0f462eeedd9d1f2d46bdc10e4e24167c4875cf2f7a2297da02b8f4ba8e0"
        );
    }

    #[test]
    fn sha1_known_vector() {
        let digest = digest("SHA1", b"abc").unwrap();
        assert_eq!(hex(&digest), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(method_name("1.3.14.3.2.26"), "SHA-1");
    }

    #[test]
    fn method_resolution() {
        assert!(matches!(resolve_method("1.2.156.10197.1.401"), Method::Sm3));
        assert!(matches!(resolve_method("SHA1"), Method::Sha1));
        assert!(matches!(resolve_method("MD5"), Method::Md5));
        assert!(matches!(resolve_method("whatever"), Method::Unknown));
    }

    #[test]
    fn malformed_container_is_an_error_not_an_empty_report() {
        assert!(verify(b"not a zip".to_vec(), &[]).is_err());
    }

    #[test]
    fn signatures_share_the_cumulative_read_budget() {
        let bytes = archive(&[("protected", b"12345")]);
        let limits = ContainerLimits {
            max_archive_bytes: bytes.len() as u64,
            max_entries: 1,
            max_entry_bytes: 5,
            max_total_uncompressed_bytes: 5,
            max_compression_ratio: 10_000,
        };
        let signature = Signature {
            id: "sig".into(),
            sig_type: SignatureType::Sign,
            references: vec![crate::model::SignReference {
                file_ref: "/protected".into(),
                check_method: "MD5".into(),
                check_value: String::new(),
            }],
            ..Default::default()
        };

        let reports = verify_with_limits(bytes, &[signature.clone(), signature], limits).unwrap();
        assert_eq!(reports[0].references[0].status, DigestStatus::Mismatch);
        assert_eq!(reports[1].references[0].status, DigestStatus::ResourceLimit);
    }

    #[test]
    fn corrupt_present_entry_is_not_reported_as_missing() {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.start_file("protected", options).unwrap();
        writer.write_all(b"unique protected bytes").unwrap();
        let mut bytes = writer.finish().unwrap().into_inner();
        let data_offset = bytes
            .windows(b"unique protected bytes".len())
            .position(|window| window == b"unique protected bytes")
            .unwrap();
        bytes[data_offset] ^= 0xff;

        let signature = Signature {
            id: "sig".into(),
            sig_type: SignatureType::Sign,
            references: vec![crate::model::SignReference {
                file_ref: "/protected".into(),
                check_method: "MD5".into(),
                check_value: String::new(),
            }],
            ..Default::default()
        };
        let reports = verify(bytes, &[signature]).unwrap();
        assert_eq!(reports[0].references[0].status, DigestStatus::ReadError);
    }

    #[test]
    fn check_value_accepts_xml_schema_base64_whitespace() {
        let bytes = archive(&[("protected", b"abc")]);
        let digest = md5::Md5::digest(b"abc");
        let encoded = base64::engine::general_purpose::STANDARD.encode(digest);
        let signature = Signature {
            id: "sig".into(),
            sig_type: SignatureType::Sign,
            references: vec![crate::model::SignReference {
                file_ref: "/protected".into(),
                check_method: "MD5".into(),
                check_value: format!("  {}\n\t{}\r ", &encoded[..8], &encoded[8..]),
            }],
            ..Default::default()
        };

        let reports = verify(bytes, &[signature]).unwrap();
        assert_eq!(reports[0].references[0].status, DigestStatus::Ok);
    }

    #[test]
    fn file_ref_requires_an_exact_case_sensitive_absolute_path() {
        let bytes = archive(&[("Protected.xml", b"abc")]);
        let check_value =
            base64::engine::general_purpose::STANDARD.encode(md5::Md5::digest(b"abc"));
        let report_for = |file_ref: &str| {
            let signature = Signature {
                id: "sig".into(),
                sig_type: SignatureType::Sign,
                references: vec![crate::model::SignReference {
                    file_ref: file_ref.into(),
                    check_method: "MD5".into(),
                    check_value: check_value.clone(),
                }],
                ..Default::default()
            };
            verify(bytes.clone(), &[signature]).unwrap()[0].references[0].status
        };

        assert_eq!(report_for("/Protected.xml"), DigestStatus::Ok);
        assert_eq!(report_for("/protected.xml"), DigestStatus::FileMissing);
        assert_eq!(report_for("Protected.xml"), DigestStatus::ReadError);
        assert_eq!(report_for("/Dir\\Protected.xml"), DigestStatus::ReadError);
    }

    #[test]
    fn crypto_ok_requires_verified_inner_seal_maker_signature() {
        let base = SignatureReport {
            id: "s1".into(),
            sig_type: SignatureType::Seal,
            signature_xml_path: "/Doc_0/Signs/Sign_0/Signature.xml".into(),
            provider: None,
            signature_method: None,
            signature_date_time: None,
            references: vec![ReferenceReport {
                file_ref: "/Doc_0/Document.xml".into(),
                method: "SM3".into(),
                status: DigestStatus::Ok,
            }],
            format: SignatureFormat::SesV4,
            data_hash_ok: Some(true),
            crypto_status: CryptoStatus::Verified,
            seal_crypto_status: Some(CryptoStatus::SignatureInvalid),
            seal_info: None,
            signer_cert: None,
            cert_chain: Vec::new(),
            trust_status: TrustStatus::UntrustedNoAnchor,
            seal_cert_authorized: None,
            validity_warnings: Vec::new(),
            uncovered_files: Vec::new(),
        };
        assert!(!base.crypto_ok());

        let mut ok_report = base;
        ok_report.seal_crypto_status = Some(CryptoStatus::Verified);
        assert!(ok_report.crypto_ok());
    }

    #[test]
    fn seal_cert_list_authorization_matches_der_and_sm3_digest() {
        let cert_a = b"mock-signer-cert-der-A";
        let cert_b = b"mock-signer-cert-der-B";
        let digest_a = sm3::Sm3::digest(cert_a).to_vec();

        let seal_der_list = crate::ses::SesSeal {
            maker_tbs_der: Vec::new(),
            version: Some(4),
            vid: None,
            es_id: None,
            name: None,
            seal_type: None,
            cert_list_type: Some(1),
            cert_list: vec![cert_a.to_vec()],
            create_date: None,
            valid_start: None,
            valid_end: None,
            maker_cert_der: None,
            maker_sign_alg_oid: None,
            maker_signature: None,
        };
        assert_eq!(
            check_seal_cert_authorized(cert_a, &seal_der_list),
            Some(true)
        );
        assert_eq!(
            check_seal_cert_authorized(cert_b, &seal_der_list),
            Some(false)
        );

        let mut seal_digest_list = seal_der_list;
        seal_digest_list.cert_list_type = Some(2);
        seal_digest_list.cert_list = vec![digest_a];
        assert_eq!(
            check_seal_cert_authorized(cert_a, &seal_digest_list),
            Some(true)
        );
        assert_eq!(
            check_seal_cert_authorized(cert_b, &seal_digest_list),
            Some(false)
        );
    }

    #[test]
    fn validity_window_and_package_coverage_audit_work() {
        let cert = CertificateInfo {
            subject_cn: Some("Signer".into()),
            subject_org: None,
            subject_ou: None,
            issuer_cn: None,
            issuer_org: None,
            serial_hex: "01".into(),
            not_before: "2025-01-01T00:00:00Z".into(),
            not_after: "2026-01-01T00:00:00Z".into(),
            public_key_alg: "SM2".into(),
            self_signed: false,
            sha256_fingerprint: "00".into(),
            is_ca: false,
        };
        let seal = SealMetadata {
            version: Some(4),
            vid: None,
            es_id: None,
            name: None,
            seal_type: None,
            valid_start: Some("2025-06-01T00:00:00Z".into()),
            valid_end: Some("2026-06-01T00:00:00Z".into()),
            maker_cert: None,
        };
        // Inside both windows => 0 warnings
        assert!(
            check_validity_windows(Some("2025-09-01 12:00:00"), Some(&cert), Some(&seal))
                .is_empty()
        );
        // After cert expiry => 1 warning
        let expired = check_validity_windows(Some("2026-03-01 00:00:00"), Some(&cert), Some(&seal));
        assert_eq!(expired.len(), 1);
        assert!(expired[0].contains("expiry"));

        // Package coverage audit detects unsigned injected entry
        let doc_bytes = b"<Document/>".as_slice();
        let digest_b64 =
            base64::engine::general_purpose::STANDARD.encode(sm3::Sm3::digest(doc_bytes));
        let zip_bytes = archive(&[
            ("Doc_0/Document.xml", doc_bytes),
            ("Doc_0/Injected.xml", b"<Evil/>"),
        ]);
        let sig = Signature {
            id: "s1".into(),
            base_loc: "Doc_0/Signs/Sign_0/Signature.xml".into(),
            references: vec![crate::model::SignReference {
                file_ref: "/Doc_0/Document.xml".into(),
                check_method: "SM3".into(),
                check_value: digest_b64,
            }],
            ..Default::default()
        };
        let reports = verify(zip_bytes, &[sig]).unwrap();
        assert_eq!(reports[0].uncovered_files, vec!["Doc_0/Injected.xml"]);
    }

    #[test]
    fn parse_trust_anchors_ignores_garbage_and_parses_pem_from_fixture_cert() {
        assert!(parse_trust_anchors_pem_or_der(b"not a cert").is_empty());
        let fixture = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/v4-ride-right.ofd"),
        )
        .unwrap();
        let pkg = crate::open(fixture.clone()).unwrap();
        let mut container = Container::open(fixture).unwrap();
        let sv_loc = pkg.documents[0].signatures[0]
            .signed_value_loc
            .as_deref()
            .unwrap();
        let sv = container.read_normalized(sv_loc).unwrap();
        let ses = decode_ses_signature(&sv).unwrap();
        let b64 = base64::engine::general_purpose::STANDARD.encode(&ses.signer_cert_der);
        let pem = format!("-----BEGIN CERTIFICATE-----\n{b64}\n-----END CERTIFICATE-----\n");
        assert_eq!(parse_trust_anchors_pem_or_der(pem.as_bytes()).len(), 1);
        assert_eq!(
            parse_trust_anchors_pem_or_der(&ses.signer_cert_der).len(),
            1
        );
        // Bare Base64 without PEM header/footer (format used by rootca.gov.cn .cer files).
        assert_eq!(parse_trust_anchors_pem_or_der(b64.as_bytes()).len(), 1);
    }

    #[test]
    fn pkcs7_p7b_bundle_and_rsa_pkcs1_v15_chain_verify() {
        // Self-contained 1024-bit RSA test chain (.p7b DER):
        //   [0] SubCA signed by RootCA with sha1WithRSAEncryption
        //   [1] RootCA self-signed with sha256WithRSAEncryption
        const TEST_CHAIN_P7B_B64: &str = "\
MIIEQwYJKoZIhvcNAQcCoIIENDCCBDACAQExADALBgkqhkiG9w0BBwGgggQYMIIB\
+TCCAWKgAwIBAgIUKr+vRpUxGQuFbc6h6ZcUG1rhbL0wDQYJKoZIhvcNAQEFBQAw\
LjEaMBgGA1UEAwwRT0ZEIFRlc3QgUlNBIFJvb3QxEDAOBgNVBAoMB1Rlc3RPcmcw\
HhcNMjYxMjA4MDYwMDUyWhcNMzYxMjA1MDYwMDUyWjAvMRswGQYDVQQDDBJPRkQg\
VGVzdCBSU0EgU3ViQ0ExEDAOBgNVBAoMB1Rlc3RPcmcwgZ8wDQYJKoZIhvcNAQEB\
BQADgY0AMIGJAoGBANHJHJVqPUDml9mFsFgTa49UU6W7L0ozxGmp3VzMdEv8Z2Nf\
PSS20TvEgvhfTprfDVA4gKS4YygJHq3AgYq9pK0ZCY/R2v3rvd6sSHJ/Nq4Tzh3J\
Yj9OCKZnqR8prL8AWX/qfcnNxAZvRdmICTBiuZTYbiEy1SuuhiBPjPBHJmg7AgMB\
AAGjEzARMA8GA1UdEwEB/wQFMAMBAf8wDQYJKoZIhvcNAQEFBQADgYEANuPskCes\
sUnOhB0PygzSmYpPnRgRuMFoCLZLDkLwvJSEnA1V4xBcdgEy/Ju7lmW+V7hYxV7o\
XU/r/QIUEW6YjzIrvoCkXwSEVUchBNU4HoBwGeUnhOgh+4iJvp7azEzeVEp0wQaW\
FE/KMTJEUmlSHqIm0dyNaLny8iPyHRZ3WrUwggIXMIIBgKADAgECAhQPbxeYDzed\
A5rGfGOL4A8a0m+bUzANBgkqhkiG9w0BAQsFADAuMRowGAYDVQQDDBFPRkQgVGVz\
dCBSU0EgUm9vdDEQMA4GA1UECgwHVGVzdE9yZzAeFw0yNjEyMDgwNjAwNTJaFw0z\
NjEyMDUwNjAwNTJaMC4xGjAYBgNVBAMMEU9GRCBUZXN0IFJTQSBSb290MRAwDgYD\
VQQKDAdUZXN0T3JnMIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQDTPWu16FUW\
rciHnBx+0UVhm0L6CzjtV/10OBwkYyI3cNunQen0N1PdUMUY4wNr+AqZBUvn98tZ\
6DObS9ejptHgdSQS23F6u4VmdNMp+w9aMay0iP0g5JxXWHxbF3TrVqSdkdVryHmx\
irESPz5JUYi1jo5hCktyRd/3Ve1aOvR8ZQIDAQABozIwMDAdBgNVHQ4EFgQU2tOa\
CZnXByJw++PGu580q4AFMjwwDwYDVR0TAQH/BAUwAwEB/zANBgkqhkiG9w0BAQsF\
AAOBgQCTwUUsaDh174IKrPLozhlpsf6H9k5unoQ5YYAIAPmfBMvASXnowb/ougr1\
o7fMYdHTgtH3CHTMF7YXAUzp4eqFAST/htKcMeUXNQdk8zHAAaS08EdzRVVUO3bV\
0e6TqShbY7AJQCiHTWKNNMoPC4YoyLafTQ7Iu8RdIsnPWNvMsTEA";

        let p7b_der = base64::engine::general_purpose::STANDARD
            .decode(TEST_CHAIN_P7B_B64)
            .unwrap();
        let ders = parse_trust_anchors_pem_or_der(&p7b_der);
        assert_eq!(ders.len(), 2, "must unpack both certificates from .p7b");

        // Also test PEM PKCS7 header wrapping.
        let p7b_pem = format!("-----BEGIN PKCS7-----\n{TEST_CHAIN_P7B_B64}\n-----END PKCS7-----\n");
        assert_eq!(parse_trust_anchors_pem_or_der(p7b_pem.as_bytes()).len(), 2);

        let sub_info = inspect_certificate_der(&ders[0]).unwrap();
        let root_info = inspect_certificate_der(&ders[1]).unwrap();
        assert_eq!(sub_info.subject_cn.as_deref(), Some("OFD Test RSA SubCA"));
        assert_eq!(root_info.subject_cn.as_deref(), Some("OFD Test RSA Root"));
        assert!(sub_info.is_ca);
        assert!(root_info.is_ca);
        assert!(root_info.self_signed);
        assert_eq!(root_info.public_key_alg, "RSA");

        // Verify SHA-256 self-signature on RootCA and SHA-1 signature on SubCA -> RootCA!
        let sub_cert = Certificate::from_der(&ders[0]).unwrap();
        let root_cert = Certificate::from_der(&ders[1]).unwrap();
        assert!(verify_cert_issued_by(&root_cert, &root_cert));
        assert!(verify_cert_issued_by(&sub_cert, &root_cert));
        assert!(!verify_cert_issued_by(&root_cert, &sub_cert));

        // Verify trust chain resolution via parse_and_check_cert:
        let (_, status, _, chain) = parse_and_check_cert(&ders[0], &[], &[root_cert], &[]);
        assert_eq!(status, TrustStatus::TrustedByAnchor);
        assert_eq!(chain.len(), 2);
        assert!(chain[0].issuer_verified);
        assert!(chain[1].is_trust_anchor);
        assert!(chain[1].issuer_verified);
    }

    #[test]
    fn bmp_string_rdn_decodes_chinese_utf16be() {
        // "国家税务总局" encoded as ASN.1 BMPString (tag 0x1E, UTF-16BE).
        let text = "国家税务总局";
        let mut payload = Vec::new();
        for unit in text.encode_utf16() {
            payload.extend_from_slice(&unit.to_be_bytes());
        }
        let mut tlv = vec![0x1e, payload.len() as u8];
        tlv.extend_from_slice(&payload);
        let any = der::Any::from_der(&tlv).unwrap();
        assert_eq!(decode_asn1_string(&any).as_deref(), Some("国家税务总局"));
    }

    #[test]
    fn crl_revocation_detects_revoked_cert_and_ignores_forged_crl() {
        // Self-contained 1024-bit RSA test root, revoked leaf (serial 10:01), and signed X.509 CRL.
        const ROOT_DER_B64: &str = "\
MIICFzCCAYCgAwIBAgIUFqdcgXFJv8pq8lFl0p624nLYzr0wDQYJKoZIhvcNAQEL\
BQAwLjEaMBgGA1UEAwwRT0ZEIENSTCBUZXN0IFJvb3QxEDAOBgNVBAoMB1Rlc3RP\
cmcwHhcNMjYxMjA4MDYxMTE1WhcNMzYxMjA1MDYxMTE1WjAuMRowGAYDVQQDDBFP\
RkQgQ1JMIFRlc3QgUm9vdDEQMA4GA1UECgwHVGVzdE9yZzCBnzANBgkqhkiG9w0B\
AQEFAAOBjQAwgYkCgYEA4HaxIAjZ7kFcONK5yO2Hz3TylzMb+MgHYJCQAxxAipup\
y42Qq+cLLaLCc/siHVP8xtyY7KcnpRvmUcilL1C7gbUgVfg1A9Bci1XhRz1npydu\
aoVu3ULGz/nFg07JtNtlXxyrRo0kB+gx50pvAEkz9d2hOsV7HlAKibYxYqPAUGsC\
AwEAAaMyMDAwHQYDVR0OBBYEFFxxJ+XpRFs0O4I5EiJUrZ1WuzMYMA8GA1UdEwEB\
/wQFMAMBAf8wDQYJKoZIhvcNAQELBQADgYEAu9c5MULfReIDrl8dP3x7BHmz6O89\
5yD5IHZKiaV3yRyRAk+rxM23BOZ3vWWLvw9Um4kYrL9uXhU4Mats8YuuMdvUy4Ew\
04MKTqQ0UHEtKkI3AaDpbeE2Hw2bKWUUINaMTCf1Qnf8WxPfb+KPIafjaJ4xgAVh\
vP85rWWPD5FroxI=";
        const LEAF_DER_B64: &str = "\
MIIB0DCCATmgAwIBAgICEAEwDQYJKoZIhvcNAQELBQAwLjEaMBgGA1UEAwwRT0ZE\
IENSTCBUZXN0IFJvb3QxEDAOBgNVBAoMB1Rlc3RPcmcwHhcNMjYxMjA4MDYxMTE1\
WhcNMjcxMjA4MDYxMTE1WjAtMRkwFwYDVQQDDBBPRkQgUmV2b2tlZCBMZWFmMRAw\
DgYDVQQKDAdUZXN0T3JnMIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQDJ4cX6\
ooUaNN2Sc0jtgKMQSUVjSFndQo5AGdORzyy5Y3UBn4Q5fpvjO8FBjgqtdeIZlfg5\
APFqnQCTi5wb34/DBExc67dkFCluLkV6h0bdQS2LOJziGJdBkaQgzQ0yGbSNLhVt\
TlsGfzUwESwECYaebVdUR+u4IKP7rrilpZgDkwIDAQABMA0GCSqGSIb3DQEBCwUA\
A4GBADlWRXEyjS2C37T37Q3G1SXX5b/5C2U+2+mO2D9+l6UAc3duuurlmn/Jebjc\
tzxbZBcFyHDpzx/DyNpNgnrzXFsX+2qLkSqbQhXTBWxpEg4VQ2IIAXrYxfytf1gX\
2MVL8eRWah1pYzpPjHgCX5xkA4fqh8gA9nQEyygzeFIlqPCa";
        const CRL_DER_B64: &str = "\
MIIBHTCBhwIBATANBgkqhkiG9w0BAQsFADAuMRowGAYDVQQDDBFPRkQgQ1JMIFRl\
c3QgUm9vdDEQMA4GA1UECgwHVGVzdE9yZxcNMjYxMjA4MDYxMTE1WhcNMjcwMTA3\
MDYxMTE1WjAVMBMCAhABFw0yNjEyMDgwNjExMTVaoA4wDDAKBgNVHRQEAwIBATAN\
BgkqhkiG9w0BAQsFAAOBgQBH+0/VkQ+yUEHqF28RW1Lwhaq2LWqf4wdOXC/GbveK\
XYvxUekpiRcm6KY1dBHd06xDrhUdzNeI2HF5XJBagtk8SMvKRytaqTnpFtXVfO9s\
9rwGrST3cRDCg9+OzxY1qwHk6czWt3XfREwv/tweMNtkkcfHCrFyBUkVIYI3gDVp\
yA==";

        let root_der = base64::engine::general_purpose::STANDARD
            .decode(ROOT_DER_B64)
            .unwrap();
        let leaf_der = base64::engine::general_purpose::STANDARD
            .decode(LEAF_DER_B64)
            .unwrap();
        let crl_der = base64::engine::general_purpose::STANDARD
            .decode(CRL_DER_B64)
            .unwrap();

        // Parse DER, PEM, and bare-Base64 CRL inputs; reject garbage.
        assert!(parse_crls_pem_or_der(b"not a crl").is_empty());
        assert_eq!(parse_crls_pem_or_der(&crl_der).len(), 1);
        let crl_pem = format!("-----BEGIN X509 CRL-----\n{CRL_DER_B64}\n-----END X509 CRL-----\n");
        assert_eq!(parse_crls_pem_or_der(crl_pem.as_bytes()).len(), 1);
        assert_eq!(parse_crls_pem_or_der(CRL_DER_B64.as_bytes()).len(), 1);

        let info = inspect_crl_der(&crl_der).unwrap();
        assert_eq!(info.issuer_cn.as_deref(), Some("OFD CRL Test Root"));
        assert_eq!(info.issuer_org.as_deref(), Some("TestOrg"));
        assert_eq!(info.revoked_count, 1);
        assert_eq!(info.signature_alg, "SHA256withRSA");

        let root_cert = Certificate::from_der(&root_der).unwrap();
        let crl = CertificateList::from_der(&crl_der).unwrap();

        // Without CRL -> leaf chains to root and is trusted.
        let (_, status_no_crl, _, chain_ok) =
            parse_and_check_cert(&leaf_der, &[], std::slice::from_ref(&root_cert), &[]);
        assert_eq!(status_no_crl, TrustStatus::TrustedByAnchor);
        assert_eq!(chain_ok.len(), 2);
        assert!(chain_ok[0].revoked_reason.is_none());

        // With valid CRL signed by root -> leaf serial 10:01 is flagged revoked!
        let (_, status_with_crl, _, chain_revoked) =
            parse_and_check_cert(&leaf_der, &[], std::slice::from_ref(&root_cert), &[crl]);
        assert!(chain_revoked[0].revoked_reason.is_some());
        match status_with_crl {
            TrustStatus::CertRevoked(reason) => {
                assert!(reason.contains("OFD Revoked Leaf"), "got: {reason}");
                assert!(reason.contains("10:01"), "got: {reason}");
            }
            other => panic!("expected CertRevoked, got {other:?}"),
        }

        // Flip a signature bit in the CRL -> forged CRL must be cryptographically rejected!
        let mut forged_der = crl_der.clone();
        *forged_der.last_mut().unwrap() ^= 0x01;
        let forged_crl = CertificateList::from_der(&forged_der).unwrap();
        let (_, status_forged, _, _) =
            parse_and_check_cert(&leaf_der, &[], &[root_cert], &[forged_crl]);
        assert_eq!(status_forged, TrustStatus::TrustedByAnchor);
    }

    #[test]
    fn builtin_national_roots_parse_and_verify_cryptographically() {
        let builtins = builtin_root_anchors();
        assert!(
            builtins.len() >= 9,
            "expected 7 NRCAC roots + China Tax CA bundle, got {}",
            builtins.len()
        );
        let all_ders: Vec<Vec<u8>> = builtins.iter().map(|b| b.der.clone()).collect();
        for item in &builtins {
            let info = inspect_certificate_der(&item.der)
                .unwrap_or_else(|| panic!("failed to parse built-in root: {}", item.label));
            assert!(
                verify_cert_signed_by_any(&item.der, &all_ders),
                "built-in root failed cryptographic verification: {} ({:?})",
                item.label,
                info.subject_cn
            );
        }
    }

    #[test]
    fn cms_message_digest_accepts_direct_and_gbt33190_prehashed_signature_xml() {
        let sig_xml = b"<ofd:Signature><ofd:SignedInfo/></ofd:Signature>";
        let direct = sm3::Sm3::digest(sig_xml).to_vec();
        let prehashed = sm3::Sm3::digest(&direct).to_vec();
        let tampered = sm3::Sm3::digest(b"<ofd:Signature><ofd:Evil/></ofd:Signature>").to_vec();

        // Direct detached CMS: messageDigest == SM3(Signature.xml)
        assert!(matches_cms_signature_xml_hash(
            &direct,
            "1.2.156.10197.1.401",
            sig_xml
        ));
        // GB/T 33190 §18.2.1 pre-hashed detached CMS (AISINO / CAAC): SM3(SM3(Signature.xml))
        assert!(matches_cms_signature_xml_hash(
            &prehashed,
            "1.2.156.10197.1.401",
            sig_xml
        ));
        // Tampered Signature.xml must still fail!
        assert!(!matches_cms_signature_xml_hash(
            &tampered,
            "1.2.156.10197.1.401",
            sig_xml
        ));
        assert!(!matches_cms_signature_xml_hash(
            &prehashed,
            "1.2.156.10197.1.401",
            b"<tampered/>"
        ));
    }

    #[test]
    fn builtin_cwca_aisino_sub_cas_chain_cryptographically_to_builtin_nrcac_roots() {
        let roots: Vec<Vec<u8>> = builtin_root_anchors().into_iter().map(|b| b.der).collect();
        let app_cas = builtin_app_ca_anchors();
        assert_eq!(app_cas.len(), 6);
        let inter_ders: Vec<Vec<u8>> = app_cas.iter().map(|b| b.der.clone()).collect();
        for item in &app_cas {
            assert!(
                verify_cert_chains_to_any(&item.der, &inter_ders, &roots),
                "built-in app CA failed multi-hop chain to NRCAC root: {}",
                item.label
            );
        }
    }

    fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }
}
