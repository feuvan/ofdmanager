mod print;
use ofdmanager_trust as trust_store;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::{File, OpenOptions},
    io::{BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, OnceLock, RwLock,
    },
};

use image::ImageEncoder;
use ofdmanager_core::{
    fonts::FontResolutionKind,
    geom::Rect,
    model::{
        Action, ActionEvent, ActionKind, GotoTarget, GraphicObject, OutlineItem, RegionArea,
        RegionSegment, SignatureType,
    },
    render::{DocumentRenderer, RenderLimits, RenderOptions, RenderSession},
    sign::{CryptoStatus, DigestStatus, SignatureFormat, TrustStatus},
    text::{
        extract_document_text_with, extract_page_text_with, search_extracted_pages, SearchOptions,
        TextExtractOptions,
    },
};
use ofdmanager_pdf::{
    export_pdf as export_streaming_pdf, export_verification_report_json,
    export_verification_report_pdf, parse_page_range, PdfError, PdfExportOptions,
    VerificationReportMeta,
};
use printpdf::{
    ImageCompression, ImageOptimizationOptions, Mm, Op, PdfDocument, PdfPage, PdfSaveOptions,
    RawImage, RawImageData, RawImageFormat, XObjectTransform,
};
use serde::{Deserialize, Serialize};
use tauri::{
    ipc::Response,
    menu::{MenuBuilder, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder},
    Emitter, Manager, State,
};

const MAX_FONT_FAMILY_QUERIES: usize = 4096;
const MAX_FALLBACK_FONT_FACES: usize = 256;
const MAX_FALLBACK_FONT_BYTES: u64 = 256 * 1024 * 1024;
const MAX_PRINTPDF_EXPORT_PIXELS: f64 = 50_000_000.0;
const MIN_EXPORT_DPI: f32 = 72.0;
const MAX_EXPORT_DPI: f32 = 600.0;
const MAX_VIEWPORT_DPI: f32 = 360.0;
const MAX_BATCH_EXPORT_FILES: usize = 256;
const MAX_RENDER_CACHE_BYTES: usize = 64 * 1024 * 1024;
const MM_PER_INCH: f32 = ofdmanager_core::geom::MM_PER_INCH;

static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);
static BUNDLED_FONTS: OnceLock<Vec<Arc<Vec<u8>>>> = OnceLock::new();

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct RenderCacheKey {
    page_index: usize,
    dpi_bits: u32,
}

#[derive(Default)]
struct RenderCache {
    pages: HashMap<RenderCacheKey, Arc<Vec<u8>>>,
    order: VecDeque<RenderCacheKey>,
    bytes: usize,
}

impl RenderCache {
    fn get(&mut self, key: RenderCacheKey) -> Option<Vec<u8>> {
        let hit = self.pages.get(&key)?.as_ref().clone();
        self.touch(key);
        Some(hit)
    }

    fn insert(&mut self, key: RenderCacheKey, png: &[u8]) {
        if png.len() > MAX_RENDER_CACHE_BYTES {
            return;
        }
        if let Some(previous) = self.pages.remove(&key) {
            self.bytes = self.bytes.saturating_sub(previous.len());
            if let Some(pos) = self.order.iter().position(|k| *k == key) {
                self.order.remove(pos);
            }
        }
        while self.bytes.saturating_add(png.len()) > MAX_RENDER_CACHE_BYTES {
            let Some(oldest) = self.order.pop_front() else {
                self.pages.clear();
                self.bytes = 0;
                break;
            };
            if let Some(removed) = self.pages.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(removed.len());
            }
        }
        let bytes = Arc::new(png.to_vec());
        self.bytes += bytes.len();
        self.pages.insert(key, bytes);
        self.order.push_back(key);
    }

    fn touch(&mut self, key: RenderCacheKey) {
        if let Some(pos) = self.order.iter().position(|k| *k == key) {
            self.order.remove(pos);
        }
        self.order.push_back(key);
    }
}

struct LoadedDocument {
    file_path: PathBuf,
    file_size: u64,
    bytes: Vec<u8>,
    version: Option<String>,
    doc_type: Option<String>,
    doc_index: usize,
    documents_meta: Vec<DocBodySummaryDto>,
    active_version_id: Option<String>,
    document: Arc<ofdmanager_core::Document>,
    fallback_fonts: Vec<Arc<Vec<u8>>>,
    renderer: Mutex<DocumentRenderer>,
    render_cache: Mutex<RenderCache>,
    page_text_cache: Mutex<HashMap<usize, Arc<PageTextDto>>>,
    extracted_pages_cache: Mutex<Option<Arc<Vec<ofdmanager_core::text::PageText>>>>,
    font_substitutions: Vec<FontSubstitutionDto>,
}

impl LoadedDocument {
    fn document(&self) -> &ofdmanager_core::Document {
        &self.document
    }

    fn page_area(&self, page_index: usize) -> Result<ofdmanager_core::geom::Rect, String> {
        let document = self.document();
        let page = document
            .pages
            .get(page_index)
            .ok_or_else(|| format!("页码超出范围：第 {} 页不存在", page_index + 1))?;
        page.area
            .unwrap_or(document.page_area)
            .render_box()
            .ok_or_else(|| format!("第 {} 页缺少物理尺寸信息", page_index + 1))
    }
}

struct AppState {
    current: RwLock<Option<Arc<LoadedDocument>>>,
    launch_path: Mutex<Option<PathBuf>>,
    load_generation: AtomicU64,
    active_jobs: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl AppState {
    fn new() -> Self {
        Self {
            current: RwLock::new(None),
            launch_path: Mutex::new(launch_document_path()),
            load_generation: AtomicU64::new(0),
            active_jobs: Mutex::new(HashMap::new()),
        }
    }

    fn register_job(&self, job_id: &str) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut jobs) = self.active_jobs.lock() {
            jobs.insert(job_id.to_string(), flag.clone());
        }
        flag
    }

    fn finish_job(&self, job_id: &str) {
        if let Ok(mut jobs) = self.active_jobs.lock() {
            jobs.remove(job_id);
        }
    }

    fn cancel_job(&self, job_id: &str) -> bool {
        if let Ok(jobs) = self.active_jobs.lock() {
            if let Some(flag) = jobs.get(job_id) {
                flag.store(true, Ordering::Relaxed);
                return true;
            }
        }
        false
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PageSummary {
    index: usize,
    width_mm: f32,
    height_mm: f32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OutlineNode {
    title: String,
    page_index: Option<usize>,
    expanded: bool,
    children: Vec<OutlineNode>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct FontSubstitutionDto {
    declared_family: String,
    resolved_family: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CustomDataDto {
    name: String,
    value: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PermissionsDto {
    edit: bool,
    annot: bool,
    export: bool,
    signature: bool,
    watermark: bool,
    print_screen: bool,
    printable: bool,
    print_copies: i32,
    valid_start: Option<String>,
    valid_end: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct VPreferencesDto {
    page_mode: Option<String>,
    page_layout: Option<String>,
    tab_display: Option<String>,
    hide_toolbar: bool,
    hide_menubar: bool,
    hide_window_ui: bool,
    zoom_mode: Option<String>,
    zoom: Option<f32>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AttachmentDto {
    id: String,
    name: String,
    format: Option<String>,
    creation_date: Option<String>,
    mod_date: Option<String>,
    size_bytes: usize,
    visible: bool,
    usage: String,
    file_loc: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CustomTagDto {
    namespace: String,
    schema_loc: Option<String>,
    file_loc: String,
    preview: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AnnotationDto {
    id: u64,
    page_index: Option<usize>,
    annot_type: String,
    subtype: Option<String>,
    creator: String,
    last_mod_date: String,
    remark: Option<String>,
    visible: bool,
    print: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PageLinkDto {
    page_index: usize,
    rects: Vec<RectDto>,
    kind: &'static str,
    target_page_index: Option<usize>,
    uri: Option<String>,
    attach_id: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DocBodySummaryDto {
    index: usize,
    title: Option<String>,
    page_count: usize,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DocVersionDto {
    id: String,
    index: i32,
    current: bool,
    version: Option<String>,
    name: Option<String>,
    creation_date: Option<String>,
    doc_root: Option<String>,
    file_count: usize,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExtensionPropertyDto {
    name: String,
    value_type: Option<String>,
    value: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExtensionDto {
    app_name: String,
    company: Option<String>,
    app_version: Option<String>,
    date: Option<String>,
    ref_id: u64,
    properties: Vec<ExtensionPropertyDto>,
    extend_data_locs: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DocumentSummary {
    file_path: String,
    file_name: String,
    file_size: u64,
    version: Option<String>,
    doc_type: Option<String>,
    doc_index: usize,
    documents: Vec<DocBodySummaryDto>,
    active_version_id: Option<String>,
    versions: Vec<DocVersionDto>,
    extensions: Vec<ExtensionDto>,
    page_count: usize,
    title: Option<String>,
    author: Option<String>,
    subject: Option<String>,
    abstract_text: Option<String>,
    creator: Option<String>,
    creation_date: Option<String>,
    mod_date: Option<String>,
    doc_id: Option<String>,
    doc_usage: Option<String>,
    keywords: Vec<String>,
    custom_datas: Vec<CustomDataDto>,
    permissions: Option<PermissionsDto>,
    v_preferences: Option<VPreferencesDto>,
    attachments: Vec<AttachmentDto>,
    custom_tags: Vec<CustomTagDto>,
    annotations: Vec<AnnotationDto>,
    page_links: Vec<PageLinkDto>,
    warning_count: usize,
    signature_count: usize,
    seal_count: usize,
    annotation_count: usize,
    warnings: Vec<String>,
    font_substitutions: Vec<FontSubstitutionDto>,
    pages: Vec<PageSummary>,
    outline: Vec<OutlineNode>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RectDto {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TextSpanDto {
    text: String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    font_size_mm: f32,
    vertical: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PageTextDto {
    page_index: usize,
    width_mm: f32,
    height_mm: f32,
    full_text: String,
    spans: Vec<TextSpanDto>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchHitDto {
    page_index: usize,
    line_index: usize,
    snippet: String,
    rects: Vec<RectDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReferenceReportDto {
    file_ref: String,
    method: String,
    status: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CertificateInfoDto {
    subject_cn: Option<String>,
    subject_org: Option<String>,
    subject_ou: Option<String>,
    issuer_cn: Option<String>,
    issuer_org: Option<String>,
    serial_hex: String,
    not_before: String,
    not_after: String,
    public_key_alg: String,
    self_signed: bool,
    sha256_fingerprint: String,
    is_ca: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SealMetadataDto {
    version: Option<i64>,
    vid: Option<String>,
    es_id: Option<String>,
    name: Option<String>,
    valid_start: Option<String>,
    valid_end: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CertChainNodeDto {
    cert: CertificateInfoDto,
    is_trust_anchor: bool,
    issuer_verified: bool,
    revoked_reason: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SignatureReportDto {
    id: String,
    signature_type: &'static str,
    signature_xml_path: String,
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
    signer_cert: Option<CertificateInfoDto>,
    cert_chain: Vec<CertChainNodeDto>,
    seal_info: Option<SealMetadataDto>,
    references: Vec<ReferenceReportDto>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportProgress {
    job_id: String,
    current: usize,
    total: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportPdfRequest {
    job_id: String,
    path: String,
    dpi: f32,
    #[serde(default = "default_jpeg_quality")]
    quality: u8,
    /// `"searchable"` (default) | `"image"` | `"image-printpdf"` | `"png"`
    #[serde(default = "default_export_mode")]
    mode: String,
    page_range: Option<String>,
    page_index: Option<usize>,
}

fn default_jpeg_quality() -> u8 {
    92
}

fn default_export_mode() -> String {
    "searchable".to_string()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportResult {
    path: String,
    page_count: usize,
    file_size: u64,
    dpi: f32,
    searchable: bool,
    mode: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BatchExportRequest {
    job_id: String,
    paths: Vec<String>,
    output_dir: Option<String>,
    /// `"rename"` (default) | `"skip"` | `"overwrite"`
    #[serde(default = "default_conflict_policy")]
    conflict_policy: String,
    #[serde(default = "default_batch_dpi")]
    dpi: f32,
    #[serde(default = "default_jpeg_quality")]
    quality: u8,
    #[serde(default = "default_true")]
    searchable: bool,
}

fn default_conflict_policy() -> String {
    "rename".to_string()
}

fn default_batch_dpi() -> f32 {
    300.0
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct BatchItemUpdate {
    job_id: String,
    index: usize,
    input_path: String,
    file_name: String,
    status: &'static str, // "running" | "done" | "skipped" | "failed" | "cancelled"
    output_path: Option<String>,
    page_count: Option<usize>,
    file_size: Option<u64>,
    error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BatchExportSummary {
    total: usize,
    succeeded: usize,
    skipped: usize,
    failed: usize,
    cancelled: bool,
    items: Vec<BatchItemUpdate>,
}

fn launch_document_path() -> Option<PathBuf> {
    std::env::args_os().skip(1).map(PathBuf::from).find(|path| {
        path.extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("ofd"))
    })
}

fn current_document(state: &AppState) -> Result<Arc<LoadedDocument>, String> {
    state
        .current
        .read()
        .map_err(|_| "文档状态不可用，请重试".to_string())?
        .clone()
        .ok_or_else(|| "当前未打开任何 OFD 文档".to_string())
}

async fn load_into_state(
    path: PathBuf,
    resource_dir: Option<PathBuf>,
    state: &AppState,
) -> Result<DocumentSummary, String> {
    let generation = state.load_generation.fetch_add(1, Ordering::Relaxed) + 1;
    let loaded = tauri::async_runtime::spawn_blocking(move || load_document(path, resource_dir))
        .await
        .map_err(|error| format!("加载文档任务异常：{error}"))??;
    if state.load_generation.load(Ordering::Relaxed) != generation {
        return Err("文档打开请求已被新的打开操作取代".to_string());
    }
    let summary = summarize_document(&loaded)?;
    *state
        .current
        .write()
        .map_err(|_| "文档状态写入失败".to_string())? = Some(Arc::new(loaded));
    Ok(summary)
}

#[tauri::command]
async fn open_document(
    path: String,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<DocumentSummary, String> {
    load_into_state(
        PathBuf::from(path),
        app.path().resource_dir().ok(),
        state.inner(),
    )
    .await
}

#[tauri::command]
async fn open_launch_document(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<DocumentSummary>, String> {
    let path = state
        .launch_path
        .lock()
        .map_err(|_| "启动参数状态不可用".to_string())?
        .take();
    match path {
        Some(path) => load_into_state(path, app.path().resource_dir().ok(), state.inner())
            .await
            .map(Some),
        None => Ok(None),
    }
}

#[tauri::command]
async fn select_document_view(
    doc_index: usize,
    version_id: Option<String>,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<DocumentSummary, String> {
    let loaded = current_document(state.inner())?;
    let generation = state.load_generation.fetch_add(1, Ordering::Relaxed) + 1;
    let resource_dir = app.path().resource_dir().ok();
    let bytes = loaded.bytes.clone();
    let file_path = loaded.file_path.clone();
    let file_size = loaded.file_size;

    let next_loaded = tauri::async_runtime::spawn_blocking(move || {
        build_loaded_document_from_bytes(
            file_path,
            file_size,
            bytes,
            doc_index,
            version_id.as_deref(),
            resource_dir,
        )
    })
    .await
    .map_err(|error| format!("切换文档视图任务异常：{error}"))??;

    if state.load_generation.load(Ordering::Relaxed) != generation {
        return Err("文档视图切换请求已被更新的操作取代".to_string());
    }
    let summary = summarize_document(&next_loaded)?;
    *state
        .current
        .write()
        .map_err(|_| "文档状态写入失败".to_string())? = Some(Arc::new(next_loaded));
    Ok(summary)
}

#[tauri::command]
fn close_document(state: State<'_, AppState>) -> Result<(), String> {
    state.load_generation.fetch_add(1, Ordering::Relaxed);
    *state
        .current
        .write()
        .map_err(|_| "文档状态不可用".to_string())? = None;
    Ok(())
}

#[tauri::command]
async fn render_page(
    page_index: usize,
    dpi: f32,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    if !dpi.is_finite() || !(36.0..=MAX_VIEWPORT_DPI).contains(&dpi) {
        return Err(format!("渲染分辨率需在 36 至 {MAX_VIEWPORT_DPI} DPI 之间"));
    }

    let loaded = current_document(state.inner())?;
    let cache_key = RenderCacheKey {
        page_index,
        dpi_bits: dpi.to_bits(),
    };
    if let Some(png) = cached_page(&loaded, cache_key) {
        return Ok(Response::new(png));
    }
    let render_loaded = loaded.clone();
    let png = tauri::async_runtime::spawn_blocking(move || {
        let mut renderer = render_loaded
            .renderer
            .lock()
            .map_err(|_| "渲染会话锁定失败".to_string())?;
        let bitmap = renderer
            .render_page(page_index, dpi)
            .map_err(|error| format!("第 {} 页渲染失败：{error}", page_index + 1))?;
        encode_png(bitmap)
    })
    .await
    .map_err(|error| format!("页面渲染任务异常：{error}"))??;

    cache_page(&loaded, cache_key, &png);
    Ok(Response::new(png))
}

fn cached_page(loaded: &LoadedDocument, key: RenderCacheKey) -> Option<Vec<u8>> {
    loaded
        .render_cache
        .lock()
        .ok()
        .and_then(|mut cache| cache.get(key))
}

fn cache_page(loaded: &LoadedDocument, key: RenderCacheKey, png: &[u8]) {
    if let Ok(mut cache) = loaded.render_cache.lock() {
        cache.insert(key, png);
    }
}

#[tauri::command]
async fn get_page_text(
    page_index: usize,
    state: State<'_, AppState>,
) -> Result<PageTextDto, String> {
    let loaded = current_document(state.inner())?;
    if let Ok(cache) = loaded.page_text_cache.lock() {
        if let Some(hit) = cache.get(&page_index) {
            return Ok(hit.as_ref().clone());
        }
    }
    let text_loaded = loaded.clone();
    let dto = tauri::async_runtime::spawn_blocking(move || {
        let opts = TextExtractOptions {
            fallback_fonts: text_loaded.fallback_fonts.clone(),
            ..Default::default()
        };
        let pt = extract_page_text_with(text_loaded.document(), page_index, &opts)
            .map_err(|e| format!("提取第 {} 页文字失败：{e}", page_index + 1))?;
        Ok::<_, String>(page_text_to_dto(&pt))
    })
    .await
    .map_err(|e| format!("文字提取任务异常：{e}"))??;

    if let Ok(mut cache) = loaded.page_text_cache.lock() {
        cache.insert(page_index, Arc::new(dto.clone()));
    }
    Ok(dto)
}

#[tauri::command]
async fn search_document(
    query: String,
    case_sensitive: bool,
    state: State<'_, AppState>,
) -> Result<Vec<SearchHitDto>, String> {
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let loaded = current_document(state.inner())?;
    let search_loaded = loaded.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let pages = {
            let cached = search_loaded
                .extracted_pages_cache
                .lock()
                .ok()
                .and_then(|g| g.clone());
            if let Some(pages) = cached {
                pages
            } else {
                let opts = TextExtractOptions {
                    fallback_fonts: search_loaded.fallback_fonts.clone(),
                    ..Default::default()
                };
                let extracted = Arc::new(
                    extract_document_text_with(search_loaded.document(), &opts)
                        .map_err(|e| format!("文档全文提取失败：{e}"))?,
                );
                if let Ok(mut guard) = search_loaded.extracted_pages_cache.lock() {
                    *guard = Some(extracted.clone());
                }
                extracted
            }
        };

        let hits = search_extracted_pages(&pages, &query, SearchOptions { case_sensitive });
        Ok(hits
            .into_iter()
            .map(|h| SearchHitDto {
                page_index: h.page_index,
                line_index: h.line_index,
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
            .collect())
    })
    .await
    .map_err(|e| format!("文档搜索任务异常：{e}"))?
}

fn signature_parse_warnings(document: &ofdmanager_core::model::Document) -> Vec<&str> {
    document
        .warnings
        .iter()
        .map(String::as_str)
        .filter(|w| w.starts_with("Signatures ") || w.starts_with("Signature "))
        .collect()
}

fn trust_store_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|dir| dir.join("trust-store"))
        .map_err(|e| format!("无法定位应用数据目录：{e}"))
}

#[tauri::command]
fn list_trust_anchors(
    app: tauri::AppHandle,
) -> Result<Vec<trust_store::StoredAnchorRecord>, String> {
    let dir = trust_store_dir(&app)?;
    trust_store::list_anchors(&dir)
}

#[tauri::command]
fn import_trust_anchors(
    paths: Vec<String>,
    app: tauri::AppHandle,
) -> Result<trust_store::ImportTrustAnchorsResult, String> {
    let dir = trust_store_dir(&app)?;
    let now = utc_now_string();
    trust_store::import_anchor_files(&dir, &paths, &now)
}

#[tauri::command]
fn toggle_trust_anchor(
    fingerprint: String,
    enabled: bool,
    app: tauri::AppHandle,
) -> Result<Vec<trust_store::StoredAnchorRecord>, String> {
    let dir = trust_store_dir(&app)?;
    trust_store::toggle_anchor(&dir, &fingerprint, enabled)
}

#[tauri::command]
fn remove_trust_anchor(
    fingerprint: String,
    app: tauri::AppHandle,
) -> Result<Vec<trust_store::StoredAnchorRecord>, String> {
    let dir = trust_store_dir(&app)?;
    trust_store::remove_anchor(&dir, &fingerprint)
}

#[tauri::command]
fn list_crls(app: tauri::AppHandle) -> Result<Vec<trust_store::StoredCrlRecord>, String> {
    let dir = trust_store_dir(&app)?;
    trust_store::list_crls(&dir)
}

#[tauri::command]
fn import_crls(
    paths: Vec<String>,
    app: tauri::AppHandle,
) -> Result<trust_store::ImportCrlsResult, String> {
    let dir = trust_store_dir(&app)?;
    let now = utc_now_string();
    trust_store::import_crl_files(&dir, &paths, &now)
}

#[tauri::command]
fn toggle_crl(
    fingerprint: String,
    enabled: bool,
    app: tauri::AppHandle,
) -> Result<Vec<trust_store::StoredCrlRecord>, String> {
    let dir = trust_store_dir(&app)?;
    trust_store::toggle_crl(&dir, &fingerprint, enabled)
}

#[tauri::command]
fn remove_crl(
    fingerprint: String,
    app: tauri::AppHandle,
) -> Result<Vec<trust_store::StoredCrlRecord>, String> {
    let dir = trust_store_dir(&app)?;
    trust_store::remove_crl(&dir, &fingerprint)
}

#[tauri::command]
fn get_trust_sync_state(app: tauri::AppHandle) -> Result<trust_store::TrustSyncState, String> {
    let dir = trust_store_dir(&app)?;
    Ok(trust_store::load_sync_state(&dir))
}

#[tauri::command]
fn set_trust_auto_sync(
    enabled: bool,
    app: tauri::AppHandle,
) -> Result<trust_store::TrustSyncState, String> {
    let dir = trust_store_dir(&app)?;
    trust_store::set_auto_sync_enabled(&dir, enabled)
}

#[tauri::command]
async fn sync_trust_store(
    request: Option<trust_store::SyncRequest>,
    app: tauri::AppHandle,
) -> Result<trust_store::SyncSummary, String> {
    let dir = trust_store_dir(&app)?;
    let req = request.unwrap_or_default();
    let app_handle = app.clone();
    let summary = tauri::async_runtime::spawn_blocking(move || {
        trust_store::sync_official_trust_store(&dir, &req)
    })
    .await
    .map_err(|e| format!("信任库同步任务异常：{e}"))??;
    let _ = app_handle.emit("trust-store-synced", &summary);
    Ok(summary)
}

fn load_effective_trust_material(
    store_dir: Option<&Path>,
    ca_paths: Option<Vec<String>>,
) -> Result<trust_store::EffectiveTrustMaterial, String> {
    let mut material = match store_dir {
        Some(dir) => trust_store::load_effective_trust_material(dir, true),
        None => trust_store::EffectiveTrustMaterial {
            trust_anchors: ofdmanager_core::sign::builtin_root_anchors()
                .into_iter()
                .chain(ofdmanager_core::sign::builtin_app_ca_anchors())
                .map(|b| b.der)
                .collect(),
            crls: Vec::new(),
        },
    };
    for raw_path in ca_paths.unwrap_or_default() {
        let trimmed = raw_path.trim();
        if trimmed.is_empty() {
            continue;
        }
        let bytes =
            std::fs::read(trimmed).map_err(|e| format!("无法读取 CA 证书文件 {trimmed}：{e}"))?;
        let parsed = ofdmanager_core::sign::parse_trust_anchors_pem_or_der(&bytes);
        if parsed.is_empty() {
            return Err(format!(
                "文件 {trimmed} 中未包含有效的 X.509 / PKCS#7 (.p7b) 证书"
            ));
        }
        material.trust_anchors.extend(parsed);
    }
    Ok(material)
}

#[tauri::command]
async fn verify_document(
    ca_paths: Option<Vec<String>>,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<SignatureReportDto>, String> {
    let loaded = current_document(state.inner())?;
    let store_dir = trust_store_dir(&app).ok();
    tauri::async_runtime::spawn_blocking(move || {
        let material = load_effective_trust_material(store_dir.as_deref(), ca_paths)?;
        let document = loaded.document();
        let sig_warnings = signature_parse_warnings(document);
        if !sig_warnings.is_empty() {
            return Err(format!(
                "签名元数据解析不完整，无法完成校验：{}",
                sig_warnings.join("；")
            ));
        }
        let reports = ofdmanager_core::sign::verify_with_options(
            loaded.bytes.clone(),
            &document.signatures,
            ofdmanager_core::sign::VerifyOptions {
                trust_anchors: material.trust_anchors,
                crls: material.crls,
                ..Default::default()
            },
        )
        .map_err(|error| format!("签名校验失败：{error}"))?;
        Ok(reports.into_iter().map(signature_report_to_dto).collect())
    })
    .await
    .map_err(|error| format!("签名校验任务异常：{error}"))?
}

#[tauri::command]
async fn export_verification_report(
    path: String,
    format: String,
    ca_paths: Option<Vec<String>>,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<ExportResult, String> {
    let loaded = current_document(state.inner())?;
    let store_dir = trust_store_dir(&app).ok();
    let output = PathBuf::from(path);
    tauri::async_runtime::spawn_blocking(move || {
        let material = load_effective_trust_material(store_dir.as_deref(), ca_paths)?;
        let document = loaded.document();
        let sig_warnings = signature_parse_warnings(document);
        if !sig_warnings.is_empty() {
            return Err(format!(
                "签名元数据解析不完整，无法生成验签报告：{}",
                sig_warnings.join("；")
            ));
        }
        let reports = ofdmanager_core::sign::verify_with_options(
            loaded.bytes.clone(),
            &document.signatures,
            ofdmanager_core::sign::VerifyOptions {
                trust_anchors: material.trust_anchors,
                crls: material.crls,
                ..Default::default()
            },
        )
        .map_err(|e| format!("无法校验签名以生成报告：{e}"))?;
        let file_name = loaded
            .file_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "document.ofd".into());
        let meta = VerificationReportMeta::from_bytes(
            file_name,
            &loaded.bytes,
            document.pages.len(),
            utc_now_string(),
            env!("CARGO_PKG_VERSION"),
        );

        let is_json = format.eq_ignore_ascii_case("json");
        let file_size = atomic_write(&output, |file| {
            let mut writer = BufWriter::new(file);
            if is_json {
                export_verification_report_json(&meta, &reports, &mut writer)
                    .map_err(|e| format!("写入 JSON 报告失败：{e}"))?;
            } else {
                let font = pick_report_font(&loaded.fallback_fonts)
                    .ok_or_else(|| "未找到可用于排版验签报告的中文字体".to_string())?;
                export_verification_report_pdf(&meta, &reports, &font, &mut writer)
                    .map_err(|e| format!("生成 PDF 验签报告失败：{e}"))?;
            }
            Ok(())
        })?;

        Ok(ExportResult {
            path: output.to_string_lossy().into_owned(),
            page_count: 1,
            file_size,
            dpi: 0.0,
            searchable: !is_json,
            mode: if is_json { "report-json" } else { "report-pdf" }.into(),
        })
    })
    .await
    .map_err(|e| format!("导出验签报告任务异常：{e}"))?
}

#[tauri::command]
fn cancel_export(job_id: String, state: State<'_, AppState>) -> bool {
    state.cancel_job(&job_id)
}

#[tauri::command]
async fn export_pdf(
    request: ExportPdfRequest,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<ExportResult, String> {
    if !request.dpi.is_finite() || !(MIN_EXPORT_DPI..=MAX_EXPORT_DPI).contains(&request.dpi) {
        return Err(format!(
            "导出分辨率需在 {MIN_EXPORT_DPI} 至 {MAX_EXPORT_DPI} DPI 之间"
        ));
    }

    let loaded = current_document(state.inner())?;
    let job_id = request.job_id.clone();
    let cancel_flag = state.register_job(&job_id);
    let state_app = app.clone();

    let result = tauri::async_runtime::spawn_blocking(move || {
        let mode = request.mode.as_str();
        if mode == "png" {
            let page_index = request.page_index.unwrap_or(0);
            let output = normalized_extension_path(PathBuf::from(request.path), "png");
            let mut renderer = loaded
                .renderer
                .lock()
                .map_err(|_| "渲染会话锁定失败".to_string())?;
            let bitmap = renderer
                .render_page(page_index, request.dpi)
                .map_err(|e| format!("渲染第 {} 页失败：{e}", page_index + 1))?;
            let png = encode_png(bitmap)?;
            let file_size = atomic_write(&output, |file| {
                use std::io::Write;
                file.write_all(&png)
                    .map_err(|e| format!("写入 PNG 文件失败：{e}"))
            })?;
            return Ok(ExportResult {
                path: output.to_string_lossy().into_owned(),
                page_count: 1,
                file_size,
                dpi: request.dpi,
                searchable: false,
                mode: "png".into(),
            });
        }

        let output = normalized_pdf_path(PathBuf::from(request.path));
        if mode == "image-printpdf" {
            return export_loaded_image_pdf_printpdf(
                loaded,
                output,
                request.dpi.clamp(96.0, 300.0),
                |progress| {
                    let _ = state_app.emit("export-progress", progress);
                },
                &job_id,
            );
        }

        let searchable = mode != "image";
        let page_indices = match request.page_range.as_deref() {
            Some(spec) if !spec.trim().is_empty() => Some(
                parse_page_range(spec, loaded.document().pages.len())
                    .map_err(|e| format!("页码范围格式无效：{e}"))?,
            ),
            _ => None,
        };

        export_loaded_streaming_pdf(
            &loaded,
            &output,
            request.dpi,
            request.quality,
            searchable,
            false,
            page_indices,
            Some(&cancel_flag),
            |current, total| {
                let _ = state_app.emit(
                    "export-progress",
                    ExportProgress {
                        job_id: job_id.clone(),
                        current,
                        total,
                    },
                );
            },
        )
    })
    .await
    .map_err(|error| format!("PDF 导出任务异常：{error}"))?;

    state.finish_job(&request.job_id);
    result
}

#[tauri::command]
async fn print_document(
    page_range: Option<String>,
    dpi: Option<f32>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let loaded = current_document(state.inner())?;
    let target_dpi = dpi.unwrap_or(300.0).clamp(144.0, 300.0);
    let title = loaded
        .document()
        .metadata
        .title
        .clone()
        .or_else(|| {
            loaded
                .file_path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "OFD Document".to_string());

    let temp_pdf = tauri::async_runtime::spawn_blocking(move || {
        let page_indices = match page_range.as_deref() {
            Some(spec) if !spec.trim().is_empty() => Some(
                parse_page_range(spec, loaded.document().pages.len())
                    .map_err(|e| format!("打印页码范围无效：{e}"))?,
            ),
            _ => None,
        };
        let counter = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp_path = std::env::temp_dir().join(format!(
            "ofd-manager-print-{}-{}.pdf",
            std::process::id(),
            counter
        ));
        export_loaded_streaming_pdf(
            &loaded,
            &temp_path,
            target_dpi,
            94,
            false,
            true,
            page_indices,
            None,
            |_, _| {},
        )?;
        Ok::<_, String>(temp_path)
    })
    .await
    .map_err(|e| format!("准备打印任务失败：{e}"))??;

    print::print_pdf_file(&temp_pdf, &title)
}

#[tauri::command]
async fn start_batch_export(
    request: BatchExportRequest,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<BatchExportSummary, String> {
    if !request.dpi.is_finite() || !(MIN_EXPORT_DPI..=MAX_EXPORT_DPI).contains(&request.dpi) {
        return Err(format!(
            "批量导出分辨率需在 {MIN_EXPORT_DPI} 至 {MAX_EXPORT_DPI} DPI 之间"
        ));
    }
    if request.paths.is_empty() {
        return Err("请先添加至少一个 OFD 文件".to_string());
    }
    if request.paths.len() > MAX_BATCH_EXPORT_FILES {
        return Err(format!(
            "单次批量任务最多支持 {MAX_BATCH_EXPORT_FILES} 个文件"
        ));
    }

    let job_id = request.job_id.clone();
    let cancel_flag = state.register_job(&job_id);
    let resource_dir = app.path().resource_dir().ok();
    let emit_app = app.clone();

    let result = tauri::async_runtime::spawn_blocking(move || {
        let total = request.paths.len();
        let output_dir = request
            .output_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let mut items = Vec::with_capacity(total);
        let mut succeeded = 0usize;
        let mut skipped = 0usize;
        let mut failed = 0usize;
        let mut was_cancelled = false;

        for (index, raw_path) in request.paths.into_iter().enumerate() {
            let input = PathBuf::from(&raw_path);
            let file_name = input
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "document.ofd".into());

            if cancel_flag.load(Ordering::Relaxed) {
                was_cancelled = true;
                let update = BatchItemUpdate {
                    job_id: job_id.clone(),
                    index,
                    input_path: raw_path,
                    file_name,
                    status: "cancelled",
                    output_path: None,
                    page_count: None,
                    file_size: None,
                    error: None,
                };
                let _ = emit_app.emit("batch-item-updated", update.clone());
                items.push(update);
                continue;
            }

            let running = BatchItemUpdate {
                job_id: job_id.clone(),
                index,
                input_path: raw_path.clone(),
                file_name: file_name.clone(),
                status: "running",
                output_path: None,
                page_count: None,
                file_size: None,
                error: None,
            };
            let _ = emit_app.emit("batch-item-updated", running);

            if !input
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("ofd"))
            {
                failed += 1;
                let update = BatchItemUpdate {
                    job_id: job_id.clone(),
                    index,
                    input_path: raw_path,
                    file_name,
                    status: "failed",
                    output_path: None,
                    page_count: None,
                    file_size: None,
                    error: Some("不是有效的 .ofd 文件".into()),
                };
                let _ = emit_app.emit("batch-item-updated", update.clone());
                items.push(update);
                continue;
            }

            let base_output = match &output_dir {
                Some(dir) => {
                    let stem = input
                        .file_stem()
                        .map(|s| s.to_string_lossy())
                        .unwrap_or_else(|| std::borrow::Cow::Borrowed("document"));
                    dir.join(format!("{stem}.pdf"))
                }
                None => batch_pdf_path(&input),
            };

            let target_output = match resolve_conflict_path(&base_output, &request.conflict_policy)
            {
                Some(path) => path,
                None => {
                    skipped += 1;
                    let update = BatchItemUpdate {
                        job_id: job_id.clone(),
                        index,
                        input_path: raw_path,
                        file_name,
                        status: "skipped",
                        output_path: Some(base_output.to_string_lossy().into_owned()),
                        page_count: None,
                        file_size: None,
                        error: Some("目标文件已存在，已按策略跳过".into()),
                    };
                    let _ = emit_app.emit("batch-item-updated", update.clone());
                    items.push(update);
                    continue;
                }
            };

            let loaded = match load_document(input, resource_dir.clone()) {
                Ok(doc) => doc,
                Err(err) => {
                    failed += 1;
                    let update = BatchItemUpdate {
                        job_id: job_id.clone(),
                        index,
                        input_path: raw_path,
                        file_name,
                        status: "failed",
                        output_path: None,
                        page_count: None,
                        file_size: None,
                        error: Some(err),
                    };
                    let _ = emit_app.emit("batch-item-updated", update.clone());
                    items.push(update);
                    continue;
                }
            };

            match export_loaded_streaming_pdf(
                &loaded,
                &target_output,
                request.dpi,
                request.quality,
                request.searchable,
                false,
                None,
                Some(&cancel_flag),
                |_, _| {},
            ) {
                Ok(res) => {
                    succeeded += 1;
                    let update = BatchItemUpdate {
                        job_id: job_id.clone(),
                        index,
                        input_path: raw_path,
                        file_name,
                        status: "done",
                        output_path: Some(res.path),
                        page_count: Some(res.page_count),
                        file_size: Some(res.file_size),
                        error: None,
                    };
                    let _ = emit_app.emit("batch-item-updated", update.clone());
                    items.push(update);
                }
                Err(err) if err.contains("已取消") || cancel_flag.load(Ordering::Relaxed) => {
                    was_cancelled = true;
                    let update = BatchItemUpdate {
                        job_id: job_id.clone(),
                        index,
                        input_path: raw_path,
                        file_name,
                        status: "cancelled",
                        output_path: None,
                        page_count: None,
                        file_size: None,
                        error: None,
                    };
                    let _ = emit_app.emit("batch-item-updated", update.clone());
                    items.push(update);
                }
                Err(err) => {
                    failed += 1;
                    let update = BatchItemUpdate {
                        job_id: job_id.clone(),
                        index,
                        input_path: raw_path,
                        file_name,
                        status: "failed",
                        output_path: None,
                        page_count: None,
                        file_size: None,
                        error: Some(err),
                    };
                    let _ = emit_app.emit("batch-item-updated", update.clone());
                    items.push(update);
                }
            }
        }

        Ok(BatchExportSummary {
            total,
            succeeded,
            skipped,
            failed,
            cancelled: was_cancelled,
            items,
        })
    })
    .await
    .map_err(|e| format!("批量转换任务异常：{e}"))?;

    state.finish_job(&request.job_id);
    result
}

fn load_document(path: PathBuf, resource_dir: Option<PathBuf>) -> Result<LoadedDocument, String> {
    let canonical_path = path.canonicalize().unwrap_or(path);
    let file_size = canonical_path
        .metadata()
        .map_err(|error| format!("无法读取文件信息：{error}"))?
        .len();
    let bytes = read_limited(&canonical_path)?;
    build_loaded_document_from_bytes(canonical_path, file_size, bytes, 0, None, resource_dir)
}

fn build_loaded_document_from_bytes(
    file_path: PathBuf,
    file_size: u64,
    bytes: Vec<u8>,
    doc_index: usize,
    version_id: Option<&str>,
    resource_dir: Option<PathBuf>,
) -> Result<LoadedDocument, String> {
    let mut package = ofdmanager_core::open(bytes.clone())
        .map_err(|error| format!("无法解析 OFD 文档：{error}"))?;
    if package.documents.is_empty() {
        return Err("OFD 容器内不包含任何文档".to_string());
    }
    let documents_meta: Vec<DocBodySummaryDto> = package
        .documents
        .iter()
        .enumerate()
        .map(|(idx, doc)| DocBodySummaryDto {
            index: idx,
            title: doc.metadata.title.clone(),
            page_count: doc.pages.len(),
        })
        .collect();
    if doc_index >= package.documents.len() {
        return Err(format!(
            "文档索引 {doc_index} 超出范围（共 {} 份子文档）",
            package.documents.len()
        ));
    }
    let active_version_id = version_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let document = if let Some(ref vid) = active_version_id {
        Arc::new(
            ofdmanager_core::open_version(bytes.clone(), doc_index, vid)
                .map_err(|error| format!("无法打开历史版本 {vid}：{error}"))?,
        )
    } else {
        Arc::new(package.documents.remove(doc_index))
    };
    let fallback_fonts = load_fallback_fonts(&document, resource_dir.as_deref());
    let mut renderer = DocumentRenderer::new(
        document.clone(),
        RenderOptions {
            fallback_fonts: fallback_fonts.clone(),
            ..Default::default()
        },
    );
    let font_substitutions: Vec<FontSubstitutionDto> = renderer
        .inspect_fonts()
        .into_iter()
        .filter_map(|info| match info.kind {
            FontResolutionKind::Substituted { resolved_family } => Some(FontSubstitutionDto {
                declared_family: info.declared_family,
                resolved_family,
            }),
            _ => None,
        })
        .collect();

    Ok(LoadedDocument {
        file_path,
        file_size,
        bytes,
        version: package.version,
        doc_type: package.doc_type,
        doc_index,
        documents_meta,
        active_version_id,
        document,
        fallback_fonts,
        renderer: Mutex::new(renderer),
        render_cache: Mutex::new(RenderCache::default()),
        page_text_cache: Mutex::new(HashMap::new()),
        extracted_pages_cache: Mutex::new(None),
        font_substitutions,
    })
}

fn read_limited(path: &Path) -> Result<Vec<u8>, String> {
    let limit = ofdmanager_core::container::ContainerLimits::default().max_archive_bytes;
    let file = File::open(path).map_err(|error| format!("无法打开文档：{error}"))?;
    let declared = file
        .metadata()
        .map_err(|error| format!("无法读取文档元数据：{error}"))?
        .len();
    if declared > limit {
        return Err(format!(
            "文档体积（{declared} 字节）超过安全上限（{limit} 字节）"
        ));
    }

    let mut bytes = Vec::with_capacity(
        usize::try_from(declared.min(limit).min(1024 * 1024)).unwrap_or_default(),
    );
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| format!("读取文档内容失败：{error}"))?;
    if bytes.len() as u64 > limit {
        return Err(format!("文档超出 {limit} 字节安全上限"));
    }
    Ok(bytes)
}

fn summarize_document(loaded: &LoadedDocument) -> Result<DocumentSummary, String> {
    let document = loaded.document();
    let pages = document
        .pages
        .iter()
        .enumerate()
        .map(|(index, _page)| {
            let area = loaded.page_area(index)?;
            Ok(PageSummary {
                index,
                width_mm: area.w,
                height_mm: area.h,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let metadata = &document.metadata;
    let mut page_id_to_index = HashMap::with_capacity(document.pages.len());
    for (idx, page) in document.pages.iter().enumerate() {
        page_id_to_index.entry(page.id).or_insert(idx);
    }

    let custom_datas = metadata
        .custom_datas
        .iter()
        .map(|(name, value)| CustomDataDto {
            name: name.clone(),
            value: value.clone(),
        })
        .collect();
    let permissions = document.permissions.as_ref().map(|p| PermissionsDto {
        edit: p.edit,
        annot: p.annot,
        export: p.export,
        signature: p.signature,
        watermark: p.watermark,
        print_screen: p.print_screen,
        printable: p.printable,
        print_copies: p.print_copies,
        valid_start: p.valid_start.clone(),
        valid_end: p.valid_end.clone(),
    });
    let v_preferences = document.v_preferences.as_ref().map(|v| VPreferencesDto {
        page_mode: v.page_mode.clone(),
        page_layout: v.page_layout.clone(),
        tab_display: v.tab_display.clone(),
        hide_toolbar: v.hide_toolbar,
        hide_menubar: v.hide_menubar,
        hide_window_ui: v.hide_window_ui,
        zoom_mode: v.zoom_mode.clone(),
        zoom: v.zoom,
    });
    let attachments = document
        .attachments
        .iter()
        .map(|a| AttachmentDto {
            id: a.id.clone(),
            name: a.name.clone(),
            format: a.format.clone(),
            creation_date: a.creation_date.clone(),
            mod_date: a.mod_date.clone(),
            size_bytes: a.data.len(),
            visible: a.visible,
            usage: a.usage.clone(),
            file_loc: a.file_loc.clone(),
        })
        .collect();
    let custom_tags = document
        .custom_tags
        .iter()
        .map(|t| CustomTagDto {
            namespace: t.namespace.clone(),
            schema_loc: t.schema_loc.clone(),
            file_loc: t.file_loc.clone(),
            preview: t.content.as_deref().map(|s| truncate_chars(s.trim(), 2000)),
        })
        .collect();
    let annotations = document
        .annotations
        .iter()
        .map(|a| AnnotationDto {
            id: a.id,
            page_index: page_id_to_index.get(&a.page_id).copied(),
            annot_type: a.annot_type.clone(),
            subtype: a.subtype.clone(),
            creator: a.creator.clone(),
            last_mod_date: a.last_mod_date.clone(),
            remark: a.remark.clone(),
            visible: a.visible,
            print: a.print,
        })
        .collect();
    let versions = document
        .versions
        .iter()
        .map(|v| DocVersionDto {
            id: v.id.clone(),
            index: v.index,
            current: v.current,
            version: v.version.clone(),
            name: v.name.clone(),
            creation_date: v.creation_date.clone(),
            doc_root: v.doc_root.clone(),
            file_count: v.file_list.len(),
        })
        .collect();
    let extensions = document
        .extensions
        .iter()
        .map(|e| ExtensionDto {
            app_name: e.app_name.clone(),
            company: e.company.clone(),
            app_version: e.app_version.clone(),
            date: e.date.clone(),
            ref_id: e.ref_id,
            properties: e
                .properties
                .iter()
                .map(|p| ExtensionPropertyDto {
                    name: p.name.clone(),
                    value_type: p.value_type.clone(),
                    value: p.value.clone(),
                })
                .collect(),
            extend_data_locs: e.extend_data_locs.clone(),
        })
        .collect();
    let page_links = extract_page_links(loaded, &page_id_to_index);

    Ok(DocumentSummary {
        file_path: loaded.file_path.to_string_lossy().into_owned(),
        file_name: loaded
            .file_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "document.ofd".to_string()),
        file_size: loaded.file_size,
        version: loaded.version.clone(),
        doc_type: loaded.doc_type.clone(),
        doc_index: loaded.doc_index,
        documents: loaded.documents_meta.clone(),
        active_version_id: loaded.active_version_id.clone(),
        versions,
        extensions,
        page_count: pages.len(),
        title: metadata.title.clone(),
        author: metadata.author.clone(),
        subject: metadata.subject.clone(),
        abstract_text: metadata.abstract_text.clone(),
        creator: metadata.creator.clone(),
        creation_date: metadata.creation_date.clone(),
        mod_date: metadata.mod_date.clone(),
        doc_id: metadata.doc_id.clone(),
        doc_usage: metadata.doc_usage.clone(),
        keywords: metadata.keywords.clone(),
        custom_datas,
        permissions,
        v_preferences,
        attachments,
        custom_tags,
        annotations,
        page_links,
        warning_count: document.warnings.len(),
        signature_count: document.signatures.len(),
        seal_count: document.seals.len(),
        annotation_count: document.annotations.len(),
        warnings: document.warnings.clone(),
        font_substitutions: loaded.font_substitutions.clone(),
        pages,
        outline: document.outline.iter().map(outline_node).collect(),
    })
}

fn outline_node(item: &OutlineItem) -> OutlineNode {
    OutlineNode {
        title: item.title.clone(),
        page_index: item.page_index,
        expanded: item.expanded,
        children: item.children.iter().map(outline_node).collect(),
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

fn region_area_bounds(area: &RegionArea) -> Option<Rect> {
    let mut min_x = area.start.x;
    let mut max_x = area.start.x;
    let mut min_y = area.start.y;
    let mut max_y = area.start.y;
    let mut extend = |x: f32, y: f32| {
        if x.is_finite() && y.is_finite() {
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    };
    for seg in &area.segments {
        match seg {
            RegionSegment::Move(p) | RegionSegment::Line(p) => extend(p.x, p.y),
            RegionSegment::QuadraticBezier { p1, p2 } => {
                extend(p1.x, p1.y);
                extend(p2.x, p2.y);
            }
            RegionSegment::CubicBezier { p1, p2, p3 } => {
                if let Some(p1) = p1 {
                    extend(p1.x, p1.y);
                }
                if let Some(p2) = p2 {
                    extend(p2.x, p2.y);
                }
                extend(p3.x, p3.y);
            }
            RegionSegment::Arc { end, .. } => extend(end.x, end.y),
            RegionSegment::Close => {}
        }
    }
    let w = max_x - min_x;
    let h = max_y - min_y;
    if w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 {
        Some(Rect::new(min_x, min_y, w, h))
    } else {
        None
    }
}

fn extract_action_links(
    actions: &[Action],
    page_index: usize,
    page_origin: (f32, f32),
    host_boundary: Option<Rect>,
    document: &ofdmanager_core::Document,
    page_id_to_index: &HashMap<u64, usize>,
    out: &mut Vec<PageLinkDto>,
) {
    let (ox, oy) = host_boundary.map(|b| (b.x, b.y)).unwrap_or((0.0, 0.0));
    for action in actions {
        if action.event != ActionEvent::Click {
            continue;
        }
        let rects: Vec<RectDto> = if let Some(region) = &action.region {
            region
                .areas
                .iter()
                .filter_map(region_area_bounds)
                .map(|r| RectDto {
                    x: r.x + ox - page_origin.0,
                    y: r.y + oy - page_origin.1,
                    w: r.w,
                    h: r.h,
                })
                .collect()
        } else if let Some(b) = host_boundary {
            if b.w.is_finite() && b.h.is_finite() && b.w > 0.0 && b.h > 0.0 {
                vec![RectDto {
                    x: b.x - page_origin.0,
                    y: b.y - page_origin.1,
                    w: b.w,
                    h: b.h,
                }]
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        if rects.is_empty() {
            continue;
        }
        match &action.kind {
            ActionKind::Goto(GotoTarget::Dest(dest)) => {
                if let Some(&target_page) = page_id_to_index.get(&dest.page_id) {
                    out.push(PageLinkDto {
                        page_index,
                        rects,
                        kind: "goto",
                        target_page_index: Some(target_page),
                        uri: None,
                        attach_id: None,
                    });
                }
            }
            ActionKind::Goto(GotoTarget::Bookmark(name)) => {
                let target_page = document
                    .bookmarks
                    .iter()
                    .find(|b| b.name == *name)
                    .and_then(|b| b.dest.as_ref())
                    .and_then(|d| page_id_to_index.get(&d.page_id).copied());
                if let Some(target_page) = target_page {
                    out.push(PageLinkDto {
                        page_index,
                        rects,
                        kind: "goto",
                        target_page_index: Some(target_page),
                        uri: None,
                        attach_id: None,
                    });
                }
            }
            ActionKind::Uri(uri_action) => {
                let uri = &uri_action.uri;
                let resolved = match uri_action.base.as_deref() {
                    Some(b) if !uri.contains("://") && !b.is_empty() => {
                        format!(
                            "{}{}",
                            b.trim_end_matches('/'),
                            if uri.starts_with('/') {
                                uri.clone()
                            } else {
                                format!("/{uri}")
                            }
                        )
                    }
                    _ => uri.clone(),
                };
                if !resolved.trim().is_empty() {
                    out.push(PageLinkDto {
                        page_index,
                        rects,
                        kind: "uri",
                        target_page_index: None,
                        uri: Some(resolved),
                        attach_id: None,
                    });
                }
            }
            ActionKind::GotoAttachment(att) => {
                if !att.attach_id.trim().is_empty() {
                    out.push(PageLinkDto {
                        page_index,
                        rects,
                        kind: "gotoA",
                        target_page_index: None,
                        uri: None,
                        attach_id: Some(att.attach_id.clone()),
                    });
                }
            }
            ActionKind::Sound(_) | ActionKind::Movie(_) | ActionKind::Other(_) => {}
        }
    }
}

fn collect_object_links(
    objects: &[GraphicObject],
    page_index: usize,
    page_origin: (f32, f32),
    document: &ofdmanager_core::Document,
    page_id_to_index: &HashMap<u64, usize>,
    out: &mut Vec<PageLinkDto>,
) {
    for obj in objects {
        match obj {
            GraphicObject::Text(t) => extract_action_links(
                &t.common.actions,
                page_index,
                page_origin,
                Some(t.common.boundary),
                document,
                page_id_to_index,
                out,
            ),
            GraphicObject::Path(p) => extract_action_links(
                &p.common.actions,
                page_index,
                page_origin,
                Some(p.common.boundary),
                document,
                page_id_to_index,
                out,
            ),
            GraphicObject::Image(i) => extract_action_links(
                &i.common.actions,
                page_index,
                page_origin,
                Some(i.common.boundary),
                document,
                page_id_to_index,
                out,
            ),
            GraphicObject::Composite(c) => extract_action_links(
                &c.common.actions,
                page_index,
                page_origin,
                Some(c.common.boundary),
                document,
                page_id_to_index,
                out,
            ),
            GraphicObject::Group(children) => collect_object_links(
                children,
                page_index,
                page_origin,
                document,
                page_id_to_index,
                out,
            ),
        }
    }
}

fn extract_page_links(
    loaded: &LoadedDocument,
    page_id_to_index: &HashMap<u64, usize>,
) -> Vec<PageLinkDto> {
    let document = loaded.document();
    let mut links = Vec::new();
    for (page_index, page) in document.pages.iter().enumerate() {
        let origin = loaded
            .page_area(page_index)
            .map(|r| (r.x, r.y))
            .unwrap_or((0.0, 0.0));
        extract_action_links(
            &page.actions,
            page_index,
            origin,
            None,
            document,
            page_id_to_index,
            &mut links,
        );
        for layer in &page.layers {
            collect_object_links(
                &layer.objects,
                page_index,
                origin,
                document,
                page_id_to_index,
                &mut links,
            );
        }
        for annot in document
            .annotations
            .iter()
            .filter(|a| a.page_id == page.id && a.visible)
        {
            collect_object_links(
                &annot.objects,
                page_index,
                origin,
                document,
                page_id_to_index,
                &mut links,
            );
        }
    }
    links
}

fn page_text_to_dto(pt: &ofdmanager_core::text::PageText) -> PageTextDto {
    let mut spans = Vec::new();
    for line in &pt.lines {
        for s in &line.spans {
            spans.push(TextSpanDto {
                text: s.text.clone(),
                x: s.bbox.x,
                y: s.bbox.y,
                w: s.bbox.w,
                h: s.bbox.h,
                font_size_mm: s.font_size_mm,
                vertical: line.vertical,
            });
        }
    }
    PageTextDto {
        page_index: pt.page_index,
        width_mm: pt.width_mm,
        height_mm: pt.height_mm,
        full_text: pt.full_text.clone(),
        spans,
    }
}

fn signature_report_to_dto(report: ofdmanager_core::sign::SignatureReport) -> SignatureReportDto {
    let integrity_ok = report.integrity_ok();
    let (crypto_status, crypto_detail) = map_crypto_status(&report.crypto_status);
    let seal_crypto_status = report
        .seal_crypto_status
        .as_ref()
        .map(|s| map_crypto_status(s).0);
    let (trust_status, trust_detail) = match &report.trust_status {
        TrustStatus::TrustedByAnchor => ("trusted", None),
        TrustStatus::CertRevoked(msg) => ("certRevoked", Some(msg.clone())),
        TrustStatus::UntrustedNoAnchor => ("untrustedNoAnchor", None),
        TrustStatus::CertInvalid(msg) => ("certInvalid", Some(msg.clone())),
        TrustStatus::NoCertificate => ("noCertificate", None),
    };

    SignatureReportDto {
        id: report.id,
        signature_type: match report.sig_type {
            SignatureType::Seal => "seal",
            SignatureType::Sign => "sign",
        },
        signature_xml_path: report.signature_xml_path,
        format: match report.format {
            SignatureFormat::SesV4 => "sesV4",
            SignatureFormat::SesV1 => "sesV1",
            SignatureFormat::CmsSignedData => "cms",
            SignatureFormat::Unknown => "unknown",
        },
        provider: report.provider,
        signature_method: report.signature_method,
        signature_date_time: report.signature_date_time,
        integrity_ok,
        data_hash_ok: report.data_hash_ok,
        crypto_status,
        crypto_detail,
        seal_crypto_status,
        trust_status,
        trust_detail,
        seal_cert_authorized: report.seal_cert_authorized,
        validity_warnings: report.validity_warnings,
        uncovered_files: report.uncovered_files,
        signer_cert: report.signer_cert.map(map_cert_info_dto),
        cert_chain: report
            .cert_chain
            .into_iter()
            .map(|node| CertChainNodeDto {
                cert: map_cert_info_dto(node.cert),
                is_trust_anchor: node.is_trust_anchor,
                issuer_verified: node.issuer_verified,
                revoked_reason: node.revoked_reason,
            })
            .collect(),
        seal_info: report.seal_info.map(|s| SealMetadataDto {
            version: s.version,
            vid: s.vid,
            es_id: s.es_id,
            name: s.name,
            valid_start: s.valid_start,
            valid_end: s.valid_end,
        }),
        references: report
            .references
            .into_iter()
            .map(|reference| ReferenceReportDto {
                file_ref: reference.file_ref,
                method: reference.method,
                status: digest_status_name(reference.status),
            })
            .collect(),
    }
}

fn map_cert_info_dto(c: ofdmanager_core::sign::CertificateInfo) -> CertificateInfoDto {
    CertificateInfoDto {
        subject_cn: c.subject_cn,
        subject_org: c.subject_org,
        subject_ou: c.subject_ou,
        issuer_cn: c.issuer_cn,
        issuer_org: c.issuer_org,
        serial_hex: c.serial_hex,
        not_before: c.not_before,
        not_after: c.not_after,
        public_key_alg: c.public_key_alg,
        self_signed: c.self_signed,
        sha256_fingerprint: c.sha256_fingerprint,
        is_ca: c.is_ca,
    }
}

fn map_crypto_status(status: &CryptoStatus) -> (&'static str, Option<String>) {
    match status {
        CryptoStatus::Verified => ("verified", None),
        CryptoStatus::DataHashMismatch => ("dataHashMismatch", None),
        CryptoStatus::SignatureInvalid => ("signatureInvalid", None),
        CryptoStatus::UnsupportedAlgorithm(alg) => ("unsupportedAlgorithm", Some(alg.clone())),
        CryptoStatus::MissingSignedValue => ("missingSignedValue", None),
        CryptoStatus::MalformedSignedValue(msg) => ("malformedSignedValue", Some(msg.clone())),
    }
}

fn encode_png(bitmap: ofdmanager_core::Bitmap) -> Result<Vec<u8>, String> {
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &bitmap.rgba,
            bitmap.width,
            bitmap.height,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|error| format!("无法编码页面图像：{error}"))?;
    Ok(png)
}

#[allow(clippy::too_many_arguments)]
fn export_loaded_streaming_pdf<F>(
    loaded: &LoadedDocument,
    output: &Path,
    dpi: f32,
    quality: u8,
    searchable_text: bool,
    for_print: bool,
    page_indices: Option<Vec<usize>>,
    cancel: Option<&AtomicBool>,
    mut on_progress: F,
) -> Result<ExportResult, String>
where
    F: FnMut(usize, usize),
{
    let document = loaded.document();
    let title = document.metadata.title.clone().or_else(|| {
        loaded
            .file_path
            .file_stem()
            .map(|n| n.to_string_lossy().into_owned())
    });
    let text_layer_font = pick_report_font(&loaded.fallback_fonts);
    let opts = PdfExportOptions {
        dpi,
        jpeg_quality: quality,
        searchable_text,
        page_indices,
        include_outlines: true,
        fallback_fonts: loaded.fallback_fonts.clone(),
        text_layer_font,
        render_limits: RenderLimits {
            // Allow A3 @ 300 DPI (~17.5M px) single pages cleanly during high-DPI export.
            max_page_pixels: 36 * 1024 * 1024,
            ..RenderLimits::default()
        },
        for_print,
        title,
    };

    let mut summary_out = None;
    let file_size = atomic_write(output, |file| {
        let mut writer = BufWriter::new(file);
        let summary = export_streaming_pdf(document, &opts, &mut writer, cancel, |p| {
            on_progress(p.current, p.total);
        })
        .map_err(|e| match e {
            PdfError::Cancelled => "导出已取消".to_string(),
            other => format!("PDF 导出失败：{other}"),
        })?;
        summary_out = Some(summary);
        Ok(())
    })?;

    let summary = summary_out.ok_or_else(|| "PDF 导出未返回结果".to_string())?;
    Ok(ExportResult {
        path: output.to_string_lossy().into_owned(),
        page_count: summary.page_count,
        file_size,
        dpi: summary.dpi,
        searchable: summary.searchable,
        mode: if summary.searchable {
            "searchable"
        } else {
            "image"
        }
        .into(),
    })
}

/// Retained `printpdf`-backed pure image PDF exporter (backward compatibility).
fn export_loaded_image_pdf_printpdf<F>(
    loaded: Arc<LoadedDocument>,
    output: PathBuf,
    requested_dpi: f32,
    mut on_progress: F,
    job_id: &str,
) -> Result<ExportResult, String>
where
    F: FnMut(ExportProgress),
{
    let document = loaded.document();
    if document.pages.is_empty() {
        return Err("OFD 文档不包含任何页面".to_string());
    }

    let dpi = constrained_export_dpi(document, requested_dpi)?;
    let title = document
        .metadata
        .title
        .as_deref()
        .or_else(|| loaded.file_path.file_stem().and_then(|name| name.to_str()))
        .unwrap_or("OFD document");
    let mut pdf = PdfDocument::new(title);
    let options = RenderOptions {
        fallback_fonts: loaded.fallback_fonts.clone(),
        ..Default::default()
    };
    let mut renderer = RenderSession::new(document, options);
    let total = document.pages.len();
    let mut pages = Vec::with_capacity(total);

    for (index, _page) in document.pages.iter().enumerate() {
        let area = loaded.page_area(index)?;
        let bitmap = renderer
            .render_page(index, dpi)
            .map_err(|error| format!("无法渲染第 {} 页：{error}", index + 1))?;
        let scale_x = (area.w * dpi / MM_PER_INCH) / bitmap.width as f32;
        let scale_y = (area.h * dpi / MM_PER_INCH) / bitmap.height as f32;
        let image = RawImage {
            pixels: RawImageData::U8(rgba_to_rgb(&bitmap.rgba)),
            width: bitmap.width as usize,
            height: bitmap.height as usize,
            data_format: RawImageFormat::RGB8,
            tag: Vec::new(),
        };
        let image_id = pdf.add_image(&image);
        pages.push(PdfPage::new(
            Mm(area.w),
            Mm(area.h),
            vec![Op::UseXobject {
                id: image_id,
                transform: XObjectTransform {
                    scale_x: Some(scale_x),
                    scale_y: Some(scale_y),
                    dpi: Some(dpi),
                    ..Default::default()
                },
            }],
        ));
        on_progress(ExportProgress {
            job_id: job_id.to_string(),
            current: index + 1,
            total,
        });
    }

    pdf.with_pages(pages);
    let save_options = PdfSaveOptions {
        image_optimization: Some(ImageOptimizationOptions {
            quality: Some(0.94),
            max_image_size: None,
            auto_optimize: Some(false),
            format: Some(ImageCompression::Jpeg),
            ..Default::default()
        }),
        ..Default::default()
    };
    let file_size = write_pdf_atomic(&output, &pdf, &save_options)?;

    Ok(ExportResult {
        path: output.to_string_lossy().into_owned(),
        page_count: total,
        file_size,
        dpi,
        searchable: false,
        mode: "image-printpdf".into(),
    })
}

fn write_pdf_atomic(
    path: &Path,
    pdf: &PdfDocument,
    options: &PdfSaveOptions,
) -> Result<u64, String> {
    atomic_write(path, |file| {
        pdf.save_writer(file, options, &mut Vec::new());
        Ok(())
    })
}

fn atomic_write<F>(path: &Path, writer: F) -> Result<u64, String>
where
    F: FnOnce(&mut File) -> Result<(), String>,
{
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let counter = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temporary = parent.join(format!(
        ".ofd-manager-{}-{}.tmp",
        std::process::id(),
        counter
    ));
    let write_result = (|| {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)
            .map_err(|error| format!("无法创建临时输出文件：{error}"))?;
        writer(&mut file)?;
        file.sync_all()
            .map_err(|error| format!("写入输出文件失败：{error}"))?;
        let size = file
            .metadata()
            .map_err(|error| format!("无法检查输出文件大小：{error}"))?
            .len();
        Ok::<_, String>(size)
    })();

    let size = match write_result {
        Ok(size) => size,
        Err(error) => {
            let _ = std::fs::remove_file(&temporary);
            return Err(error);
        }
    };

    #[cfg(windows)]
    if path.exists() {
        std::fs::remove_file(path).map_err(|error| format!("无法覆盖已有文件：{error}"))?;
    }
    if let Err(error) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("无法完成目标文件保存：{error}"));
    }
    Ok(size)
}

fn resolve_conflict_path(target: &Path, policy: &str) -> Option<PathBuf> {
    if !target.exists() || policy == "overwrite" {
        return Some(target.to_path_buf());
    }
    if policy == "skip" {
        return None;
    }
    // "rename" (default): stem (1).pdf, stem (2).pdf, ...
    let stem = target
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "document".into());
    let ext = target
        .extension()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "pdf".into());
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    for n in 1..=9999 {
        let candidate = parent.join(format!("{stem} ({n}).{ext}"));
        if !candidate.exists() {
            return Some(candidate);
        }
    }
    Some(target.to_path_buf())
}

fn constrained_export_dpi(
    document: &ofdmanager_core::Document,
    requested: f32,
) -> Result<f32, String> {
    let total_area = document.pages.iter().try_fold(0.0_f64, |sum, page| {
        let area = page
            .area
            .unwrap_or(document.page_area)
            .render_box()
            .ok_or_else(|| "文档包含缺少物理尺寸的页面".to_string())?;
        Ok::<_, String>(sum + f64::from(area.w) * f64::from(area.h))
    })?;
    let pixels = total_area * f64::from(requested / MM_PER_INCH).powi(2);
    if pixels <= MAX_PRINTPDF_EXPORT_PIXELS {
        return Ok(requested);
    }

    let constrained = f64::from(requested) * (MAX_PRINTPDF_EXPORT_PIXELS / pixels).sqrt();
    if constrained < 96.0 {
        return Err("文档总像素超过 printpdf 兼容模式上限，请改用流式导出模式".to_string());
    }
    Ok((constrained as f32).floor())
}

fn batch_pdf_path(input: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .map(|name| name.to_string_lossy())
        .unwrap_or_else(|| std::borrow::Cow::Borrowed("document"));
    input.with_file_name(format!("{stem}.pdf"))
}

fn normalized_pdf_path(path: PathBuf) -> PathBuf {
    normalized_extension_path(path, "pdf")
}

fn normalized_extension_path(mut path: PathBuf, ext: &str) -> PathBuf {
    if !path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case(ext))
    {
        path.set_extension(ext);
    }
    path
}

fn rgba_to_rgb(rgba: &[u8]) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(rgba.len() / 4 * 3);
    for pixel in rgba.as_chunks::<4>().0 {
        rgb.extend_from_slice(&pixel[..3]);
    }
    rgb
}

fn digest_status_name(status: DigestStatus) -> &'static str {
    match status {
        DigestStatus::Ok => "ok",
        DigestStatus::Mismatch => "mismatch",
        DigestStatus::FileMissing => "fileMissing",
        DigestStatus::ResourceLimit => "resourceLimit",
        DigestStatus::ReadError => "readError",
        DigestStatus::UnsupportedMethod => "unsupportedMethod",
        DigestStatus::BadCheckValue => "badCheckValue",
    }
}

/// Font loading priority:
/// 1. Local OS fonts matching the OFD's exact declared `FamilyName`/`FontName`
///    (so Windows/macOS local exact fonts like SimSun/SimHei always win).
/// 2. Bundled SIL OFL 1.1 Noto SC fallback fonts.
/// 3. Common local CJK system fonts.
fn face_source_path(database: &fontdb::Database, id: fontdb::ID) -> Option<PathBuf> {
    match &database.face(id)?.source {
        fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => Some(path.clone()),
        fontdb::Source::Binary(_) => None,
    }
}

fn load_system_face(
    database: &fontdb::Database,
    id: fontdb::ID,
    seen_faces: &mut HashSet<fontdb::ID>,
    seen_files: &mut HashSet<PathBuf>,
    fonts: &mut Vec<Arc<Vec<u8>>>,
    font_bytes: &mut u64,
) {
    if !seen_faces.insert(id) {
        return;
    }
    // `.ttc` font collections (e.g. macOS Songti.ttc = 64 MB) contain
    // multiple families and weights in one file; load each file once.
    if let Some(path) = face_source_path(database, id) {
        if !seen_files.insert(path) {
            return;
        }
    }
    let data = database
        .with_face_data(id, |data, _| {
            fallback_font_fits(fonts.len(), *font_bytes, data.len()).then(|| data.to_vec())
        })
        .flatten();
    if let Some(data) = data {
        push_fallback_font(fonts, font_bytes, data);
    }
}

fn load_fallback_fonts(
    document: &ofdmanager_core::Document,
    resource_dir: Option<&Path>,
) -> Vec<Arc<Vec<u8>>> {
    let mut fonts: Vec<Arc<Vec<u8>>> = Vec::new();
    let mut font_bytes = 0u64;

    let mut database = fontdb::Database::new();
    database.load_system_fonts();

    let mut queried = HashSet::new();
    let mut seen_faces = HashSet::new();
    let mut seen_files = HashSet::new();

    // 1. Exact declared families from local OS first.
    let declared_names = document.resources.fonts.iter().flat_map(|font| {
        font.family_name
            .as_deref()
            .into_iter()
            .chain(std::iter::once(font.font_name.as_str()))
    });
    for family in declared_names {
        let key = family.trim().to_lowercase();
        if key.is_empty() || !queried.insert(key) {
            continue;
        }
        if queried.len() > MAX_FONT_FAMILY_QUERIES {
            break;
        }
        for weight in [fontdb::Weight::NORMAL, fontdb::Weight::BOLD] {
            if let Some(id) = database.query(&fontdb::Query {
                families: &[fontdb::Family::Name(family)],
                weight,
                ..Default::default()
            }) {
                load_system_face(
                    &database,
                    id,
                    &mut seen_faces,
                    &mut seen_files,
                    &mut fonts,
                    &mut font_bytes,
                );
            }
        }
    }

    // 2. Bundled SIL OFL 1.1 fonts (cached once across documents).
    let bundled = BUNDLED_FONTS
        .get_or_init(|| load_bundled_fonts(resource_dir))
        .clone();
    for font in bundled {
        if fallback_font_fits(fonts.len(), font_bytes, font.len()) {
            font_bytes += font.len() as u64;
            fonts.push(font);
        }
    }

    // 3. Common system CJK fallback families (file-deduplicated).
    let common_families = [
        "Songti SC",
        "STSong",
        "SimSun",
        "STKaiti",
        "Kaiti SC",
        "STFangsong",
        "Fangsong SC",
        "PingFang SC",
        "Heiti SC",
        "STHeiti",
        "Microsoft YaHei",
        "Noto Serif SC",
        "Noto Sans SC",
        "Noto Sans CJK SC",
        "Noto Serif CJK SC",
        "Source Han Sans SC",
        "Source Han Serif SC",
        "WenQuanYi Micro Hei",
        "Arial Unicode MS",
    ];
    for family in common_families {
        let key = family.trim().to_lowercase();
        if !queried.insert(key) {
            continue;
        }
        if queried.len() > MAX_FONT_FAMILY_QUERIES {
            break;
        }
        for weight in [fontdb::Weight::NORMAL, fontdb::Weight::BOLD] {
            if let Some(id) = database.query(&fontdb::Query {
                families: &[fontdb::Family::Name(family)],
                weight,
                ..Default::default()
            }) {
                load_system_face(
                    &database,
                    id,
                    &mut seen_faces,
                    &mut seen_files,
                    &mut fonts,
                    &mut font_bytes,
                );
            }
        }
    }
    fonts
}

fn load_bundled_fonts(resource_dir: Option<&Path>) -> Vec<Arc<Vec<u8>>> {
    let mut fonts = Vec::new();
    let mut font_bytes = 0u64;
    let manifest_dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../crates/ofd-core/assets/fonts");
    let directories = resource_dir
        .map(|path| path.join("fonts"))
        .into_iter()
        .chain(std::iter::once(manifest_dir));
    for directory in directories {
        for name in ofdmanager_core::fonts::BUNDLED_OFL_FONTS {
            let Ok(data) = std::fs::read(directory.join(name)) else {
                continue;
            };
            if fonts
                .iter()
                .any(|font: &Arc<Vec<u8>>| font.as_ref().as_slice() == data.as_slice())
            {
                continue;
            }
            push_fallback_font(&mut fonts, &mut font_bytes, data);
        }
        if !fonts.is_empty() {
            break;
        }
    }
    fonts
}

fn pick_report_font(fallback_fonts: &[Arc<Vec<u8>>]) -> Option<Arc<Vec<u8>>> {
    if let Some(bundled) = BUNDLED_FONTS.get() {
        if let Some(first) = bundled.first() {
            return Some(first.clone());
        }
    }
    fallback_fonts.first().cloned()
}

fn fallback_font_fits(font_count: usize, total: u64, data_len: usize) -> bool {
    let Ok(bytes) = u64::try_from(data_len) else {
        return false;
    };
    font_count < MAX_FALLBACK_FONT_FACES
        && total
            .checked_add(bytes)
            .is_some_and(|next| next <= MAX_FALLBACK_FONT_BYTES)
}

fn push_fallback_font(fonts: &mut Vec<Arc<Vec<u8>>>, total: &mut u64, data: Vec<u8>) {
    if !fallback_font_fits(fonts.len(), *total, data.len()) {
        return;
    }
    let Ok(bytes) = u64::try_from(data.len()) else {
        return;
    };
    *total += bytes;
    fonts.push(Arc::new(data));
}

fn utc_now_string() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Civil date from Unix timestamp (Howard Hinnant algorithm, zero extra deps).
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let h = rem / 3600;
    let m = (rem % 3600) / 60;
    let s = rem % 60;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = if mo <= 2 { y + 1 } else { y };
    format!("{yr:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

fn build_app_menu(app: &tauri::AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    let file_menu = SubmenuBuilder::new(app, "文件")
        .item(
            &MenuItemBuilder::with_id("file-open", "打开 OFD…")
                .accelerator("CmdOrCtrl+O")
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("file-export", "导出 PDF / 图片…")
                .accelerator("CmdOrCtrl+E")
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("file-batch", "批量转换队列…")
                .accelerator("CmdOrCtrl+Shift+B")
                .build(app)?,
        )
        .separator()
        .item(
            &MenuItemBuilder::with_id("file-print", "打印…")
                .accelerator("CmdOrCtrl+P")
                .build(app)?,
        )
        .separator()
        .item(
            &MenuItemBuilder::with_id("file-close", "关闭文档")
                .accelerator("CmdOrCtrl+W")
                .build(app)?,
        )
        .build()?;

    let edit_menu = SubmenuBuilder::new(app, "编辑")
        .item(&PredefinedMenuItem::copy(app, Some("复制"))?)
        .item(&PredefinedMenuItem::select_all(app, Some("全选"))?)
        .separator()
        .item(
            &MenuItemBuilder::with_id("edit-find", "在文档中查找…")
                .accelerator("CmdOrCtrl+F")
                .build(app)?,
        )
        .build()?;

    let view_menu = SubmenuBuilder::new(app, "视图")
        .item(
            &MenuItemBuilder::with_id("view-zoom-in", "放大")
                .accelerator("CmdOrCtrl+=")
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("view-zoom-out", "缩小")
                .accelerator("CmdOrCtrl+-")
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("view-actual-size", "实际大小 (100%)")
                .accelerator("CmdOrCtrl+0")
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("view-fit-page", "适应页面")
                .accelerator("CmdOrCtrl+9")
                .build(app)?,
        )
        .item(&MenuItemBuilder::with_id("view-fit-width", "适应页宽").build(app)?)
        .separator()
        .item(&MenuItemBuilder::with_id("view-toggle-sidebar", "切换导航栏").build(app)?)
        .item(&MenuItemBuilder::with_id("view-toggle-inspector", "切换检查器").build(app)?)
        .build()?;

    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut builder = MenuBuilder::new(app);
    #[cfg(target_os = "macos")]
    {
        let app_menu = SubmenuBuilder::new(app, "OFD Manager")
            .about(None)
            .separator()
            .services()
            .separator()
            .hide()
            .hide_others()
            .show_all()
            .separator()
            .quit()
            .build()?;
        builder = builder.item(&app_menu);
    }

    builder
        .item(&file_menu)
        .item(&edit_menu)
        .item(&view_menu)
        .build()
}

#[tauri::command]
fn save_attachment(
    attachment_id: String,
    dest_path: String,
    state: State<'_, AppState>,
) -> Result<u64, String> {
    let loaded = current_document(state.inner())?;
    let trimmed = dest_path.trim();
    if trimmed.is_empty() {
        return Err("保存路径不能为空".to_string());
    }
    let attachment = loaded
        .document()
        .attachments
        .iter()
        .find(|a| a.id == attachment_id)
        .or_else(|| {
            loaded
                .document()
                .attachments
                .iter()
                .find(|a| a.name == attachment_id)
        })
        .ok_or_else(|| format!("未找到附件 {attachment_id}"))?;
    atomic_write(Path::new(trimmed), |file| {
        file.write_all(&attachment.data)
            .map_err(|error| format!("写入附件内容失败：{error}"))
    })
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://"))
        || trimmed.chars().any(char::is_control)
    {
        return Err("仅允许打开合法的 http:// 或 https:// 链接".to_string());
    }
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg("--").arg(trimmed);
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("rundll32.exe");
        c.arg("url.dll,FileProtocolHandler").arg(trimmed);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(trimmed);
        c
    };
    cmd.spawn()
        .map_err(|err| format!("无法打开外部链接 {trimmed}: {err}"))?;
    Ok(())
}

#[tauri::command]
fn open_path(path: String) -> Result<(), String> {
    let canonical = canonicalize_existing_path(&path)?;
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg("--").arg(&canonical);
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("explorer.exe");
        c.arg(&canonical);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(&canonical);
        c
    };
    cmd.spawn()
        .map_err(|err| format!("无法打开路径 {}: {err}", canonical.display()))?;
    Ok(())
}

#[tauri::command]
fn reveal_item_in_dir(path: String) -> Result<(), String> {
    let canonical = canonicalize_existing_path(&path)?;
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg("-R").arg("--").arg(&canonical);
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("explorer.exe");
        c.arg(format!("/select,{}", canonical.display()));
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let target = if canonical.is_dir() {
            canonical.as_path()
        } else {
            canonical.parent().unwrap_or(canonical.as_path())
        };
        let mut c = std::process::Command::new("xdg-open");
        c.arg(target);
        c
    };
    cmd.spawn()
        .map_err(|err| format!("无法在文件夹中显示 {}: {err}", canonical.display()))?;
    Ok(())
}

fn canonicalize_existing_path(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("路径不能为空".into());
    }
    let path = PathBuf::from(trimmed);
    if !path.exists() {
        return Err(format!("文件或目录不存在: {}", path.display()));
    }
    std::fs::canonicalize(&path).map_err(|err| format!("无法解析路径 {}: {err}", path.display()))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::new())
        .setup(|app| {
            let menu = build_app_menu(app.handle())?;
            app.set_menu(menu)?;
            // Non-blocking background auto-sync of official national roots,
            // application CAs, and CRLs when due (>24h or first launch).
            if let Ok(dir) = trust_store_dir(app.handle()) {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn_blocking(move || {
                    if trust_store::needs_auto_sync(
                        &dir,
                        trust_store::DEFAULT_AUTO_SYNC_INTERVAL_SECS,
                    ) {
                        if let Ok(summary) = trust_store::sync_official_trust_store(
                            &dir,
                            &trust_store::SyncRequest::default(),
                        ) {
                            let _ = handle.emit("trust-store-synced", &summary);
                        }
                    }
                });
            }
            Ok(())
        })
        .on_menu_event(|app, event| {
            let _ = app.emit("menu-action", event.id().as_ref());
        })
        .invoke_handler(tauri::generate_handler![
            open_document,
            open_launch_document,
            select_document_view,
            close_document,
            render_page,
            get_page_text,
            search_document,
            verify_document,
            export_verification_report,
            list_trust_anchors,
            import_trust_anchors,
            toggle_trust_anchor,
            remove_trust_anchor,
            list_crls,
            import_crls,
            toggle_crl,
            remove_crl,
            get_trust_sync_state,
            set_trust_auto_sync,
            sync_trust_store,
            export_pdf,
            cancel_export,
            print_document,
            start_batch_export,
            save_attachment,
            open_external_url,
            open_path,
            reveal_item_in_dir,
        ])
        .build(tauri::generate_context!())
        .expect("failed to build OFD Manager");

    app.run(|_app, _event| {
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Opened { urls } = _event {
            if let Some(path) = urls
                .iter()
                .filter_map(|url| url.to_file_path().ok())
                .find(|path| {
                    path.extension()
                        .and_then(|extension| extension.to_str())
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("ofd"))
                })
            {
                if let Ok(mut launch_path) = _app.state::<AppState>().launch_path.lock() {
                    *launch_path = Some(path.clone());
                }
                let _ = _app.emit("open-document-request", path.to_string_lossy().into_owned());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdf_path_is_normalized_without_changing_existing_extension_case() {
        assert_eq!(
            normalized_pdf_path(PathBuf::from("/tmp/invoice")),
            PathBuf::from("/tmp/invoice.pdf")
        );
        assert_eq!(
            normalized_pdf_path(PathBuf::from("/tmp/invoice.PDF")),
            PathBuf::from("/tmp/invoice.PDF")
        );
    }

    #[test]
    fn batch_pdf_path_uses_the_source_stem() {
        assert_eq!(
            batch_pdf_path(Path::new("/tmp/invoice.OFD")),
            PathBuf::from("/tmp/invoice.pdf")
        );
    }

    #[test]
    fn opaque_rgba_is_compacted_for_pdf_images() {
        assert_eq!(
            rgba_to_rgb(&[1, 2, 3, 255, 4, 5, 6, 255]),
            vec![1, 2, 3, 4, 5, 6]
        );
    }

    #[test]
    fn fixture_exports_to_a_readable_image_pdf() {
        struct Cleanup(PathBuf);

        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }

        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/helloworld.ofd");
        let output =
            std::env::temp_dir().join(format!("ofd-manager-export-{}.pdf", std::process::id()));
        let _cleanup = Cleanup(output.clone());
        let loaded = Arc::new(load_document(fixture, None).unwrap());
        let mut progress = Vec::new();
        let result = export_loaded_image_pdf_printpdf(
            loaded,
            output.clone(),
            96.0,
            |event| {
                progress.push((event.current, event.total));
            },
            "test-job",
        )
        .unwrap();

        let bytes = std::fs::read(output).unwrap();
        let parsed = PdfDocument::parse(
            &bytes,
            &printpdf::PdfParseOptions::default(),
            &mut Vec::new(),
        )
        .unwrap();
        assert_eq!(result.page_count, 1);
        assert_eq!(parsed.pages.len(), 1);
        assert_eq!(progress, vec![(1, 1)]);
    }

    #[test]
    fn fixture_exports_to_streaming_searchable_pdf() {
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }

        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/invoice-like.ofd");
        let output =
            std::env::temp_dir().join(format!("ofd-manager-searchable-{}.pdf", std::process::id()));
        let _cleanup = Cleanup(output.clone());
        let loaded = load_document(fixture, None).unwrap();
        let res = export_loaded_streaming_pdf(
            &loaded,
            &output,
            150.0,
            90,
            true,
            false,
            None,
            None,
            |_, _| {},
        )
        .unwrap();
        assert_eq!(res.page_count, 1);
        assert!(res.searchable);
        let bytes = std::fs::read(&output).unwrap();
        assert!(bytes.starts_with(b"%PDF-"));
    }
}
