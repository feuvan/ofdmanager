//! Structured ASN.1 DER decoding of:
//! - GB/T 38540-2020 (v4) and GM/T 0031-2014 (v1) **Security Electronic Seals**
//!   (`SES_Signature`, `TBS_Sign`, `SESeal`, `SES_ESealInfo`, `SES_ESPictureInfo`).
//! - GM/T 0010-2012 (`1.2.156.10197.6.1.4.2.2`) and RFC 5652
//!   (`1.2.840.113549.1.7.2`) **CMS `SignedData`** used by `Type="Sign"` OFD
//!   signatures (GB/T 33190 §18).

/// The seal face decoded from a SES structure.
#[derive(Debug, Clone)]
pub struct SealPicture {
    /// Picture type, lowercased (`"ofd"`, `"png"`, `"jpg"`, …).
    pub kind: String,
    /// Raw picture bytes (an OFD package for `ofd`, else a raster image).
    pub data: Vec<u8>,
    /// Declared dimensions (millimetres or hundredths of a mm per producer), if present.
    pub width: Option<i64>,
    pub height: Option<i64>,
}

/// Decoded `SESeal` (inner electronic seal signed by the seal-making authority).
#[derive(Debug, Clone)]
pub struct SesSeal {
    /// Raw DER bytes signed by `maker_signature`:
    /// - GB/T 38540 v4: `SES_SealInfo` TLV bytes.
    /// - GM/T 0031 v1: `eSealInfo || cert || signatureAlgorithm` concatenated TLVs (§7.2).
    pub maker_tbs_der: Vec<u8>,
    /// Seal header version (typically 1 or 4).
    pub version: Option<i64>,
    /// Seal vendor identifier (`SES_Header.vid`).
    pub vid: Option<String>,
    /// Electronic seal unique ID (`esID`).
    pub es_id: Option<String>,
    /// Seal display name (`SES_ESPropertyInfo.name`).
    pub name: Option<String>,
    /// Seal type integer (`SES_ESPropertyInfo.type`).
    pub seal_type: Option<i64>,
    /// `SES_ESPropertyInfo.certListType` (GB/T 38540 v4: `1` = cert DER list, `2` = cert digest list).
    pub cert_list_type: Option<i64>,
    /// Authorized signer certificates or certificate digests from `SES_ESPropertyInfo.certList`.
    pub cert_list: Vec<Vec<u8>>,
    /// Creation time string (`SES_ESPropertyInfo.createDate`), if present.
    pub create_date: Option<String>,
    /// Validity start time string, if present.
    pub valid_start: Option<String>,
    /// Validity end time string, if present.
    pub valid_end: Option<String>,
    /// Seal-maker X.509 certificate DER bytes (`SESeal.cert`).
    pub maker_cert_der: Option<Vec<u8>>,
    /// Seal-maker signing algorithm OID (`SESeal.signAlgID`).
    pub maker_sign_alg_oid: Option<String>,
    /// Seal-maker signature bytes (`SESeal.signedValue`, BIT STRING payload).
    pub maker_signature: Option<Vec<u8>>,
}

/// Decoded `SES_Signature` (GB/T 38540 v4 or GM/T 0031 v1).
#[derive(Debug, Clone)]
pub struct SesSignature {
    /// `TBS_Sign.version` (1 for GM/T 0031, 4 for GB/T 38540).
    pub version: i64,
    /// Complete DER TLV bytes of `toSign` (`TBS_Sign`), which is the message signed by `signature`.
    pub tbs_der: Vec<u8>,
    /// Embedded `SESeal` inside `TBS_Sign`.
    pub eseal: Option<SesSeal>,
    /// Signing time string (`timeInfo`), if present.
    pub time_info: Option<String>,
    /// Hash of the signed OFD `Signature.xml` (`dataHash`, BIT STRING payload).
    pub data_hash: Vec<u8>,
    /// Signed document property info (typically `/Doc_0/Signs/Sign_0/Signature.xml`).
    pub property_info: Option<String>,
    /// Signer X.509 certificate DER bytes.
    pub signer_cert_der: Vec<u8>,
    /// Signature algorithm OID (e.g., `1.2.156.10197.1.501` for `sm3WithSM2`).
    pub sign_alg_oid: String,
    /// Signature bytes (`BIT STRING` payload: ASN.1 `SEQUENCE { r, s }` or 64-byte raw `r || s`).
    pub signature: Vec<u8>,
}

/// `SignerIdentifier` from CMS `SignerInfo` (RFC 5652 §5.3 / GM/T 0010).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CmsSignerId {
    /// `IssuerAndSerialNumber` (`SEQUENCE { issuer Name, serialNumber INTEGER }`).
    IssuerAndSerialNumber {
        /// Raw DER TLV bytes of `issuer` (`Name`).
        issuer_der: Vec<u8>,
        /// Raw content bytes of `serialNumber` (`INTEGER`), with leading zero stripped when positive.
        serial_bytes: Vec<u8>,
    },
    /// `subjectKeyIdentifier [0] IMPLICIT OCTET STRING`.
    SubjectKeyIdentifier(Vec<u8>),
}

/// Decoded CMS `SignedData` (`GM/T 0010` SM2 SignedData or `RFC 5652` SignedData).
#[derive(Debug, Clone)]
pub struct CmsSignedData {
    /// Outer ContentType OID (`1.2.156.10197.6.1.4.2.2` or `1.2.840.113549.1.7.2`).
    pub content_type_oid: String,
    /// X.509 certificates embedded in `SignedData.certificates [0]`.
    pub certificates: Vec<Vec<u8>>,
    /// Signer identifier (`SignerInfo.sid`) used to select the signer certificate from `certificates`.
    pub signer_id: Option<CmsSignerId>,
    /// Digest algorithm OID from `SignerInfo`.
    pub digest_alg_oid: String,
    /// Signature algorithm OID from `SignerInfo`.
    pub sign_alg_oid: String,
    /// If `signedAttrs [0]` is present, its DER re-encoded with universal SET tag `0x31`
    /// (per RFC 5652 §5.4 / GM/T 0010) — the exact bytes signed by `signature`.
    pub signed_attrs_set_der: Option<Vec<u8>>,
    /// Value of the `messageDigest` (`1.2.840.113549.1.9.4`) attribute inside `signedAttrs`, if present.
    pub message_digest: Option<Vec<u8>>,
    /// Encapsulated content bytes (`eContent`), if attached rather than detached.
    pub encap_content: Option<Vec<u8>>,
    /// Raw signature octets from `SignerInfo.signature`.
    pub signature: Vec<u8>,
    /// Total number of `SignerInfo` entries in `signerInfos`.
    pub signer_info_count: usize,
}

// ---- minimal DER reader ----------------------------------------------------

/// One DER TLV: its tag octet, full raw TLV bytes (header + content), and content slice.
#[derive(Clone, Copy)]
struct Tlv<'a> {
    tag: u8,
    raw: &'a [u8],
    content: &'a [u8],
}

impl<'a> Tlv<'a> {
    fn is_constructed(&self) -> bool {
        self.tag & 0x20 != 0
    }
}

/// Read one TLV from the front of `input`, returning it and the remainder.
fn read_tlv(input: &[u8]) -> Option<(Tlv<'_>, &[u8])> {
    if input.len() < 2 {
        return None;
    }
    let tag = input[0];
    let len_byte = input[1];
    let (len, hdr) = if len_byte < 0x80 {
        (len_byte as usize, 2)
    } else {
        let n = (len_byte & 0x7f) as usize;
        if n == 0 || n > 4 || input.len() < 2 + n {
            return None;
        }
        let mut l = 0usize;
        for i in 0..n {
            l = (l << 8) | input[2 + i] as usize;
        }
        (l, 2 + n)
    };
    let end = hdr.checked_add(len)?;
    if input.len() < end {
        return None;
    }
    Some((
        Tlv {
            tag,
            raw: &input[..end],
            content: &input[hdr..end],
        },
        &input[end..],
    ))
}

/// Parse all TLVs directly contained in `content`.
fn children(content: &[u8]) -> Vec<Tlv<'_>> {
    const MAX_CHILDREN: usize = 4096;
    let mut out = Vec::new();
    let mut rest = content;
    while out.len() < MAX_CHILDREN {
        let Some((tlv, next)) = read_tlv(rest) else {
            break;
        };
        out.push(tlv);
        if next.len() == rest.len() {
            break;
        }
        rest = next;
    }
    out
}

// ASN.1 universal tags.
const INTEGER: u8 = 0x02;
const BIT_STRING: u8 = 0x03;
const OCTET_STRING: u8 = 0x04;
const OID: u8 = 0x06;
const UTF8_STRING: u8 = 0x0c;
const PRINTABLE_STRING: u8 = 0x13;
const IA5_STRING: u8 = 0x16;
const UTC_TIME: u8 = 0x17;
const GENERALIZED_TIME: u8 = 0x18;
const SEQUENCE: u8 = 0x30;
const SET: u8 = 0x31;

fn is_string(tag: u8) -> bool {
    matches!(
        tag,
        IA5_STRING | UTF8_STRING | PRINTABLE_STRING | UTC_TIME | GENERALIZED_TIME
    )
}

fn string_value(tlv: &Tlv) -> Option<String> {
    if is_string(tlv.tag) {
        std::str::from_utf8(tlv.content)
            .ok()
            .map(|s| s.trim().to_string())
    } else if tlv.tag == BIT_STRING {
        let bytes = bit_string_bytes(tlv)?;
        std::str::from_utf8(bytes)
            .ok()
            .map(|s| s.trim().to_string())
    } else {
        None
    }
}

fn bit_string_bytes<'a>(tlv: &Tlv<'a>) -> Option<&'a [u8]> {
    if tlv.tag != BIT_STRING || tlv.content.is_empty() {
        return None;
    }
    // First byte of a DER BIT STRING is the number of unused bits (must be 0..=7).
    if tlv.content[0] > 7 {
        return None;
    }
    Some(&tlv.content[1..])
}

fn int_value(tlv: &Tlv) -> Option<i64> {
    if tlv.tag != INTEGER || tlv.content.is_empty() || tlv.content.len() > 8 {
        return None;
    }
    let mut v: i64 = if tlv.content[0] & 0x80 != 0 { -1 } else { 0 };
    for &b in tlv.content {
        v = (v << 8) | b as i64;
    }
    Some(v)
}

/// Decode a DER OBJECT IDENTIFIER content slice into dotted decimal string.
pub fn decode_oid_bytes(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    let first = bytes[0];
    let mut arcs = vec![u64::from(first / 40), u64::from(first % 40)];
    let mut cur: u64 = 0;
    let mut in_arc = false;
    for &b in &bytes[1..] {
        cur = cur.checked_shl(7)?.checked_add(u64::from(b & 0x7f))?;
        in_arc = true;
        if b & 0x80 == 0 {
            arcs.push(cur);
            cur = 0;
            in_arc = false;
        }
    }
    if in_arc {
        return None;
    }
    Some(
        arcs.into_iter()
            .map(|a| a.to_string())
            .collect::<Vec<_>>()
            .join("."),
    )
}

fn oid_value(tlv: &Tlv) -> Option<String> {
    if tlv.tag == OID {
        decode_oid_bytes(tlv.content)
    } else if tlv.tag == SEQUENCE {
        // AlgorithmIdentifier ::= SEQUENCE { algorithm OID, parameters ANY OPTIONAL }
        children(tlv.content)
            .first()
            .filter(|t| t.tag == OID)
            .and_then(|t| decode_oid_bytes(t.content))
    } else {
        None
    }
}

/// Decode an SM2/ECDSA signature into fixed 64-byte `r || s` format.
/// Accepts either ASN.1 DER `SEQUENCE { r INTEGER, s INTEGER }` or raw 64-byte `r || s`.
pub fn decode_sm2_rs_64(sig: &[u8]) -> Option<[u8; 64]> {
    if sig.len() == 64 {
        let mut out = [0u8; 64];
        out.copy_from_slice(sig);
        return Some(out);
    }
    let (seq, _) = read_tlv(sig)?;
    if seq.tag != SEQUENCE {
        return None;
    }
    let parts = children(seq.content);
    if parts.len() != 2 || parts[0].tag != INTEGER || parts[1].tag != INTEGER {
        return None;
    }
    let mut out = [0u8; 64];
    write_uint_be_32(parts[0].content, &mut out[..32])?;
    write_uint_be_32(parts[1].content, &mut out[32..])?;
    Some(out)
}

fn write_uint_be_32(src: &[u8], dst: &mut [u8]) -> Option<()> {
    let trimmed = src
        .iter()
        .position(|&b| b != 0)
        .map(|i| &src[i..])
        .unwrap_or(&[]);
    if trimmed.len() > 32 {
        return None;
    }
    dst.fill(0);
    let start = 32 - trimmed.len();
    dst[start..].copy_from_slice(trimmed);
    Some(())
}

// ---- SES signature & seal decoding -----------------------------------------

/// Decode a `SES_Signature` from `SignedValue.dat` (supports both GB/T 38540 v4
/// and GM/T 0031 v1).
pub fn decode_ses_signature(der: &[u8]) -> Option<SesSignature> {
    let (outer, _) = read_tlv(der)?;
    if outer.tag != SEQUENCE {
        return None;
    }
    let top = children(outer.content);
    if top.len() < 2 || top[0].tag != SEQUENCE {
        return None;
    }
    let tbs = top[0];
    let tbs_fields = children(tbs.content);
    if tbs_fields.len() < 5 || tbs_fields[0].tag != INTEGER {
        return None;
    }
    let version = int_value(&tbs_fields[0])?;
    let eseal = (tbs_fields[1].tag == SEQUENCE)
        .then(|| decode_eseal(&tbs_fields[1]))
        .flatten();
    let time_info = string_value(&tbs_fields[2]);
    let data_hash = match tbs_fields[3].tag {
        BIT_STRING => bit_string_bytes(&tbs_fields[3])?.to_vec(),
        OCTET_STRING => tbs_fields[3].content.to_vec(),
        _ => return None,
    };
    let property_info = string_value(&tbs_fields[4]);

    if top.len() >= 4 && top[1].tag == OCTET_STRING {
        // GB/T 38540 v4:
        // SEQUENCE { toSign TBS_Sign, cert OCTET STRING, signatureAlgID OID, signature BIT STRING, [timeStamp] }
        let signer_cert_der = top[1].content.to_vec();
        let sign_alg_oid = oid_value(&top[2])?;
        let signature = bit_string_bytes(&top[3])?.to_vec();
        Some(SesSignature {
            version,
            tbs_der: tbs.raw.to_vec(),
            eseal,
            time_info,
            data_hash,
            property_info,
            signer_cert_der,
            sign_alg_oid,
            signature,
        })
    } else if tbs_fields.len() >= 7 && top[1].tag == BIT_STRING {
        // GM/T 0031 v1:
        // TBS_Sign has cert [5] and signatureAlgorithm [6]; outer has [0]=toSign, [1]=signature.
        let signer_cert_der = if tbs_fields[5].tag == OCTET_STRING {
            tbs_fields[5].content.to_vec()
        } else {
            tbs_fields[5].raw.to_vec()
        };
        let sign_alg_oid = oid_value(&tbs_fields[6])?;
        let signature = bit_string_bytes(&top[1])?.to_vec();
        Some(SesSignature {
            version,
            tbs_der: tbs.raw.to_vec(),
            eseal,
            time_info,
            data_hash,
            property_info,
            signer_cert_der,
            sign_alg_oid,
            signature,
        })
    } else {
        None
    }
}

fn decode_eseal(node: &Tlv) -> Option<SesSeal> {
    let fields = children(node.content);
    if fields.is_empty() || fields[0].tag != SEQUENCE {
        return None;
    }
    let info = fields[0];
    let info_fields = children(info.content);
    if info_fields.len() < 4 || info_fields[0].tag != SEQUENCE {
        return None;
    }
    let hfields = children(info_fields[0].content);
    if hfields.len() < 3 || !is_string(hfields[0].tag) || hfields[1].tag != INTEGER {
        return None;
    }
    let version = int_value(&hfields[1]);
    let vid = string_value(&hfields[2]);
    let es_id = string_value(&info_fields[1]);

    // SES_ESPropertyInfo ::= SEQUENCE { type INTEGER, name UTF8String, certListType?, certList, createDate, validStart, validEnd }
    let mut seal_type = None;
    let mut name = None;
    let mut cert_list_type = None;
    let mut cert_list = Vec::new();
    let mut create_date = None;
    let mut valid_start = None;
    let mut valid_end = None;
    if info_fields[2].tag == SEQUENCE {
        let pfields = children(info_fields[2].content);
        if let Some(t) = pfields.first().and_then(int_value) {
            seal_type = Some(t);
        }
        if let Some(n) = pfields.get(1).and_then(string_value) {
            name = Some(n);
        }
        let cert_list_node = if pfields.get(2).is_some_and(|f| f.tag == INTEGER) {
            cert_list_type = int_value(&pfields[2]);
            pfields.get(3)
        } else {
            pfields.get(2)
        };
        if let Some(list_tlv) = cert_list_node {
            extract_ses_cert_list(list_tlv, &mut cert_list);
        }
        // Extract GeneralizedTime / UTCTime fields for createDate / validStart / validEnd.
        let times: Vec<String> = pfields
            .iter()
            .filter(|f| matches!(f.tag, UTC_TIME | GENERALIZED_TIME))
            .filter_map(string_value)
            .collect();
        if times.len() >= 3 {
            create_date = Some(times[0].clone());
            valid_start = Some(times[1].clone());
            valid_end = Some(times[2].clone());
        } else if times.len() == 2 {
            valid_start = Some(times[0].clone());
            valid_end = Some(times[1].clone());
        }
    }

    // v4 SESeal: [0]=eSealInfo, [1]=cert OCTET STRING, [2]=signAlgID OID, [3]=signedValue BIT STRING
    //   maker signs eSealInfo.raw (GB/T 38540-2020 §7.2)
    // v1 SESeal: [0]=eSealInfo, [1]=signInfo SEQUENCE { cert, signatureAlgorithm, signData }
    //   maker signs eSealInfo.raw || cert.raw || signatureAlgorithm.raw (GM/T 0031-2014 §7.2)
    let (maker_tbs_der, maker_cert_der, maker_sign_alg_oid, maker_signature) =
        if fields.len() >= 4 && fields[1].tag == OCTET_STRING {
            (
                info.raw.to_vec(),
                Some(fields[1].content.to_vec()),
                oid_value(&fields[2]),
                bit_string_bytes(&fields[3]).map(|b| b.to_vec()),
            )
        } else if fields.len() >= 2 && fields[1].tag == SEQUENCE {
            let si = children(fields[1].content);
            let mut tbs = info.raw.to_vec();
            if let Some(cert_tlv) = si.first() {
                tbs.extend_from_slice(cert_tlv.raw);
            }
            if let Some(alg_tlv) = si.get(1) {
                tbs.extend_from_slice(alg_tlv.raw);
            }
            let cert = si.first().map(|t| {
                if t.tag == OCTET_STRING {
                    t.content.to_vec()
                } else {
                    t.raw.to_vec()
                }
            });
            let alg = si.get(1).and_then(oid_value);
            let sig = si.get(2).and_then(bit_string_bytes).map(|b| b.to_vec());
            (tbs, cert, alg, sig)
        } else {
            (info.raw.to_vec(), None, None, None)
        };

    Some(SesSeal {
        maker_tbs_der,
        version,
        vid,
        es_id,
        name,
        seal_type,
        cert_list_type,
        cert_list,
        create_date,
        valid_start,
        valid_end,
        maker_cert_der,
        maker_sign_alg_oid,
        maker_signature,
    })
}

/// Extract cert DERs or cert digests from `SES_CertList` (GB/T 38540 v4 CHOICE
/// `[0] SEQUENCE OF OCTET STRING` / `[1] SEQUENCE OF SES_CertDigestObj`, or
/// GM/T 0031 v1 `SEQUENCE OF OCTET STRING`).
fn extract_ses_cert_list(node: &Tlv, out: &mut Vec<Vec<u8>>) {
    let items = if matches!(node.tag, 0xa0 | 0xa1) {
        let inner = children(node.content);
        if inner.len() == 1 && inner[0].tag == SEQUENCE {
            children(inner[0].content)
        } else {
            inner
        }
    } else if node.tag == SEQUENCE {
        children(node.content)
    } else {
        return;
    };
    for item in items {
        if item.tag == OCTET_STRING && !item.content.is_empty() {
            out.push(item.content.to_vec());
        } else if item.tag == SEQUENCE {
            let sub = children(item.content);
            // `SES_CertDigestObj ::= SEQUENCE { type PrintableString, value OCTET STRING }`
            if sub.len() == 2 && is_string(sub[0].tag) && sub[1].tag == OCTET_STRING {
                if !sub[1].content.is_empty() {
                    out.push(sub[1].content.to_vec());
                }
            } else if !item.raw.is_empty() {
                // Direct X.509 Certificate SEQUENCE
                out.push(item.raw.to_vec());
            }
        }
    }
}

/// Decode a standalone `SESeal` DER blob (e.g. `Seal.esl`).
pub fn decode_ses_seal_der(der: &[u8]) -> Option<SesSeal> {
    let (outer, _) = read_tlv(der)?;
    decode_eseal(&outer)
}

/// Extract all X.509 certificates embedded in a DER-encoded PKCS#7 / CMS
/// `SignedData` bundle (`.p7b` / `.p7c`, RFC 5652 §5.1 / GM/T 0010), including
/// certs-only bundles with empty `signerInfos` (e.g. China Tax `taxca.p7b`).
pub fn decode_pkcs7_certificates(der: &[u8]) -> Vec<Vec<u8>> {
    let Some((outer, _)) = read_tlv(der) else {
        return Vec::new();
    };
    if outer.tag != SEQUENCE {
        return Vec::new();
    }
    let ci = children(outer.content);
    let sd_node = if ci.len() >= 2 && ci[0].tag == OID && ci[1].tag == 0xa0 {
        let Some(oid) = decode_oid_bytes(ci[0].content) else {
            return Vec::new();
        };
        if oid != "1.2.840.113549.1.7.2" && oid != "1.2.156.10197.6.1.4.2.2" {
            return Vec::new();
        }
        let Some((inner, _)) = read_tlv(ci[1].content) else {
            return Vec::new();
        };
        inner
    } else {
        // Some tools emit bare SignedData without outer ContentInfo.
        outer
    };
    if sd_node.tag != SEQUENCE {
        return Vec::new();
    }
    let fields = children(sd_node.content);
    // SignedData ::= SEQUENCE { version INTEGER, digestAlgorithms SET, encapContentInfo SEQUENCE, certificates [0] IMPLICIT ... }
    if fields.len() < 4 || fields[0].tag != INTEGER {
        return Vec::new();
    }
    let mut certs = Vec::new();
    for field in &fields[3..] {
        if field.tag == 0xa0 {
            for cert in children(field.content) {
                if cert.tag == SEQUENCE {
                    certs.push(cert.raw.to_vec());
                }
            }
            break;
        }
    }
    certs
}

/// Decode a GM/T 0010 (`1.2.156.10197.6.1.4.2.2`) or RFC 5652
/// (`1.2.840.113549.1.7.2`) CMS `SignedData` structure.
pub fn decode_cms_signed_data(der: &[u8]) -> Option<CmsSignedData> {
    let (outer, _) = read_tlv(der)?;
    if outer.tag != SEQUENCE {
        return None;
    }
    let ci = children(outer.content);
    if ci.len() < 2 || ci[0].tag != OID || ci[1].tag != 0xa0 {
        return None;
    }
    let content_type_oid = decode_oid_bytes(ci[0].content)?;
    if content_type_oid != "1.2.156.10197.6.1.4.2.2" && content_type_oid != "1.2.840.113549.1.7.2" {
        return None;
    }
    let (sd_seq, _) = read_tlv(ci[1].content)?;
    if sd_seq.tag != SEQUENCE {
        return None;
    }
    let sd = children(sd_seq.content);
    // SignedData ::= SEQUENCE {
    //   version INTEGER,
    //   digestAlgorithms SET OF AlgorithmIdentifier,
    //   encapContentInfo SEQUENCE,
    //   certificates [0] IMPLICIT CertificateSet OPTIONAL,
    //   crls [1] IMPLICIT OPTIONAL,
    //   signerInfos SET OF SignerInfo
    // }
    if sd.len() < 4 {
        return None;
    }
    let mut encap_content = None;
    if sd[2].tag == SEQUENCE {
        let eci = children(sd[2].content);
        if let Some(ec) = eci.get(1).filter(|t| t.tag == 0xa0) {
            if let Some((oct, _)) = read_tlv(ec.content) {
                if oct.tag == OCTET_STRING {
                    encap_content = Some(oct.content.to_vec());
                }
            }
        }
    }

    let mut certificates = Vec::new();
    let mut signer_infos_tlv = None;
    for field in &sd[3..] {
        if field.tag == 0xa0 {
            for cert in children(field.content) {
                if cert.tag == SEQUENCE {
                    certificates.push(cert.raw.to_vec());
                }
            }
        } else if field.tag == SET {
            signer_infos_tlv = Some(*field);
        }
    }

    let si_set = signer_infos_tlv?;
    let signer_infos: Vec<Tlv<'_>> = children(si_set.content)
        .into_iter()
        .filter(|t| t.tag == SEQUENCE)
        .collect();
    let signer_info_count = signer_infos.len();
    let first_si = signer_infos.first()?;
    let si = children(first_si.content);
    // SignerInfo ::= SEQUENCE {
    //   version INTEGER,
    //   sid SignerIdentifier,
    //   digestAlgorithm AlgorithmIdentifier,
    //   signedAttrs [0] IMPLICIT SignedAttributes OPTIONAL,
    //   signatureAlgorithm AlgorithmIdentifier,
    //   signature OCTET STRING,
    //   unsignedAttrs [1] OPTIONAL
    // }
    if si.len() < 5 {
        return None;
    }
    let signer_id = match si[1].tag {
        SEQUENCE => {
            let ias = children(si[1].content);
            if ias.len() >= 2 && ias[0].tag == SEQUENCE && ias[1].tag == INTEGER {
                let mut serial = ias[1].content;
                while serial.len() > 1 && serial[0] == 0 {
                    serial = &serial[1..];
                }
                Some(CmsSignerId::IssuerAndSerialNumber {
                    issuer_der: ias[0].raw.to_vec(),
                    serial_bytes: serial.to_vec(),
                })
            } else {
                None
            }
        }
        0x80 => Some(CmsSignerId::SubjectKeyIdentifier(si[1].content.to_vec())),
        _ => None,
    };
    let digest_alg_oid = oid_value(&si[2])?;
    let mut idx = 3usize;
    let mut signed_attrs_set_der = None;
    let mut message_digest = None;
    if si.get(idx).is_some_and(|t| t.tag == 0xa0) {
        let attrs_tlv = si[idx];
        // Re-encode outer tag 0xa0 -> 0x31 (SET) for signature verification per RFC 5652 §5.4.
        let mut reencoded = attrs_tlv.raw.to_vec();
        reencoded[0] = SET;
        signed_attrs_set_der = Some(reencoded);
        for attr in children(attrs_tlv.content) {
            if attr.tag == SEQUENCE {
                let a = children(attr.content);
                if a.len() >= 2
                    && a[0].tag == OID
                    && decode_oid_bytes(a[0].content).as_deref() == Some("1.2.840.113549.1.9.4")
                {
                    if let Some(val) = children(a[1].content)
                        .first()
                        .filter(|v| v.tag == OCTET_STRING)
                    {
                        message_digest = Some(val.content.to_vec());
                    }
                }
            }
        }
        idx += 1;
    }
    let sign_alg_oid = oid_value(si.get(idx)?)?;
    let sig_tlv = si.get(idx + 1)?;
    let signature = if sig_tlv.tag == OCTET_STRING {
        sig_tlv.content.to_vec()
    } else if sig_tlv.tag == BIT_STRING {
        bit_string_bytes(sig_tlv)?.to_vec()
    } else {
        return None;
    };

    Some(CmsSignedData {
        content_type_oid,
        certificates,
        signer_id,
        digest_alg_oid,
        sign_alg_oid,
        signed_attrs_set_der,
        message_digest,
        encap_content,
        signature,
        signer_info_count,
    })
}

// ---- SES picture navigation ------------------------------------------------

/// Decode the seal picture from a SES DER blob (a `Seal.esl` or `SignedValue.dat`).
pub fn extract_seal_picture(der: &[u8]) -> Option<SealPicture> {
    find_in(der)
}

/// Depth-first search for the `SES_ESealInfo` and its picture.
fn find_in(content: &[u8]) -> Option<SealPicture> {
    const MAX_DEPTH: usize = 64;
    const MAX_NODES: usize = 1_000_000;

    let mut stack = vec![(content, 0usize)];
    let mut visited = 0usize;
    while let Some((level, depth)) = stack.pop() {
        let mut rest = level;
        while let Some((tlv, next)) = read_tlv(rest) {
            visited += 1;
            if visited > MAX_NODES {
                return None;
            }
            if tlv.is_constructed() {
                if tlv.tag == SEQUENCE {
                    if let Some(pic) = picture_from_eseal_info(&tlv) {
                        return Some(pic);
                    }
                }
                if depth < MAX_DEPTH {
                    stack.push((tlv.content, depth + 1));
                }
            }
            if next.len() == rest.len() {
                break;
            }
            rest = next;
        }
    }
    None
}

/// If `node` is a `SES_ESealInfo` (a SEQUENCE led by a `SES_Header`), read its
/// `SES_ESPictureInfo`.
fn picture_from_eseal_info(node: &Tlv) -> Option<SealPicture> {
    let fields = children(node.content);
    if fields.len() < 4 {
        return None;
    }
    let header = &fields[0];
    if header.tag != SEQUENCE {
        return None;
    }
    let hfields = children(header.content);
    if hfields.len() < 3
        || !is_string(hfields[0].tag)
        || hfields[1].tag != INTEGER
        || !is_string(hfields[2].tag)
    {
        return None;
    }
    let pic = fields
        .get(3)
        .filter(|t| is_picture(t))
        .or_else(|| fields.iter().find(|t| is_picture(t)))?;
    read_picture(pic)
}

/// A `SES_ESPictureInfo`: SEQUENCE { IA5String type, OCTET STRING data, … }.
fn is_picture(node: &Tlv) -> bool {
    if node.tag != SEQUENCE {
        return false;
    }
    let c = children(node.content);
    c.len() >= 2 && is_string(c[0].tag) && c[1].tag == OCTET_STRING
}

fn read_picture(node: &Tlv) -> Option<SealPicture> {
    let c = children(node.content);
    let kind = std::str::from_utf8(c[0].content)
        .ok()?
        .trim()
        .to_ascii_lowercase();
    let data = c[1].content.to_vec();
    Some(SealPicture {
        kind,
        data,
        width: c.get(2).and_then(int_value),
        height: c.get(3).and_then(int_value),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut v = vec![tag];
        if content.len() < 128 {
            v.push(content.len() as u8);
        } else {
            v.push(0x82);
            v.push((content.len() >> 8) as u8);
            v.push(content.len() as u8);
        }
        v.extend_from_slice(content);
        v
    }
    fn seq(parts: &[Vec<u8>]) -> Vec<u8> {
        tlv(SEQUENCE, &parts.concat())
    }
    fn ia5(s: &str) -> Vec<u8> {
        tlv(IA5_STRING, s.as_bytes())
    }
    fn int(n: u8) -> Vec<u8> {
        tlv(INTEGER, &[n])
    }
    fn oct(d: &[u8]) -> Vec<u8> {
        tlv(OCTET_STRING, d)
    }

    fn eseal_info(pic_type: &str, data: &[u8]) -> Vec<u8> {
        let header = seq(&[ia5("ES"), int(4), ia5("VID")]);
        let property = seq(&[int(1)]);
        let picture = seq(&[ia5(pic_type), oct(data), int(30), int(20)]);
        seq(&[header, ia5("esid"), property, picture])
    }

    #[test]
    fn decodes_bare_eseal_info() {
        let der = eseal_info("png", b"PNGDATA");
        let p = extract_seal_picture(&der).expect("picture");
        assert_eq!(p.kind, "png");
        assert_eq!(p.data, b"PNGDATA");
        assert_eq!((p.width, p.height), (Some(30), Some(20)));
    }

    #[test]
    fn decodes_picture_nested_in_signature() {
        let eseal = seq(&[
            eseal_info("ofd", b"PK\x03\x04zip"),
            oct(b"c"),
            oct(b"a"),
            oct(b"s"),
        ]);
        let tbs = seq(&[int(1), eseal]);
        let signature = seq(&[tbs, oct(b"cert"), oct(b"alg"), oct(b"sig")]);
        let p = extract_seal_picture(&signature).expect("picture");
        assert_eq!(p.kind, "ofd");
        assert_eq!(p.data, b"PK\x03\x04zip");
    }

    #[test]
    fn ignores_unrelated_der() {
        let der = seq(&[int(1), oct(b"hello"), ia5("world")]);
        assert!(extract_seal_picture(&der).is_none());
    }

    #[test]
    fn rejects_picture_shape_with_an_incomplete_ses_header() {
        let incomplete_header = seq(&[ia5("ES")]);
        let picture = seq(&[ia5("png"), oct(b"PNGDATA"), int(30), int(20)]);
        let lookalike = seq(&[incomplete_header, ia5("esid"), seq(&[int(1)]), picture]);
        assert!(extract_seal_picture(&lookalike).is_none());
    }

    #[test]
    fn decodes_sm2_oid_and_rs_der() {
        let oid = decode_oid_bytes(&[0x2a, 0x81, 0x1c, 0xcf, 0x55, 0x01, 0x83, 0x75]).unwrap();
        assert_eq!(oid, "1.2.156.10197.1.501");

        let mut r = vec![0x00];
        r.extend_from_slice(&[0xab; 32]);
        let s = vec![0xcd; 32];
        let der = seq(&[tlv(INTEGER, &r), tlv(INTEGER, &s)]);
        let rs = decode_sm2_rs_64(&der).unwrap();
        assert_eq!(&rs[..32], &[0xab; 32]);
        assert_eq!(&rs[32..], &[0xcd; 32]);
    }
}
