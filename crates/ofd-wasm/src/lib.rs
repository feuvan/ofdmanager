//! WebAssembly (`wasm-bindgen`) bindings for `ofd-core` and `ofd-pdf`.
//!
//! Runs 100% client-side in the browser with zero server uploads:
//! - OFD parsing, multi-document / historical version switching, outline & attachments
//! - High-DPI RGBA page rasterization (direct `ImageData` buffer)
//! - Native reading-order text extraction & cross-page full-text search
//! - 4-layer SM2 / RSA / SES / CMS / CRL signature verification with compiled-in
//!   national root CAs + CWCA/AISINO SM2 sub-CAs (plus optional user CA/CRL bytes)
//! - Streaming searchable PDF export & PDF/JSON verification audit reports

use std::io::Cursor;
use std::sync::Arc;

use ofdmanager_core::{
    fonts::FontResolutionKind,
    geom::Rect,
    model::{Document, OutlineItem, SignatureType},
    render::{DocumentRenderer, RenderOptions},
    sign::{
        builtin_app_ca_anchors, builtin_root_anchors, parse_crls_pem_or_der,
        parse_trust_anchors_pem_or_der, verify_with_options, CryptoStatus, DigestStatus,
        SignatureFormat, SignatureReport, TrustStatus, VerifyOptions,
    },
    text::{
        extract_document_text_with, extract_page_text_with, search_extracted_pages, PageText,
        SearchOptions, TextExtractOptions,
    },
};
use ofdmanager_pdf::{
    export_pdf as export_streaming_pdf, export_verification_report_json,
    export_verification_report_pdf, PdfExportOptions, VerificationReportMeta,
};
use serde::Serialize;
use wasm_bindgen::prelude::*;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PageSummaryDto {
    index: usize,
    width_mm: f32,
    height_mm: f32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OutlineNodeDto {
    title: String,
    page_index: Option<usize>,
    expanded: bool,
    children: Vec<OutlineNodeDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FontInfoDto {
    id: u64,
    declared_family: String,
    status: String,
    resolved_family: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AttachmentDto {
    id: String,
    name: String,
    format: Option<String>,
    size_bytes: usize,
    usage: String,
    file_loc: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DocVersionDto {
    id: String,
    name: Option<String>,
    current: bool,
    creation_date: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DocSummaryDto {
    version: Option<String>,
    doc_type: Option<String>,
    doc_count: usize,
    doc_index: usize,
    active_version_id: Option<String>,
    versions: Vec<DocVersionDto>,
    title: Option<String>,
    author: Option<String>,
    creator: Option<String>,
    creation_date: Option<String>,
    mod_date: Option<String>,
    pages: Vec<PageSummaryDto>,
    outline: Vec<OutlineNodeDto>,
    fonts: Vec<FontInfoDto>,
    needs_fallback_fonts: bool,
    attachments: Vec<AttachmentDto>,
    custom_datas: Vec<(String, String)>,
    custom_tags: Vec<String>,
    signature_count: usize,
    seal_count: usize,
    warnings: Vec<String>,
    builtin_anchor_count: usize,
    custom_anchor_count: usize,
    custom_crl_count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RectDto {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TextLineDto {
    text: String,
    bbox: RectDto,
    vertical: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PageTextDto {
    page_index: usize,
    width_mm: f32,
    height_mm: f32,
    full_text: String,
    lines: Vec<TextLineDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchHitDto {
    page_index: usize,
    snippet: String,
    rects: Vec<RectDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CertInfoDto {
    subject_cn: Option<String>,
    subject_org: Option<String>,
    issuer_cn: Option<String>,
    issuer_org: Option<String>,
    serial_hex: String,
    not_before: String,
    not_after: String,
    public_key_alg: String,
    sha256_fingerprint: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CertChainNodeDto {
    cert: CertInfoDto,
    is_trust_anchor: bool,
    issuer_verified: bool,
    revoked_reason: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RefReportDto {
    file_ref: String,
    method: String,
    status: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SignatureReportDto {
    id: String,
    signature_type: &'static str,
    format: &'static str,
    provider: Option<String>,
    signature_method: Option<String>,
    signature_date_time: Option<String>,
    integrity_ok: bool,
    data_hash_ok: Option<bool>,
    crypto_status: &'static str,
    crypto_detail: Option<String>,
    seal_crypto_status: Option<&'static str>,
    trust_status: &'static str,
    trust_detail: Option<String>,
    seal_cert_authorized: Option<bool>,
    validity_warnings: Vec<String>,
    uncovered_files: Vec<String>,
    signer_cert: Option<CertInfoDto>,
    cert_chain: Vec<CertChainNodeDto>,
    seal_name: Option<String>,
    references: Vec<RefReportDto>,
}

/// Rasterized page RGBA pixels returned directly to JS `ImageData`.
#[wasm_bindgen]
pub struct RenderedPage {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

#[wasm_bindgen]
impl RenderedPage {
    #[wasm_bindgen(getter)]
    pub fn width(&self) -> u32 {
        self.width
    }

    #[wasm_bindgen(getter)]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Take owned RGBA bytes (`width * height * 4`).
    pub fn take_rgba(self) -> Vec<u8> {
        self.rgba
    }
}

/// Interactive in-browser OFD session holding document bytes, injected fallback
/// fonts, and session-scoped custom CA / CRL material.
#[wasm_bindgen]
pub struct OfdWebSession {
    bytes: Vec<u8>,
    pkg_version: Option<String>,
    pkg_doc_type: Option<String>,
    documents: Vec<Arc<Document>>,
    doc_index: usize,
    active_version_id: Option<String>,
    document: Arc<Document>,
    fallback_fonts: Vec<Arc<Vec<u8>>>,
    custom_anchors: Vec<Vec<u8>>,
    custom_crls: Vec<Vec<u8>>,
    renderer: DocumentRenderer,
    extracted_pages: Option<Vec<PageText>>,
}

fn err_js(msg: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&msg.to_string())
}

fn build_renderer(doc: Arc<Document>, fallback_fonts: &[Arc<Vec<u8>>]) -> DocumentRenderer {
    DocumentRenderer::new(
        doc,
        RenderOptions {
            fallback_fonts: fallback_fonts.to_vec(),
            ..Default::default()
        },
    )
}

fn map_outline(items: &[OutlineItem]) -> Vec<OutlineNodeDto> {
    items
        .iter()
        .map(|item| OutlineNodeDto {
            title: item.title.clone(),
            page_index: item.page_index,
            expanded: item.expanded,
            children: map_outline(&item.children),
        })
        .collect()
}

fn crypto_status_str(s: &CryptoStatus) -> (&'static str, Option<String>) {
    match s {
        CryptoStatus::Verified => ("verified", None),
        CryptoStatus::DataHashMismatch => ("dataHashMismatch", None),
        CryptoStatus::SignatureInvalid => ("signatureInvalid", None),
        CryptoStatus::UnsupportedAlgorithm(a) => ("unsupportedAlgorithm", Some(a.clone())),
        CryptoStatus::MissingSignedValue => ("missingSignedValue", None),
        CryptoStatus::MalformedSignedValue(e) => ("malformedSignedValue", Some(e.clone())),
    }
}

fn map_signature_report(r: SignatureReport) -> SignatureReportDto {
    let integrity_ok = r.integrity_ok();
    let (crypto_status, crypto_detail) = crypto_status_str(&r.crypto_status);
    let seal_crypto_status = r
        .seal_crypto_status
        .as_ref()
        .map(|s| crypto_status_str(s).0);
    let (trust_status, trust_detail) = match &r.trust_status {
        TrustStatus::TrustedByAnchor => ("trusted", None),
        TrustStatus::CertRevoked(msg) => ("certRevoked", Some(msg.clone())),
        TrustStatus::UntrustedNoAnchor => ("untrustedNoAnchor", None),
        TrustStatus::CertInvalid(e) => ("certInvalid", Some(e.clone())),
        TrustStatus::NoCertificate => ("noCertificate", None),
    };
    SignatureReportDto {
        id: r.id,
        signature_type: match r.sig_type {
            SignatureType::Seal => "seal",
            SignatureType::Sign => "sign",
        },
        format: match r.format {
            SignatureFormat::SesV4 => "sesV4",
            SignatureFormat::SesV1 => "sesV1",
            SignatureFormat::CmsSignedData => "cms",
            SignatureFormat::Unknown => "unknown",
        },
        provider: r.provider,
        signature_method: r.signature_method,
        signature_date_time: r.signature_date_time,
        integrity_ok,
        data_hash_ok: r.data_hash_ok,
        crypto_status,
        crypto_detail,
        seal_crypto_status,
        trust_status,
        trust_detail,
        seal_cert_authorized: r.seal_cert_authorized,
        validity_warnings: r.validity_warnings,
        uncovered_files: r.uncovered_files,
        signer_cert: r.signer_cert.map(|c| CertInfoDto {
            subject_cn: c.subject_cn,
            subject_org: c.subject_org,
            issuer_cn: c.issuer_cn,
            issuer_org: c.issuer_org,
            serial_hex: c.serial_hex,
            not_before: c.not_before,
            not_after: c.not_after,
            public_key_alg: c.public_key_alg,
            sha256_fingerprint: c.sha256_fingerprint,
        }),
        cert_chain: r
            .cert_chain
            .into_iter()
            .map(|n| CertChainNodeDto {
                cert: CertInfoDto {
                    subject_cn: n.cert.subject_cn,
                    subject_org: n.cert.subject_org,
                    issuer_cn: n.cert.issuer_cn,
                    issuer_org: n.cert.issuer_org,
                    serial_hex: n.cert.serial_hex,
                    not_before: n.cert.not_before,
                    not_after: n.cert.not_after,
                    public_key_alg: n.cert.public_key_alg,
                    sha256_fingerprint: n.cert.sha256_fingerprint,
                },
                is_trust_anchor: n.is_trust_anchor,
                issuer_verified: n.issuer_verified,
                revoked_reason: n.revoked_reason,
            })
            .collect(),
        seal_name: r.seal_info.and_then(|s| s.name),
        references: r
            .references
            .into_iter()
            .map(|rf| RefReportDto {
                file_ref: rf.file_ref,
                method: rf.method,
                status: match rf.status {
                    DigestStatus::Ok => "ok",
                    DigestStatus::Mismatch => "mismatch",
                    DigestStatus::FileMissing => "fileMissing",
                    DigestStatus::ResourceLimit => "resourceLimit",
                    DigestStatus::ReadError => "readError",
                    DigestStatus::UnsupportedMethod => "unsupportedMethod",
                    DigestStatus::BadCheckValue => "badCheckValue",
                },
            })
            .collect(),
    }
}

impl OfdWebSession {
    fn open_internal(ofd_bytes: Vec<u8>) -> Result<Self, String> {
        let package =
            ofdmanager_core::open(ofd_bytes.clone()).map_err(|e| format!("无法解析 OFD：{e}"))?;
        let pkg_version = package.version;
        let pkg_doc_type = package.doc_type;
        let documents: Vec<Arc<Document>> = package.documents.into_iter().map(Arc::new).collect();
        let document = documents
            .first()
            .cloned()
            .ok_or_else(|| "OFD 文件中不包含任何文档".to_string())?;
        let active_version_id = document
            .versions
            .iter()
            .find(|v| v.current)
            .map(|v| v.id.clone());
        let renderer = build_renderer(document.clone(), &[]);
        Ok(Self {
            bytes: ofd_bytes,
            pkg_version,
            pkg_doc_type,
            documents,
            doc_index: 0,
            active_version_id,
            document,
            fallback_fonts: Vec::new(),
            custom_anchors: Vec::new(),
            custom_crls: Vec::new(),
            renderer,
            extracted_pages: None,
        })
    }

    fn effective_trust_anchors(&self) -> Vec<Vec<u8>> {
        let mut anchors: Vec<Vec<u8>> = builtin_root_anchors()
            .into_iter()
            .chain(builtin_app_ca_anchors())
            .map(|b| b.der)
            .collect();
        anchors.extend(self.custom_anchors.iter().cloned());
        anchors
    }

    fn verify_reports(&self) -> Result<Vec<SignatureReport>, String> {
        verify_with_options(
            self.bytes.clone(),
            &self.document.signatures,
            VerifyOptions {
                trust_anchors: self.effective_trust_anchors(),
                crls: self.custom_crls.clone(),
                ..Default::default()
            },
        )
        .map_err(|e| format!("签名校验失败：{e}"))
    }

    fn build_summary(&mut self) -> DocSummaryDto {
        let default_box = self
            .document
            .page_area
            .render_box()
            .unwrap_or_else(|| Rect::new(0.0, 0.0, 210.0, 297.0));
        let pages: Vec<PageSummaryDto> = self
            .document
            .pages
            .iter()
            .enumerate()
            .map(|(index, p)| {
                let area = p
                    .area
                    .as_ref()
                    .and_then(|a| a.render_box())
                    .unwrap_or(default_box);
                PageSummaryDto {
                    index,
                    width_mm: area.w,
                    height_mm: area.h,
                }
            })
            .collect();
        let font_infos = self.renderer.inspect_fonts();
        let needs_fallback_fonts = font_infos
            .iter()
            .any(|f| !matches!(f.kind, FontResolutionKind::Embedded));
        let fonts: Vec<FontInfoDto> = font_infos
            .into_iter()
            .map(|f| {
                let (status, resolved_family) = match f.kind {
                    FontResolutionKind::Embedded => ("embedded".to_string(), None),
                    FontResolutionKind::ExactDeclared => ("exact".to_string(), None),
                    FontResolutionKind::Substituted { resolved_family } => {
                        ("substituted".to_string(), Some(resolved_family))
                    }
                    FontResolutionKind::Missing => ("missing".to_string(), None),
                };
                FontInfoDto {
                    id: f.font_id,
                    declared_family: f.declared_family,
                    status,
                    resolved_family,
                }
            })
            .collect();
        let versions = self
            .documents
            .get(self.doc_index)
            .map(|d| {
                d.versions
                    .iter()
                    .map(|v| DocVersionDto {
                        id: v.id.clone(),
                        name: v.name.clone(),
                        current: v.current,
                        creation_date: v.creation_date.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let builtin_anchor_count = builtin_root_anchors().len() + builtin_app_ca_anchors().len();
        DocSummaryDto {
            version: self.pkg_version.clone(),
            doc_type: self.pkg_doc_type.clone(),
            doc_count: self.documents.len(),
            doc_index: self.doc_index,
            active_version_id: self.active_version_id.clone(),
            versions,
            title: self.document.metadata.title.clone(),
            author: self.document.metadata.author.clone(),
            creator: self.document.metadata.creator.clone(),
            creation_date: self.document.metadata.creation_date.clone(),
            mod_date: self.document.metadata.mod_date.clone(),
            pages,
            outline: map_outline(&self.document.outline),
            fonts,
            needs_fallback_fonts,
            attachments: self
                .document
                .attachments
                .iter()
                .map(|a| AttachmentDto {
                    id: a.id.clone(),
                    name: a.name.clone(),
                    format: a.format.clone(),
                    size_bytes: a.data.len(),
                    usage: a.usage.clone(),
                    file_loc: a.file_loc.clone(),
                })
                .collect(),
            custom_datas: self.document.metadata.custom_datas.clone(),
            custom_tags: self
                .document
                .custom_tags
                .iter()
                .map(|t| t.namespace.clone())
                .collect(),
            signature_count: self.document.signatures.len(),
            seal_count: self.document.seals.len(),
            warnings: self.document.warnings.clone(),
            builtin_anchor_count,
            custom_anchor_count: self.custom_anchors.len(),
            custom_crl_count: self.custom_crls.len(),
        }
    }
}

#[wasm_bindgen]
impl OfdWebSession {
    /// Open an OFD document from raw file bytes.
    #[wasm_bindgen(constructor)]
    pub fn new(ofd_bytes: &[u8]) -> Result<OfdWebSession, JsValue> {
        Self::open_internal(ofd_bytes.to_vec()).map_err(err_js)
    }

    /// Inject a fallback TTF/OTF font (e.g. lazy-fetched SIL OFL Noto Serif/Sans SC).
    pub fn add_fallback_font(&mut self, font_bytes: &[u8]) {
        if font_bytes.is_empty() {
            return;
        }
        self.fallback_fonts.push(Arc::new(font_bytes.to_vec()));
        self.renderer = build_renderer(self.document.clone(), &self.fallback_fonts);
        self.extracted_pages = None;
    }

    /// Import custom CA trust anchors (`.cer` / `.pem` / `.der` / `.p7b`) for this session.
    pub fn add_trust_anchors(&mut self, cert_bytes: &[u8]) -> usize {
        let parsed = parse_trust_anchors_pem_or_der(cert_bytes);
        let added = parsed.len();
        self.custom_anchors.extend(parsed);
        added
    }

    /// Import X.509 CRL files (`.crl`) for revocation checking in this session.
    pub fn add_crls(&mut self, crl_bytes: &[u8]) -> usize {
        let parsed = parse_crls_pem_or_der(crl_bytes);
        let added = parsed.len();
        self.custom_crls.extend(parsed);
        added
    }

    /// Switch active DocBody index or historical Version ID, returning updated summary JSON.
    pub fn select_view(
        &mut self,
        doc_index: usize,
        version_id: Option<String>,
    ) -> Result<String, JsValue> {
        let next_doc = if let Some(ref vid) = version_id {
            Arc::new(
                ofdmanager_core::open_version(self.bytes.clone(), doc_index, vid)
                    .map_err(|e| err_js(format!("无法切换历史版本 {vid}：{e}")))?,
            )
        } else {
            self.documents
                .get(doc_index)
                .cloned()
                .ok_or_else(|| err_js(format!("文档索引 {doc_index} 超出范围")))?
        };
        self.doc_index = doc_index;
        self.active_version_id = version_id.or_else(|| {
            next_doc
                .versions
                .iter()
                .find(|v| v.current)
                .map(|v| v.id.clone())
        });
        self.document = next_doc;
        self.renderer = build_renderer(self.document.clone(), &self.fallback_fonts);
        self.extracted_pages = None;
        self.summary_json()
    }

    /// Return JSON metadata summary for the active document.
    pub fn summary_json(&mut self) -> Result<String, JsValue> {
        let dto = self.build_summary();
        serde_json::to_string(&dto).map_err(err_js)
    }

    /// Render a single page at `dpi` into straight RGBA bytes.
    pub fn render_page_rgba(
        &mut self,
        page_index: usize,
        dpi: f32,
    ) -> Result<RenderedPage, JsValue> {
        let clamped_dpi = dpi.clamp(48.0, 360.0);
        let bmp = self
            .renderer
            .render_page(page_index, clamped_dpi)
            .map_err(|e| err_js(format!("渲染第 {} 页失败：{e}", page_index + 1)))?;
        Ok(RenderedPage {
            width: bmp.width,
            height: bmp.height,
            rgba: bmp.rgba,
        })
    }

    /// Extract reading-order text and line boxes (mm) for one page.
    pub fn page_text_json(&mut self, page_index: usize) -> Result<String, JsValue> {
        let pt = extract_page_text_with(
            &self.document,
            page_index,
            &TextExtractOptions {
                fallback_fonts: self.fallback_fonts.clone(),
                ..Default::default()
            },
        )
        .map_err(|e| err_js(format!("提取第 {} 页文本失败：{e}", page_index + 1)))?;
        let dto = PageTextDto {
            page_index: pt.page_index,
            width_mm: pt.width_mm,
            height_mm: pt.height_mm,
            full_text: pt.full_text,
            lines: pt
                .lines
                .into_iter()
                .map(|l| TextLineDto {
                    text: l.text,
                    bbox: RectDto {
                        x: l.bbox.x,
                        y: l.bbox.y,
                        w: l.bbox.w,
                        h: l.bbox.h,
                    },
                    vertical: l.vertical,
                })
                .collect(),
        };
        serde_json::to_string(&dto).map_err(err_js)
    }

    /// Search all pages of the active document and return hit rectangles in mm.
    pub fn search_json(&mut self, query: &str, case_sensitive: bool) -> Result<String, JsValue> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok("[]".to_string());
        }
        if self.extracted_pages.is_none() {
            let pages = extract_document_text_with(
                &self.document,
                &TextExtractOptions {
                    fallback_fonts: self.fallback_fonts.clone(),
                    ..Default::default()
                },
            )
            .map_err(|e| err_js(format!("全文提取失败：{e}")))?;
            self.extracted_pages = Some(pages);
        }
        let hits = search_extracted_pages(
            self.extracted_pages.as_deref().unwrap_or(&[]),
            trimmed,
            SearchOptions { case_sensitive },
        );
        let dtos: Vec<SearchHitDto> = hits
            .into_iter()
            .map(|h| SearchHitDto {
                page_index: h.page_index,
                snippet: h.snippet,
                rects: h
                    .rects
                    .into_iter()
                    .map(|r| RectDto {
                        x: r.x,
                        y: r.y,
                        w: r.w,
                        h: r.h,
                    })
                    .collect(),
            })
            .collect();
        serde_json::to_string(&dtos).map_err(err_js)
    }

    /// Verify all signatures in the active document (4-layer SM2/RSA/SES/CMS/CRL).
    pub fn verify_json(&self) -> Result<String, JsValue> {
        let reports = self.verify_reports().map_err(err_js)?;
        let dtos: Vec<SignatureReportDto> = reports.into_iter().map(map_signature_report).collect();
        serde_json::to_string(&dtos).map_err(err_js)
    }

    /// Export the active document to a searchable (or image-only) PDF byte buffer.
    pub fn export_pdf(&self, dpi: f32, searchable: bool) -> Result<Vec<u8>, JsValue> {
        let mut out = Cursor::new(Vec::new());
        let opts = PdfExportOptions {
            dpi: dpi.clamp(72.0, 300.0),
            jpeg_quality: 90,
            searchable_text: searchable,
            fallback_fonts: self.fallback_fonts.clone(),
            text_layer_font: self.fallback_fonts.first().cloned(),
            ..Default::default()
        };
        export_streaming_pdf(&self.document, &opts, &mut out, None, |_| {})
            .map_err(|e| err_js(format!("导出 PDF 失败：{e}")))?;
        Ok(out.into_inner())
    }

    /// Export an audit-ready verification report (`"json"` or `"pdf"`).
    pub fn export_verification_report(
        &self,
        file_name: &str,
        format: &str,
    ) -> Result<Vec<u8>, JsValue> {
        let reports = self.verify_reports().map_err(err_js)?;
        let meta = VerificationReportMeta::from_bytes(
            file_name.to_string(),
            &self.bytes,
            self.document.pages.len(),
            "browser-wasm",
            env!("CARGO_PKG_VERSION"),
        );
        let mut out = Cursor::new(Vec::new());
        if format.eq_ignore_ascii_case("json") {
            export_verification_report_json(&meta, &reports, &mut out)
                .map_err(|e| err_js(format!("导出 JSON 验签报告失败：{e}")))?;
        } else {
            let font = self
                .fallback_fonts
                .first()
                .ok_or_else(|| err_js("生成 PDF 验签报告需先加载中文字体"))?;
            export_verification_report_pdf(&meta, &reports, font, &mut out)
                .map_err(|e| err_js(format!("导出 PDF 验签报告失败：{e}")))?;
        }
        Ok(out.into_inner())
    }

    /// Extract raw bytes of an embedded attachment by its `id`.
    pub fn attachment_bytes(&self, attachment_id: &str) -> Result<Vec<u8>, JsValue> {
        let att = self
            .document
            .attachments
            .iter()
            .find(|a| a.id == attachment_id)
            .ok_or_else(|| err_js(format!("未找到附件 {attachment_id}")))?;
        Ok(att.data.clone())
    }
}

/// Return version string of the compiled `ofd-wasm` engine.
#[wasm_bindgen]
pub fn ofd_wasm_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_opens_renders_and_verifies_fixture_natively() {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/v4-ride-right.ofd");
        let bytes = std::fs::read(fixture).unwrap();
        let mut session = OfdWebSession::open_internal(bytes).unwrap();
        let summary = session.build_summary();
        assert!(!summary.pages.is_empty());
        assert!(summary.builtin_anchor_count >= 15);
        assert_eq!(summary.signature_count, 1);

        let bmp = session.renderer.render_page(0, 72.0).unwrap();
        assert!(bmp.width > 0 && bmp.height > 0);
        assert_eq!(bmp.rgba.len(), (bmp.width * bmp.height * 4) as usize);

        let reports = session.verify_reports().unwrap();
        assert_eq!(reports.len(), 1);
        assert!(reports[0].crypto_ok());
    }
}
