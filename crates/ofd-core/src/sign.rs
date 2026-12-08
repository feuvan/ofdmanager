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
use der::{Decode, Encode};
use digest::Digest;
use sm2::dsa::{signature::Verifier, Signature as Sm2Signature, VerifyingKey as Sm2VerifyingKey};
use x509_cert::Certificate;

use crate::container::{Container, ContainerLimits};
use crate::error::{OfdError, Result};
use crate::model::{Signature, SignatureType};
use crate::ses::{
    decode_cms_signed_data, decode_oid_bytes, decode_ses_seal_der, decode_ses_signature,
    decode_sm2_rs_64, CmsSignerId,
};

/// Default SM2 distinguishing identifier per GM/T 0009-2012 §10.
const SM2_DEFAULT_DISTID: &str = "1234567812345678";
const OID_SM3_WITH_SM2: &str = "1.2.156.10197.1.501";
const OID_SM2_SIGN: &str = "1.2.156.10197.1.301.1";
const OID_SM2_CURVE: &str = "1.2.156.10197.1.301";
const OID_EC_PUBLIC_KEY: &str = "1.2.840.10045.2.1";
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
    /// Signer certificate parsed cleanly, but no matching CA trust anchor was supplied.
    UntrustedNoAnchor,
    /// Certificate could not be parsed or had invalid structure.
    CertInvalid(String),
    /// No signer certificate was present in `SignedValue`.
    NoCertificate,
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
        },
    )
}

/// Parse one or more X.509 certificates from PEM (`-----BEGIN CERTIFICATE-----`)
/// or raw DER bytes for use in [`VerifyOptions::trust_anchors`].
pub fn parse_trust_anchors_pem_or_der(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    if let Ok(text) = std::str::from_utf8(bytes) {
        if text.contains("-----BEGIN CERTIFICATE-----") {
            let mut in_block = false;
            let mut b64 = String::new();
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed == "-----BEGIN CERTIFICATE-----" {
                    in_block = true;
                    b64.clear();
                } else if trimmed == "-----END CERTIFICATE-----" {
                    if in_block {
                        if let Ok(der) = base64::engine::general_purpose::STANDARD.decode(&b64) {
                            if Certificate::from_der(&der).is_ok() {
                                out.push(der);
                            }
                        }
                    }
                    in_block = false;
                    b64.clear();
                } else if in_block {
                    b64.push_str(trimmed);
                }
            }
            return out;
        }
    }
    if Certificate::from_der(bytes).is_ok() {
        out.push(bytes.to_vec());
    }
    out
}

/// Verify signatures with full control over container limits and trusted CA anchors.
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
    let all_entries: Vec<String> = container
        .entry_names()
        .into_iter()
        .filter(|name| !name.ends_with('/'))
        .collect();
    Ok(signatures
        .iter()
        .map(|signature| verify_one(&mut container, signature, &anchors, &all_entries))
        .collect())
}

fn verify_one(
    c: &mut Container,
    sig: &Signature,
    trust_anchors: &[Certificate],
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

    // Layers 2–4: Signature.xml hash binding, SM2 math verification, certificate info.
    let crypto_layer = verify_crypto_layer(c, sig, trust_anchors);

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

        let (signer_cert, trust_status, cert_parsed) =
            parse_and_check_cert(&ses.signer_cert_der, &[], trust_anchors);

        let crypto_status = if data_hash_ok != Some(true) {
            CryptoStatus::DataHashMismatch
        } else if let Some(ref cert) = cert_parsed {
            verify_signature_with_cert(cert, &ses.sign_alg_oid, &ses.tbs_der, &ses.signature)
        } else {
            CryptoStatus::MalformedSignedValue("invalid signer X.509 certificate".into())
        };

        let (seal_info, seal_crypto_status, seal_cert_authorized) = match ses.eseal {
            Some(ref seal) => {
                let (maker_cert_info, _, maker_cert_parsed) = match seal.maker_cert_der.as_deref() {
                    Some(der) => parse_and_check_cert(der, &[], trust_anchors),
                    None => (None, TrustStatus::NoCertificate, None),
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
            trust_status,
            seal_cert_authorized,
            validity_warnings,
        };
    }

    // 2. Try GM/T 0010 / RFC 5652 CMS SignedData.
    if let Some(cms) = decode_cms_signed_data(&sv_bytes) {
        let data_hash_ok = match (cms.message_digest.as_deref(), sig_xml_bytes.as_deref()) {
            (Some(md), Some(xml)) => Some(matches_signature_xml_hash(md, &cms.digest_alg_oid, xml)),
            _ => None,
        };

        let bundle_certs: Vec<Certificate> = cms
            .certificates
            .iter()
            .filter_map(|der| Certificate::from_der(der).ok())
            .collect();
        let cert_der = select_cms_signer_cert(&cms.certificates, cms.signer_id.as_ref());
        let (signer_cert, trust_status, cert_parsed) = match cert_der {
            Some(der) => parse_and_check_cert(der, &bundle_certs, trust_anchors),
            None => (None, TrustStatus::NoCertificate, None),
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
                    // Combine digest + sign OIDs if sign_alg_oid is bare SM2 (`1.2.156.10197.1.301`
                    // or GM/T 0006 `1.2.156.10197.1.301.1` SM2-1 digital signature).
                    let effective_alg = if cms.sign_alg_oid == OID_SM2_CURVE
                        || cms.sign_alg_oid == OID_SM2_SIGN
                        || cms.sign_alg_oid == OID_EC_PUBLIC_KEY
                    {
                        if matches!(resolve_method(&cms.digest_alg_oid), Method::Sm3) {
                            OID_SM3_WITH_SM2
                        } else {
                            &cms.sign_alg_oid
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
    } else {
        CryptoStatus::UnsupportedAlgorithm(alg_oid.to_string())
    }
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

/// Walk up to 8 levels of X.509 issuer certificates (from CMS intermediates
/// and caller-supplied trust anchors) to verify whether `leaf` chains to any
/// caller-supplied trust anchor.
fn check_trust_chain(
    leaf: &Certificate,
    intermediates: &[Certificate],
    trust_anchors: &[Certificate],
) -> bool {
    const MAX_CHAIN_DEPTH: usize = 8;
    if trust_anchors.is_empty() {
        return false;
    }
    let mut visited: Vec<&Certificate> = Vec::with_capacity(MAX_CHAIN_DEPTH + 1);
    let mut current = leaf;
    for _ in 0..MAX_CHAIN_DEPTH {
        if trust_anchors.iter().any(|anchor| anchor == current) {
            return true;
        }
        if trust_anchors
            .iter()
            .any(|anchor| verify_cert_issued_by(current, anchor))
        {
            return true;
        }
        if current.tbs_certificate.subject == current.tbs_certificate.issuer {
            // Self-signed certificate not in trust_anchors.
            return false;
        }
        visited.push(current);
        let next = intermediates
            .iter()
            .chain(trust_anchors.iter())
            .find(|cand| !visited.contains(cand) && verify_cert_issued_by(current, cand));
        match next {
            Some(issuer) => current = issuer,
            None => return false,
        }
    }
    false
}

fn parse_and_check_cert(
    der: &[u8],
    intermediates: &[Certificate],
    trust_anchors: &[Certificate],
) -> (Option<CertificateInfo>, TrustStatus, Option<Certificate>) {
    let cert = match Certificate::from_der(der) {
        Ok(c) => c,
        Err(e) => {
            return (
                None,
                TrustStatus::CertInvalid(format!("X.509 decode failed: {e}")),
                None,
            )
        }
    };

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

    let info = CertificateInfo {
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
    };

    // Check against caller-supplied trust anchors, walking any intermediate CAs
    // bundled in the signature or supplied in `trust_anchors` (pure Rust, no OS I/O).
    let trusted = check_trust_chain(&cert, intermediates, trust_anchors);

    let trust_status = if trusted {
        TrustStatus::TrustedByAnchor
    } else {
        TrustStatus::UntrustedNoAnchor
    };

    (Some(info), trust_status, Some(cert))
}

fn find_rdn_attr(name: &x509_cert::name::Name, target_oid: &str) -> Option<String> {
    for rdn in &name.0 {
        for atv in rdn.0.iter() {
            if atv.oid.to_string() == target_oid {
                if let Ok(s) = std::str::from_utf8(atv.value.value()) {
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
