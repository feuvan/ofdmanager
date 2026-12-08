//! Audit-ready Signature Verification Report generators (native vector PDF & JSON).

use std::collections::BTreeSet;
use std::io::Write;

use ofdmanager_core::model::SignatureType;
use ofdmanager_core::sign::{
    CryptoStatus, DigestStatus, SignatureFormat, SignatureReport, TrustStatus,
};
use pdf_writer::{Content, Filter, Name, Pdf, Rect, Ref, Str, TextStr};
use serde::Serialize;
use sha2::Digest as _;

use crate::font::{deflate, PreparedFont};
use crate::{PdfError, Result};

/// File-level metadata attached to a verification report.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerificationReportMeta {
    pub file_name: String,
    pub file_size: u64,
    pub sha256: String,
    pub sm3: String,
    pub generated_at: String,
    pub tool_version: String,
    pub page_count: usize,
}

impl VerificationReportMeta {
    pub fn from_bytes(
        file_name: impl Into<String>,
        ofd_bytes: &[u8],
        page_count: usize,
        generated_at: impl Into<String>,
        tool_version: impl Into<String>,
    ) -> Self {
        let sha256 = hex_lower(&sha2::Sha256::digest(ofd_bytes));
        let sm3 = hex_lower(&sm3::Sm3::digest(ofd_bytes));
        Self {
            file_name: file_name.into(),
            file_size: ofd_bytes.len() as u64,
            sha256,
            sm3,
            generated_at: generated_at.into(),
            tool_version: tool_version.into(),
            page_count,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JsonReportPayload<'a> {
    meta: &'a VerificationReportMeta,
    disclaimer: &'static str,
    signatures: Vec<JsonSignature<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JsonSignature<'a> {
    id: &'a str,
    signature_type: &'static str,
    format: &'static str,
    signature_xml_path: &'a str,
    provider: Option<&'a str>,
    signature_method: Option<&'a str>,
    signature_date_time: Option<&'a str>,
    integrity_ok: bool,
    data_hash_ok: Option<bool>,
    crypto_status: String,
    seal_crypto_status: Option<String>,
    trust_status: String,
    signer_subject_cn: Option<&'a str>,
    signer_subject_org: Option<&'a str>,
    signer_issuer_cn: Option<&'a str>,
    signer_serial: Option<&'a str>,
    signer_not_before: Option<&'a str>,
    signer_not_after: Option<&'a str>,
    seal_name: Option<&'a str>,
    seal_cert_authorized: Option<bool>,
    validity_warnings: &'a [String],
    uncovered_files: &'a [String],
    protected_file_count: usize,
}

const DISCLAIMER_ZH: &str = "声明：本报告基于本地文件摘要与密码学数学验签结果生成。未配置可信 CA 根证书时，不代表对签发机构权威性或电子发票官方真伪的法律背书；归档与报销请保留原始 OFD 文件。";

/// Write a structured JSON verification report into `writer`.
pub fn export_verification_report_json<W: Write>(
    meta: &VerificationReportMeta,
    reports: &[SignatureReport],
    writer: &mut W,
) -> Result<()> {
    let payload = JsonReportPayload {
        meta,
        disclaimer: DISCLAIMER_ZH,
        signatures: reports
            .iter()
            .map(|r| JsonSignature {
                id: &r.id,
                signature_type: match r.sig_type {
                    SignatureType::Seal => "seal",
                    SignatureType::Sign => "sign",
                },
                format: format_label(r.format),
                signature_xml_path: &r.signature_xml_path,
                provider: r.provider.as_deref(),
                signature_method: r.signature_method.as_deref(),
                signature_date_time: r.signature_date_time.as_deref(),
                integrity_ok: r.integrity_ok(),
                data_hash_ok: r.data_hash_ok,
                crypto_status: crypto_status_text(&r.crypto_status),
                seal_crypto_status: r.seal_crypto_status.as_ref().map(crypto_status_text),
                trust_status: trust_status_text(&r.trust_status),
                signer_subject_cn: r.signer_cert.as_ref().and_then(|c| c.subject_cn.as_deref()),
                signer_subject_org: r
                    .signer_cert
                    .as_ref()
                    .and_then(|c| c.subject_org.as_deref()),
                signer_issuer_cn: r.signer_cert.as_ref().and_then(|c| c.issuer_cn.as_deref()),
                signer_serial: r.signer_cert.as_ref().map(|c| c.serial_hex.as_str()),
                signer_not_before: r.signer_cert.as_ref().map(|c| c.not_before.as_str()),
                signer_not_after: r.signer_cert.as_ref().map(|c| c.not_after.as_str()),
                seal_name: r.seal_info.as_ref().and_then(|s| s.name.as_deref()),
                seal_cert_authorized: r.seal_cert_authorized,
                validity_warnings: &r.validity_warnings,
                uncovered_files: &r.uncovered_files,
                protected_file_count: r.references.len(),
            })
            .collect(),
    };
    let json = serde_json::to_vec_pretty(&payload)
        .map_err(|e| PdfError::InvalidOption(format!("JSON serialization failed: {e}")))?;
    writer.write_all(&json)?;
    writer.flush()?;
    Ok(())
}

struct ReportLine {
    text: String,
    size_pt: f32,
    space_before: f32,
    gray: f32,
}

/// Generate a crisp, multi-page A4 native vector PDF verification report.
pub fn export_verification_report_pdf<W: Write>(
    meta: &VerificationReportMeta,
    reports: &[SignatureReport],
    font_bytes: &[u8],
    writer: &mut W,
) -> Result<u64> {
    let lines = build_report_lines(meta, reports);

    let mut chars: BTreeSet<char> = BTreeSet::new();
    for l in &lines {
        for ch in l.text.chars() {
            chars.insert(ch);
        }
    }
    let pf = PreparedFont::build(font_bytes, chars)?;

    // Layout onto A4 pages (595.28 x 841.89 pt), 48pt margins.
    const PAGE_W: f32 = 595.28;
    const PAGE_H: f32 = 841.89;
    const MARGIN_X: f32 = 48.0;
    const MARGIN_TOP: f32 = 54.0;
    const MARGIN_BOTTOM: f32 = 54.0;
    const MAX_W: f32 = PAGE_W - MARGIN_X * 2.0;

    let mut pages: Vec<Vec<(f32, f32, f32, String)>> = vec![Vec::new()];
    let mut cursor_y = PAGE_H - MARGIN_TOP;

    for rl in lines {
        let wrapped = wrap_text(&pf, &rl.text, rl.size_pt, MAX_W);
        let leading = rl.size_pt * 1.48;
        cursor_y -= rl.space_before;
        for segment in wrapped {
            if cursor_y - leading < MARGIN_BOTTOM {
                pages.push(Vec::new());
                cursor_y = PAGE_H - MARGIN_TOP;
            }
            cursor_y -= leading;
            pages
                .last_mut()
                .unwrap()
                .push((cursor_y, rl.size_pt, rl.gray, segment));
        }
    }

    let mut alloc = 1i32;
    let mut next_ref = || {
        let r = Ref::new(alloc);
        alloc += 1;
        r
    };
    let catalog_id = next_ref();
    let page_tree_id = next_ref();
    let info_id = next_ref();

    let mut pdf = Pdf::new();
    let font_ref = pf.write_to_pdf(&mut pdf, &mut next_ref)?;
    let mut page_refs = Vec::with_capacity(pages.len());

    for items in &pages {
        let content_id = next_ref();
        let page_id = next_ref();
        page_refs.push(page_id);

        let mut content = Content::new();
        for (y, size_pt, gray, text) in items {
            let (encoded, _) = pf.encode_text(text);
            if encoded.is_empty() {
                continue;
            }
            content.set_fill_gray(*gray);
            content.begin_text();
            content.set_font(Name(b"F0"), *size_pt);
            content.next_line(MARGIN_X, *y);
            content.show(Str(&encoded));
            content.end_text();
        }
        let compressed = deflate(&content.finish())?;
        pdf.stream(content_id, &compressed)
            .filter(Filter::FlateDecode);

        let mut p = pdf.page(page_id);
        p.parent(page_tree_id);
        p.media_box(Rect::new(0.0, 0.0, PAGE_W, PAGE_H));
        p.contents(content_id);
        p.resources().fonts().pair(Name(b"F0"), font_ref);
    }

    pdf.pages(page_tree_id)
        .kids(page_refs.iter().copied())
        .count(page_refs.len() as i32);
    pdf.catalog(catalog_id).pages(page_tree_id);
    {
        let mut info = pdf.document_info(info_id);
        info.title(TextStr("OFD 签名验证报告"));
        info.creator(TextStr("OFD Manager"));
        info.producer(TextStr("OFD Manager / ofd-pdf"));
    }

    let bytes = pdf.finish();
    let len = bytes.len() as u64;
    writer.write_all(&bytes)?;
    writer.flush()?;
    Ok(len)
}

fn build_report_lines(
    meta: &VerificationReportMeta,
    reports: &[SignatureReport],
) -> Vec<ReportLine> {
    let mut out = Vec::new();
    let push =
        |out: &mut Vec<ReportLine>, text: String, size_pt: f32, space_before: f32, gray: f32| {
            out.push(ReportLine {
                text,
                size_pt,
                space_before,
                gray,
            });
        };

    push(
        &mut out,
        "OFD 数字签名与电子签章验证报告".into(),
        18.0,
        0.0,
        0.08,
    );
    push(
        &mut out,
        format!(
            "生成时间：{}    工具版本：{}",
            meta.generated_at, meta.tool_version
        ),
        9.0,
        4.0,
        0.4,
    );
    push(&mut out, "─".repeat(52), 9.0, 6.0, 0.7);

    push(&mut out, "一、文档信息".into(), 12.5, 8.0, 0.1);
    push(
        &mut out,
        format!("文件名：{}", meta.file_name),
        10.0,
        2.0,
        0.15,
    );
    push(
        &mut out,
        format!(
            "文件大小：{} 字节    总页数：{} 页    签名数量：{} 个",
            meta.file_size,
            meta.page_count,
            reports.len()
        ),
        10.0,
        0.0,
        0.15,
    );
    push(&mut out, format!("SM3 指纹：{}", meta.sm3), 8.5, 2.0, 0.25);
    push(
        &mut out,
        format!("SHA-256 指纹：{}", meta.sha256),
        8.5,
        0.0,
        0.25,
    );

    push(&mut out, "二、签名与签章明细".into(), 12.5, 12.0, 0.1);
    if reports.is_empty() {
        push(
            &mut out,
            "文档中未检测到任何数字签名或电子签章。".into(),
            10.0,
            4.0,
            0.3,
        );
    }

    for (idx, r) in reports.iter().enumerate() {
        let kind = match r.sig_type {
            SignatureType::Seal => "电子签章 (Seal)",
            SignatureType::Sign => "数字签名 (Sign)",
        };
        push(
            &mut out,
            format!(
                "签名 #{}  [ID: {}]  类型：{}  格式：{}",
                idx + 1,
                r.id,
                kind,
                format_label(r.format)
            ),
            11.0,
            10.0,
            0.08,
        );
        push(
            &mut out,
            format!(
                "  受保护文件摘要完整性：{}（共 {} 个文件）",
                if r.integrity_ok() {
                    "通过"
                } else {
                    "异常 / 已被修改"
                },
                r.references.len()
            ),
            9.5,
            2.0,
            0.15,
        );
        push(
            &mut out,
            format!(
                "  Signature.xml 摘要绑定：{}",
                match r.data_hash_ok {
                    Some(true) => "一致",
                    Some(false) => "不一致（Signature.xml 已被修改）",
                    None => "未核验",
                }
            ),
            9.5,
            0.0,
            0.15,
        );
        push(
            &mut out,
            format!("  密码学数学验签：{}", crypto_status_text(&r.crypto_status)),
            9.5,
            0.0,
            0.15,
        );
        if let Some(ref sc) = r.seal_crypto_status {
            push(
                &mut out,
                format!("  电子印章制作者签名：{}", crypto_status_text(sc)),
                9.5,
                0.0,
                0.15,
            );
        }
        push(
            &mut out,
            format!("  证书信任链状态：{}", trust_status_text(&r.trust_status)),
            9.5,
            0.0,
            0.15,
        );
        if let Some(ref prov) = r.provider {
            push(&mut out, format!("  签章组件：{prov}"), 9.5, 0.0, 0.25);
        }
        if let Some(ref ts) = r.signature_date_time {
            push(&mut out, format!("  签名时间：{ts}"), 9.5, 0.0, 0.25);
        }
        if let Some(ref seal) = r.seal_info {
            if let Some(ref name) = seal.name {
                push(&mut out, format!("  印章名称：{name}"), 9.5, 0.0, 0.25);
            }
            if let (Some(s), Some(e)) = (&seal.valid_start, &seal.valid_end) {
                push(&mut out, format!("  印章有效期：{s} ~ {e}"), 9.0, 0.0, 0.25);
            }
        }
        if let Some(ref cert) = r.signer_cert {
            push(
                &mut out,
                format!(
                    "  签名者证书 CN：{}    机构：{}",
                    cert.subject_cn.as_deref().unwrap_or("-"),
                    cert.subject_org.as_deref().unwrap_or("-")
                ),
                9.0,
                2.0,
                0.2,
            );
            push(
                &mut out,
                format!(
                    "  签发机构 CN：{}    公钥算法：{}",
                    cert.issuer_cn.as_deref().unwrap_or("-"),
                    cert.public_key_alg
                ),
                9.0,
                0.0,
                0.2,
            );
            push(
                &mut out,
                format!("  证书有效期：{} ~ {}", cert.not_before, cert.not_after),
                9.0,
                0.0,
                0.2,
            );
            push(
                &mut out,
                format!("  证书序列号：{}", cert.serial_hex),
                8.5,
                0.0,
                0.3,
            );
        }
        if !r.references.is_empty() {
            push(&mut out, "  受保护文件清单：".into(), 9.0, 3.0, 0.2);
            for rf in &r.references {
                let st = match rf.status {
                    DigestStatus::Ok => "通过",
                    DigestStatus::Mismatch => "摘要不匹配",
                    DigestStatus::FileMissing => "文件缺失",
                    DigestStatus::ResourceLimit => "超出资源上限",
                    DigestStatus::ReadError => "读取失败",
                    DigestStatus::UnsupportedMethod => "不支持算法",
                    DigestStatus::BadCheckValue => "摘要格式无效",
                };
                push(
                    &mut out,
                    format!("    - [{}] {} ({})", st, rf.file_ref, rf.method),
                    8.5,
                    0.0,
                    0.3,
                );
            }
        }
    }

    push(&mut out, "─".repeat(52), 9.0, 12.0, 0.7);
    push(&mut out, DISCLAIMER_ZH.into(), 8.5, 4.0, 0.35);

    out
}

fn wrap_text(pf: &PreparedFont, text: &str, size_pt: f32, max_w: f32) -> Vec<String> {
    if pf.measure_width_pt(text, size_pt) <= max_w {
        return vec![text.to_string()];
    }
    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut cur_w = 0.0_f32;
    for ch in text.chars() {
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        let cw = pf.measure_width_pt(s, size_pt);
        if !cur.is_empty() && cur_w + cw > max_w {
            lines.push(std::mem::take(&mut cur));
            cur_w = 0.0;
        }
        cur.push(ch);
        cur_w += cw;
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

fn format_label(f: SignatureFormat) -> &'static str {
    match f {
        SignatureFormat::SesV4 => "GB/T 38540 SES v4",
        SignatureFormat::SesV1 => "GM/T 0031 SES v1",
        SignatureFormat::CmsSignedData => "GM/T 0010 / CMS SignedData",
        SignatureFormat::Unknown => "未知格式",
    }
}

fn crypto_status_text(s: &CryptoStatus) -> String {
    match s {
        CryptoStatus::Verified => "SM2 数学验签通过".into(),
        CryptoStatus::DataHashMismatch => "失败：Signature.xml 摘要与签章记录不匹配".into(),
        CryptoStatus::SignatureInvalid => "失败：密码学签名校验未通过".into(),
        CryptoStatus::UnsupportedAlgorithm(alg) => format!("未核验：暂不支持算法 {alg}"),
        CryptoStatus::MissingSignedValue => "未找到 SignedValue 签名数据".into(),
        CryptoStatus::MalformedSignedValue(msg) => format!("签名数据结构无法解析：{msg}"),
    }
}

fn trust_status_text(s: &TrustStatus) -> String {
    match s {
        TrustStatus::TrustedByAnchor => "已通过指定可信 CA 根证书验证".into(),
        TrustStatus::CertRevoked(msg) => format!("证书已被吊销：{msg}"),
        TrustStatus::UntrustedNoAnchor => {
            "未核验 CA 信任链（未提供根证书，仅完成本地数学验签）".into()
        }
        TrustStatus::CertInvalid(msg) => format!("证书解析失败：{msg}"),
        TrustStatus::NoCertificate => "未提供签名者证书".into(),
    }
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
