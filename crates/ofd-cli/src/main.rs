//! `ofd-cli` — inspect, extract text, render, convert, and verify OFD files.

use std::fs::File;
use std::io::{BufWriter, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use ofdmanager_core::fonts::FontResolutionKind;
use ofdmanager_core::sign::{SignatureFormat, TrustStatus};
use ofdmanager_pdf::{
    export_pdf, export_verification_report_json, export_verification_report_pdf, parse_page_range,
    PdfExportOptions, VerificationReportMeta,
};
use serde::Serialize;

const MAX_FONT_FAMILY_QUERIES: usize = 4096;
const MAX_FALLBACK_FONT_FACES: usize = 256;
const MAX_FALLBACK_FONT_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Parser)]
#[command(
    name = "ofd-cli",
    version,
    about = "Inspect, render, search, convert, and verify OFD (GB/T 33190-2016) documents"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Inspect OFD metadata, page sizes, fonts, signatures, versions, extensions, and parse warnings
    Info {
        /// Path to the input .ofd file
        input: PathBuf,
        /// 0-based DocBody document index (default 0)
        #[arg(long, default_value_t = 0)]
        doc: usize,
        /// Optional historical version ID from DocBody/Versions (GB/T 33190 Ch 19)
        #[arg(long)]
        version: Option<String>,
        /// Emit machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Extract text in visual reading order (optionally with mm bounding boxes)
    Text {
        /// Path to the input .ofd file
        input: PathBuf,
        /// 0-based DocBody document index (default 0)
        #[arg(long, default_value_t = 0)]
        doc: usize,
        /// Optional historical version ID from DocBody/Versions
        #[arg(long)]
        version: Option<String>,
        /// Optional 0-based page index (omit for all pages)
        #[arg(long)]
        page: Option<usize>,
        /// Emit structured JSON including line bounding boxes
        #[arg(long)]
        json: bool,
    },
    /// Render a single page to a PNG image
    Render {
        /// Path to the input .ofd file
        input: PathBuf,
        /// Path to the output .png file
        output: PathBuf,
        /// 0-based DocBody document index (default 0)
        #[arg(long, default_value_t = 0)]
        doc: usize,
        /// Optional historical version ID from DocBody/Versions
        #[arg(long)]
        version: Option<String>,
        /// Rasterization DPI (default 144)
        #[arg(long, default_value_t = 144.0)]
        dpi: f32,
        /// 0-based page index (default 0)
        #[arg(long, default_value_t = 0)]
        page: usize,
        /// Optional crop rectangle in device pixels: x,y,width,height
        #[arg(long)]
        region: Option<String>,
        /// Optional non-standard text stem darkening factor (default 0.0)
        #[arg(long, default_value_t = ofdmanager_core::render::DEFAULT_STEM_DARKENING)]
        stem: f32,
        /// Render in print mode (exclude annotations marked Print="false")
        #[arg(long)]
        for_print: bool,
        /// Fail on parse warnings or missing resources
        #[arg(long)]
        strict: bool,
    },
    /// Convert an OFD document to a searchable or image-only PDF
    Convert {
        /// Path to the input .ofd file
        input: PathBuf,
        /// Path to the output .pdf file
        output: PathBuf,
        /// 0-based DocBody document index (default 0)
        #[arg(long, default_value_t = 0)]
        doc: usize,
        /// Optional historical version ID from DocBody/Versions
        #[arg(long)]
        version: Option<String>,
        /// Rasterization DPI (72..=600, default 300)
        #[arg(long, default_value_t = 300.0)]
        dpi: f32,
        /// JPEG quality (60..=100, default 92)
        #[arg(long, default_value_t = 92)]
        quality: u8,
        /// Optional 1-based page range, e.g. "1-3, 5"
        #[arg(long)]
        pages: Option<String>,
        /// Disable the invisible searchable text layer (emit pure image PDF)
        #[arg(long)]
        image_only: bool,
    },
    /// Verify protected-file digests, Signature.xml binding, and SM2/RSA/SES/CMS signatures
    Verify {
        /// Path to the input .ofd file
        input: PathBuf,
        /// Optional trusted CA certificate file(s) in PEM, DER, or PKCS#7 (.p7b/.p7c) format (repeatable)
        #[arg(long = "ca")]
        ca_files: Vec<PathBuf>,
        /// Optional directory of trusted CA certificates and CRLs (.pem/.crt/.cer/.der/.p7b/.p7c/.crl), repeatable (also honors OFD_TRUST_STORE)
        #[arg(long = "ca-dir")]
        ca_dirs: Vec<PathBuf>,
        /// Optional X.509 Certificate Revocation List (.crl) file(s) in DER or PEM format (repeatable)
        #[arg(long = "crl")]
        crl_files: Vec<PathBuf>,
        /// Disable compiled-in national root CAs (NRCAC / China Tax) and persistent synced trust store
        #[arg(long)]
        no_builtin_roots: bool,
        /// Emit machine-readable JSON
        #[arg(long)]
        json: bool,
        /// Optional path to write an audit-ready PDF verification report
        #[arg(long)]
        report: Option<PathBuf>,
    },
    /// Manage and synchronize official national root CAs, operating CAs, and CRLs
    Trust {
        #[command(subcommand)]
        action: TrustCommands,
    },
}

#[derive(Subcommand)]
enum TrustCommands {
    /// Synchronize official root CAs, operating CAs, and/or CRLs from rootca.gov.cn & chinatax.gov.cn
    Sync {
        /// Synchronize official national root CAs
        #[arg(long)]
        roots: bool,
        /// Synchronize official operating / application CAs (yyCAzs)
        #[arg(long)]
        app_cas: bool,
        /// Synchronize official X.509 Certificate Revocation Lists (zszxlb)
        #[arg(long)]
        crls: bool,
        /// Force re-downloading already synced operating CAs
        #[arg(long)]
        force: bool,
        /// Override trust store directory (defaults to OFD_TRUST_STORE or platform app data dir)
        #[arg(long)]
        store_dir: Option<PathBuf>,
        /// Emit machine-readable JSON summary
        #[arg(long)]
        json: bool,
    },
    /// List compiled-in national roots, synced/imported CAs, and CRLs
    List {
        /// Override trust store directory
        #[arg(long)]
        store_dir: Option<PathBuf>,
        /// Emit machine-readable JSON
        #[arg(long)]
        json: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Commands::Info {
            input,
            doc,
            version,
            json,
        } => cmd_info(&input, doc, version.as_deref(), json),
        Commands::Text {
            input,
            doc,
            version,
            page,
            json,
        } => cmd_text(&input, doc, version.as_deref(), page, json),
        Commands::Render {
            input,
            output,
            doc,
            version,
            dpi,
            page,
            region,
            stem,
            for_print,
            strict,
        } => cmd_render(
            &input,
            &output,
            doc,
            version.as_deref(),
            dpi,
            page,
            region.as_deref(),
            stem,
            for_print,
            strict,
        ),
        Commands::Convert {
            input,
            output,
            doc,
            version,
            dpi,
            quality,
            pages,
            image_only,
        } => cmd_convert(
            &input,
            &output,
            doc,
            version.as_deref(),
            dpi,
            quality,
            pages.as_deref(),
            image_only,
        ),
        Commands::Verify {
            input,
            ca_files,
            ca_dirs,
            crl_files,
            no_builtin_roots,
            json,
            report,
        } => cmd_verify(
            &input,
            &ca_files,
            &ca_dirs,
            &crl_files,
            !no_builtin_roots,
            json,
            report.as_deref(),
        ),
        Commands::Trust { action } => cmd_trust(action),
    };

    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InfoJson {
    file: String,
    version: Option<String>,
    doc_type: Option<String>,
    document_count: usize,
    doc_index: usize,
    selected_version: Option<String>,
    page_count: usize,
    title: Option<String>,
    author: Option<String>,
    subject: Option<String>,
    abstract_text: Option<String>,
    creator: Option<String>,
    creation_date: Option<String>,
    mod_date: Option<String>,
    keywords: Vec<String>,
    custom_datas: Vec<(String, String)>,
    signature_count: usize,
    seal_count: usize,
    annotation_count: usize,
    attachment_count: usize,
    custom_tag_count: usize,
    extension_count: usize,
    version_count: usize,
    attachments: Vec<AttachmentInfoJson>,
    custom_tags: Vec<CustomTagInfoJson>,
    extensions: Vec<ExtensionInfoJson>,
    versions: Vec<VersionInfoJson>,
    permissions: Option<PermissionsInfoJson>,
    v_preferences: Option<VPreferencesInfoJson>,
    warnings: Vec<String>,
    fonts: Vec<FontInfoJson>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExtensionInfoJson {
    app_name: String,
    company: Option<String>,
    app_version: Option<String>,
    date: Option<String>,
    ref_id: u64,
    property_count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VersionInfoJson {
    id: String,
    index: i32,
    current: bool,
    version: Option<String>,
    name: Option<String>,
    creation_date: Option<String>,
    doc_root: Option<String>,
    file_count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AttachmentInfoJson {
    id: String,
    name: String,
    format: Option<String>,
    size_bytes: usize,
    visible: bool,
    usage: String,
    file_loc: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CustomTagInfoJson {
    namespace: String,
    schema_loc: Option<String>,
    file_loc: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PermissionsInfoJson {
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VPreferencesInfoJson {
    page_mode: Option<String>,
    page_layout: Option<String>,
    tab_display: Option<String>,
    hide_toolbar: bool,
    hide_menubar: bool,
    hide_window_ui: bool,
    zoom_mode: Option<String>,
    zoom: Option<f32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FontInfoJson {
    id: u64,
    declared_family: String,
    resolution: String,
}

struct SelectedDocument {
    version: Option<String>,
    doc_type: Option<String>,
    document_count: usize,
    doc: ofdmanager_core::Document,
}

fn load_selected_document(
    bytes: Vec<u8>,
    doc_index: usize,
    version_id: Option<&str>,
) -> Result<SelectedDocument, Box<dyn std::error::Error>> {
    let pkg = ofdmanager_core::open(bytes.clone())?;
    let document_count = pkg.documents.len();
    let version = pkg.version;
    let doc_type = pkg.doc_type;
    if let Some(vid) = version_id {
        let doc = ofdmanager_core::open_version(bytes, doc_index, vid)?;
        return Ok(SelectedDocument {
            version,
            doc_type,
            document_count,
            doc,
        });
    }
    let doc = pkg.documents.into_iter().nth(doc_index).ok_or_else(|| {
        format!("OFD package has {document_count} document(s); index {doc_index} is out of range")
    })?;
    Ok(SelectedDocument {
        version,
        doc_type,
        document_count,
        doc,
    })
}

fn cmd_info(
    input: &Path,
    doc_index: usize,
    version_id: Option<&str>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let bytes = read_ofd(input)?;
    let SelectedDocument {
        version: pkg_version,
        doc_type,
        document_count,
        doc,
    } = load_selected_document(bytes, doc_index, version_id)?;

    let fallback = load_fallback_fonts(&doc);
    let mut resolver =
        ofdmanager_core::fonts::FontResolver::with_bundled(&doc.resources.fonts, &fallback);
    let font_infos: Vec<FontInfoJson> = resolver
        .inspect_fonts(&doc.resources.fonts)
        .into_iter()
        .map(|fi| FontInfoJson {
            id: fi.font_id,
            declared_family: fi.declared_family,
            resolution: match fi.kind {
                FontResolutionKind::Embedded => "embedded".into(),
                FontResolutionKind::ExactDeclared => "local-exact".into(),
                FontResolutionKind::Substituted { resolved_family } => {
                    format!("substituted:{resolved_family}")
                }
                FontResolutionKind::Missing => "missing".into(),
            },
        })
        .collect();

    if json {
        let payload = InfoJson {
            file: input.display().to_string(),
            version: pkg_version,
            doc_type,
            document_count,
            doc_index,
            selected_version: version_id.map(str::to_string),
            page_count: doc.pages.len(),
            title: doc.metadata.title.clone(),
            author: doc.metadata.author.clone(),
            subject: doc.metadata.subject.clone(),
            abstract_text: doc.metadata.abstract_text.clone(),
            creator: doc.metadata.creator.clone(),
            creation_date: doc.metadata.creation_date.clone(),
            mod_date: doc.metadata.mod_date.clone(),
            keywords: doc.metadata.keywords.clone(),
            custom_datas: doc.metadata.custom_datas.clone(),
            signature_count: doc.signatures.len(),
            seal_count: doc.seals.len(),
            annotation_count: doc.annotations.len(),
            attachment_count: doc.attachments.len(),
            custom_tag_count: doc.custom_tags.len(),
            extension_count: doc.extensions.len(),
            version_count: doc.versions.len(),
            attachments: doc
                .attachments
                .iter()
                .map(|a| AttachmentInfoJson {
                    id: a.id.clone(),
                    name: a.name.clone(),
                    format: a.format.clone(),
                    size_bytes: a.data.len(),
                    visible: a.visible,
                    usage: a.usage.clone(),
                    file_loc: a.file_loc.clone(),
                })
                .collect(),
            custom_tags: doc
                .custom_tags
                .iter()
                .map(|t| CustomTagInfoJson {
                    namespace: t.namespace.clone(),
                    schema_loc: t.schema_loc.clone(),
                    file_loc: t.file_loc.clone(),
                })
                .collect(),
            extensions: doc
                .extensions
                .iter()
                .map(|e| ExtensionInfoJson {
                    app_name: e.app_name.clone(),
                    company: e.company.clone(),
                    app_version: e.app_version.clone(),
                    date: e.date.clone(),
                    ref_id: e.ref_id,
                    property_count: e.properties.len(),
                })
                .collect(),
            versions: doc
                .versions
                .iter()
                .map(|v| VersionInfoJson {
                    id: v.id.clone(),
                    index: v.index,
                    current: v.current,
                    version: v.version.clone(),
                    name: v.name.clone(),
                    creation_date: v.creation_date.clone(),
                    doc_root: v.doc_root.clone(),
                    file_count: v.file_list.len(),
                })
                .collect(),
            permissions: doc.permissions.as_ref().map(|p| PermissionsInfoJson {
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
            }),
            v_preferences: doc.v_preferences.as_ref().map(|v| VPreferencesInfoJson {
                page_mode: v.page_mode.clone(),
                page_layout: v.page_layout.clone(),
                tab_display: v.tab_display.clone(),
                hide_toolbar: v.hide_toolbar,
                hide_menubar: v.hide_menubar,
                hide_window_ui: v.hide_window_ui,
                zoom_mode: v.zoom_mode.clone(),
                zoom: v.zoom,
            }),
            warnings: doc.warnings.clone(),
            fonts: font_infos,
        };
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        println!("File:        {}", input.display());
        println!(
            "Format:      {} {} (Documents: {}, showing #{}{})",
            doc_type.as_deref().unwrap_or("OFD"),
            pkg_version.as_deref().unwrap_or(""),
            document_count,
            doc_index,
            version_id
                .map(|v| format!(", version={v}"))
                .unwrap_or_default()
        );
        println!("Pages:       {}", doc.pages.len());
        if let Some(t) = &doc.metadata.title {
            println!("Title:       {t}");
        }
        if let Some(a) = &doc.metadata.author {
            println!("Author:      {a}");
        }
        if let Some(c) = &doc.metadata.creator {
            println!("Creator:     {c}");
        }
        if !doc.metadata.keywords.is_empty() {
            println!("Keywords:    {}", doc.metadata.keywords.join(", "));
        }
        if !doc.metadata.custom_datas.is_empty() {
            println!("CustomDatas ({}):", doc.metadata.custom_datas.len());
            for (k, v) in &doc.metadata.custom_datas {
                println!("  {k} = {v}");
            }
        }
        if let Some(p) = &doc.permissions {
            println!(
                "Permissions: edit={} annot={} export={} print={} (copies={}) screenshot={}",
                p.edit, p.annot, p.export, p.printable, p.print_copies, p.print_screen
            );
        }
        if let Some(vp) = &doc.v_preferences {
            println!(
                "Preferences: mode={} layout={} zoom_mode={}",
                vp.page_mode.as_deref().unwrap_or("None"),
                vp.page_layout.as_deref().unwrap_or("OneColumn"),
                vp.zoom_mode.as_deref().unwrap_or("Default")
            );
        }
        println!(
            "Signatures:  {} (Seals: {}, Annotations: {}, Attachments: {}, CustomTags: {}, Extensions: {}, Versions: {})",
            doc.signatures.len(),
            doc.seals.len(),
            doc.annotations.len(),
            doc.attachments.len(),
            doc.custom_tags.len(),
            doc.extensions.len(),
            doc.versions.len()
        );
        if !doc.versions.is_empty() {
            println!("Versions ({}):", doc.versions.len());
            for v in &doc.versions {
                println!(
                    "  [{}] index={} current={} name={:?} date={:?} root={:?}",
                    v.id, v.index, v.current, v.name, v.creation_date, v.doc_root
                );
            }
        }
        if !doc.attachments.is_empty() {
            println!("Attachments ({}):", doc.attachments.len());
            for a in &doc.attachments {
                println!(
                    "  [{}] {} ({} bytes, visible={}, loc={})",
                    a.id,
                    a.name,
                    a.data.len(),
                    a.visible,
                    a.file_loc
                );
            }
        }
        if !doc.custom_tags.is_empty() {
            println!("CustomTags ({}):", doc.custom_tags.len());
            for t in &doc.custom_tags {
                println!("  ns={:?} loc={}", t.namespace, t.file_loc);
            }
        }
        if !doc.extensions.is_empty() {
            println!("Extensions ({}):", doc.extensions.len());
            for e in &doc.extensions {
                println!(
                    "  app={} ref_id={} props={} date={:?}",
                    e.app_name,
                    e.ref_id,
                    e.properties.len(),
                    e.date
                );
            }
        }
        println!("Fonts ({}):", font_infos.len());
        for f in &font_infos {
            println!("  [{}] {} -> {}", f.id, f.declared_family, f.resolution);
        }
        if !doc.warnings.is_empty() {
            println!("Warnings ({}):", doc.warnings.len());
            for w in &doc.warnings {
                println!("  - {w}");
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PageTextJson {
    page_index: usize,
    width_mm: f32,
    height_mm: f32,
    full_text: String,
    lines: Vec<LineJson>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LineJson {
    text: String,
    x_mm: f32,
    y_mm: f32,
    w_mm: f32,
    h_mm: f32,
    vertical: bool,
}

fn cmd_text(
    input: &Path,
    doc_index: usize,
    version_id: Option<&str>,
    page: Option<usize>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let bytes = read_ofd(input)?;
    let doc = load_selected_document(bytes, doc_index, version_id)?.doc;

    let pages = match page {
        Some(idx) => vec![ofdmanager_core::text::extract_page_text(&doc, idx)?],
        None => ofdmanager_core::text::extract_document_text(&doc)?,
    };

    if json {
        let out: Vec<PageTextJson> = pages
            .into_iter()
            .map(|p| PageTextJson {
                page_index: p.page_index,
                width_mm: p.width_mm,
                height_mm: p.height_mm,
                full_text: p.full_text,
                lines: p
                    .lines
                    .into_iter()
                    .map(|l| LineJson {
                        text: l.text,
                        x_mm: l.bbox.x,
                        y_mm: l.bbox.y,
                        w_mm: l.bbox.w,
                        h_mm: l.bbox.h,
                        vertical: l.vertical,
                    })
                    .collect(),
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&out)?);
    } else {
        for (i, p) in pages.iter().enumerate() {
            if pages.len() > 1 {
                if i > 0 {
                    println!();
                }
                println!("--- Page {} ---", p.page_index + 1);
            }
            println!("{}", p.full_text);
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[allow(clippy::too_many_arguments)]
fn cmd_render(
    input: &Path,
    output: &Path,
    doc_index: usize,
    version_id: Option<&str>,
    dpi: f32,
    page_index: usize,
    region: Option<&str>,
    stem: f32,
    for_print: bool,
    strict: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    if !dpi.is_finite() || dpi <= 0.0 {
        return Err("--dpi must be a positive finite number".into());
    }
    if !stem.is_finite() || stem < 0.0 {
        return Err("--stem must be non-negative".into());
    }
    let parsed_region = region
        .map(|value| {
            parse_region(value).ok_or_else(|| {
                "--region must be x,y,width,height with positive dimensions".to_string()
            })
        })
        .transpose()?;

    let bytes = read_ofd(input)?;
    let doc = load_selected_document(bytes, doc_index, version_id)?.doc;

    if !doc.warnings.is_empty() {
        for w in &doc.warnings {
            eprintln!("warning: {w}");
        }
        if strict {
            return Err(format!("{} parse warning(s) with --strict", doc.warnings.len()).into());
        }
    }

    let opts = ofdmanager_core::render::RenderOptions {
        fallback_fonts: load_fallback_fonts(&doc),
        text_stem_darkening: stem,
        for_print,
        strict,
        ..Default::default()
    };
    let bmp = ofdmanager_core::render::render_page_with(&doc, page_index, dpi, &opts)?;

    let (rgba, w, h) = match parsed_region {
        Some((x, y, rw, rh)) if x < bmp.width && y < bmp.height => {
            crop(&bmp.rgba, bmp.width, bmp.height, x, y, rw, rh)
        }
        Some(_) => return Err("--region starts outside the rendered page".into()),
        None => (bmp.rgba, bmp.width, bmp.height),
    };

    image::save_buffer(output, &rgba, w, h, image::ColorType::Rgba8)?;
    println!("wrote {} ({w}x{h} @ {dpi}dpi)", output.display());
    Ok(ExitCode::SUCCESS)
}

#[allow(clippy::too_many_arguments)]
fn cmd_convert(
    input: &Path,
    output: &Path,
    doc_index: usize,
    version_id: Option<&str>,
    dpi: f32,
    quality: u8,
    pages_spec: Option<&str>,
    image_only: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let bytes = read_ofd(input)?;
    let doc = load_selected_document(bytes, doc_index, version_id)?.doc;

    let page_indices = match pages_spec {
        Some(spec) => Some(parse_page_range(spec, doc.pages.len())?),
        None => None,
    };
    let fallback_fonts = load_fallback_fonts(&doc);
    let text_layer_font = pick_ofl_or_first_font(&fallback_fonts);
    let opts = PdfExportOptions {
        dpi,
        jpeg_quality: quality,
        searchable_text: !image_only,
        page_indices,
        fallback_fonts,
        text_layer_font,
        title: doc
            .metadata
            .title
            .clone()
            .or_else(|| input.file_stem().map(|s| s.to_string_lossy().into_owned())),
        ..Default::default()
    };

    let file = File::create(output)?;
    let mut writer = BufWriter::new(file);
    let summary = export_pdf(&doc, &opts, &mut writer, None, |p| {
        eprint!("\rrendering page {}/{}...", p.current, p.total);
    })?;
    eprintln!();
    println!(
        "wrote {} ({} pages, {} dpi, {}, {} bytes)",
        output.display(),
        summary.page_count,
        summary.dpi,
        if summary.searchable {
            "searchable PDF"
        } else {
            "image-only PDF"
        },
        summary.bytes_written
    );
    Ok(ExitCode::SUCCESS)
}

fn load_ca_anchors_from_dir(
    dir: &Path,
    anchors_out: &mut Vec<Vec<u8>>,
    crls_out: &mut Vec<Vec<u8>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("failed to read CA directory {}: {e}", dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase());
        if ext.as_deref() == Some("crl") {
            if let Ok(raw) = std::fs::read(&path) {
                crls_out.extend(ofdmanager_core::sign::parse_crls_pem_or_der(&raw));
            }
            continue;
        }
        if !matches!(
            ext.as_deref(),
            Some("pem" | "crt" | "cer" | "der" | "p7b" | "p7c")
        ) {
            continue;
        }
        if let Ok(raw) = std::fs::read(&path) {
            anchors_out.extend(ofdmanager_core::sign::parse_trust_anchors_pem_or_der(&raw));
        }
    }
    Ok(())
}

fn default_cli_trust_store_dir() -> PathBuf {
    if let Ok(env_store) = std::env::var("OFD_TRUST_STORE") {
        let mut paths = std::env::split_paths(&env_store);
        if let Some(first) = paths.next() {
            if paths.next().is_none() && (first.is_dir() || !first.exists()) {
                return first;
            }
        }
    }
    #[cfg(target_os = "macos")]
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("com.ofdmanager.desktop")
            .join("trust-store");
    }
    #[cfg(target_os = "windows")]
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata)
            .join("com.ofdmanager.desktop")
            .join("trust-store");
    }
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        return PathBuf::from(xdg)
            .join("com.ofdmanager.desktop")
            .join("trust-store");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("com.ofdmanager.desktop")
            .join("trust-store");
    }
    PathBuf::from(".ofdmanager-trust-store")
}

fn cmd_trust(action: TrustCommands) -> Result<ExitCode, Box<dyn std::error::Error>> {
    match action {
        TrustCommands::Sync {
            roots,
            app_cas,
            crls,
            force,
            store_dir,
            json,
        } => {
            let dir = store_dir.unwrap_or_else(default_cli_trust_store_dir);
            let any_selected = roots || app_cas || crls;
            let req = ofdmanager_trust::SyncRequest {
                roots: if any_selected { roots } else { true },
                app_cas: if any_selected { app_cas } else { true },
                crls: if any_selected { crls } else { true },
                force,
            };
            let summary = ofdmanager_trust::sync_official_trust_store(&dir, &req)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&summary)?);
            } else {
                println!("Trust store: {}", dir.display());
                println!(
                    "  Root CAs:        +{} added, {} existing",
                    summary.roots_added, summary.roots_skipped
                );
                println!(
                    "  Application CAs: +{} added, {} existing, {} rejected",
                    summary.app_cas_added, summary.app_cas_skipped, summary.app_cas_rejected
                );
                println!(
                    "  CRLs:            +{} updated, {} existing, {} rejected",
                    summary.crls_updated, summary.crls_skipped, summary.crls_rejected
                );
                println!(
                    "  Totals:          {} anchors, {} CRLs",
                    summary.anchors.len(),
                    summary.crls.len()
                );
                for w in &summary.warnings {
                    eprintln!("  warning: {w}");
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        TrustCommands::List { store_dir, json } => {
            let dir = store_dir.unwrap_or_else(default_cli_trust_store_dir);
            let anchors = ofdmanager_trust::list_anchors(&dir)?;
            let crls = ofdmanager_trust::list_crls(&dir)?;
            let state = ofdmanager_trust::load_sync_state(&dir);
            if json {
                #[derive(Serialize)]
                #[serde(rename_all = "camelCase")]
                struct TrustListJson {
                    store_dir: String,
                    sync_state: ofdmanager_trust::TrustSyncState,
                    anchors: Vec<ofdmanager_trust::StoredAnchorRecord>,
                    crls: Vec<ofdmanager_trust::StoredCrlRecord>,
                }
                let payload = TrustListJson {
                    store_dir: dir.display().to_string(),
                    sync_state: state,
                    anchors,
                    crls,
                };
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                println!("Trust store: {}", dir.display());
                println!("Anchors ({}):", anchors.len());
                for a in &anchors {
                    println!(
                        "  [{:?}/{:?}] {} ({}) | valid {}..{}",
                        a.origin,
                        a.category,
                        a.subject_cn
                            .as_deref()
                            .or(a.subject_org.as_deref())
                            .unwrap_or(&a.source_name),
                        a.public_key_alg,
                        a.not_before,
                        a.not_after
                    );
                }
                println!("CRLs ({}):", crls.len());
                for c in &crls {
                    println!(
                        "  [{:?}] {} | revoked={} | updated={}",
                        c.origin,
                        c.issuer_cn
                            .as_deref()
                            .or(c.issuer_org.as_deref())
                            .unwrap_or(&c.source_name),
                        c.revoked_count,
                        c.this_update
                    );
                }
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn cmd_verify(
    input: &Path,
    ca_files: &[PathBuf],
    ca_dirs: &[PathBuf],
    crl_files: &[PathBuf],
    use_builtin_and_store: bool,
    json: bool,
    report_pdf: Option<&Path>,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let bytes = read_ofd(input)?;
    let (mut trust_anchors, mut crls) = if use_builtin_and_store {
        let store_dir = default_cli_trust_store_dir();
        let mat = ofdmanager_trust::load_effective_trust_material(&store_dir, true);
        (mat.trust_anchors, mat.crls)
    } else {
        (Vec::new(), Vec::new())
    };
    for ca_path in ca_files {
        let raw = std::fs::read(ca_path)
            .map_err(|e| format!("failed to read CA file {}: {e}", ca_path.display()))?;
        let parsed = ofdmanager_core::sign::parse_trust_anchors_pem_or_der(&raw);
        if parsed.is_empty() {
            return Err(format!(
                "CA file {} contains no valid X.509 or PKCS#7 (.p7b) certificates",
                ca_path.display()
            )
            .into());
        }
        trust_anchors.extend(parsed);
    }
    for crl_path in crl_files {
        let raw = std::fs::read(crl_path)
            .map_err(|e| format!("failed to read CRL file {}: {e}", crl_path.display()))?;
        let parsed = ofdmanager_core::sign::parse_crls_pem_or_der(&raw);
        if parsed.is_empty() {
            return Err(format!(
                "CRL file {} contains no valid X.509 CRL",
                crl_path.display()
            )
            .into());
        }
        crls.extend(parsed);
    }
    for dir in ca_dirs {
        load_ca_anchors_from_dir(dir, &mut trust_anchors, &mut crls)?;
    }
    if let Ok(env_store) = std::env::var("OFD_TRUST_STORE") {
        for raw_path in std::env::split_paths(&env_store) {
            if raw_path.is_dir() {
                load_ca_anchors_from_dir(&raw_path, &mut trust_anchors, &mut crls)?;
            } else if raw_path.is_file() {
                if let Ok(raw) = std::fs::read(&raw_path) {
                    if raw_path
                        .extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("crl"))
                    {
                        crls.extend(ofdmanager_core::sign::parse_crls_pem_or_der(&raw));
                    } else {
                        trust_anchors
                            .extend(ofdmanager_core::sign::parse_trust_anchors_pem_or_der(&raw));
                    }
                }
            }
        }
    }

    let pkg = ofdmanager_core::open(bytes.clone())?;
    if pkg.documents.is_empty() {
        return Err("OFD package contains no documents".into());
    }
    let signature_parse_warnings: Vec<&str> = pkg
        .documents
        .iter()
        .flat_map(|document| document.warnings.iter().map(String::as_str))
        .filter(|warning| warning_blocks_verification(warning))
        .collect();
    for warning in &signature_parse_warnings {
        eprintln!("warning: {warning}");
    }
    let verification_incomplete = !signature_parse_warnings.is_empty();
    let signatures: Vec<_> = pkg
        .documents
        .iter()
        .flat_map(|document| document.signatures.iter().cloned())
        .collect();
    let reports = ofdmanager_core::sign::verify_with_options(
        bytes.clone(),
        &signatures,
        ofdmanager_core::sign::VerifyOptions {
            trust_anchors,
            crls,
            ..Default::default()
        },
    )?;

    let file_name = input
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "document.ofd".into());
    let page_count: usize = pkg.documents.iter().map(|d| d.pages.len()).sum();
    let meta = VerificationReportMeta::from_bytes(
        file_name,
        &bytes,
        page_count,
        "local",
        env!("CARGO_PKG_VERSION"),
    );

    if let Some(report_path) = report_pdf {
        let fallback_fonts = load_fallback_fonts(&pkg.documents[0]);
        let font = pick_ofl_or_first_font(&fallback_fonts)
            .ok_or("no CJK font available to render PDF report; run scripts/fetch-fonts.sh")?;
        let file = File::create(report_path)?;
        let mut writer = BufWriter::new(file);
        export_verification_report_pdf(&meta, &reports, &font, &mut writer)?;
        eprintln!("wrote verification report: {}", report_path.display());
    }

    if json {
        let mut stdout = std::io::stdout().lock();
        export_verification_report_json(&meta, &reports, &mut stdout)?;
        println!();
    } else if reports.is_empty() {
        if verification_incomplete {
            println!("no signatures could be verified because signature metadata is incomplete");
            return Ok(ExitCode::FAILURE);
        }
        println!("no signatures in document");
        return Ok(ExitCode::SUCCESS);
    } else {
        for r in &reports {
            let kind = match r.sig_type {
                ofdmanager_core::model::SignatureType::Seal => "Seal",
                ofdmanager_core::model::SignatureType::Sign => "Sign",
            };
            let fmt = match r.format {
                SignatureFormat::SesV4 => "GB/T 38540 SES v4",
                SignatureFormat::SesV1 => "GM/T 0031 SES v1",
                SignatureFormat::CmsSignedData => "GM/T 0010 CMS",
                SignatureFormat::Unknown => "Unknown",
            };
            println!(
                "Signature {} [{kind} / {fmt}] integrity={} crypto={:?}",
                r.id,
                if r.integrity_ok() { "OK" } else { "FAILED" },
                r.crypto_status
            );
            if let Some(p) = &r.provider {
                println!("  provider:      {p}");
            }
            if let Some(m) = &r.signature_method {
                println!("  method:        {m}");
            }
            if let Some(t) = &r.signature_date_time {
                println!("  signed:        {t}");
            }
            if let Some(dh) = r.data_hash_ok {
                println!("  sig.xml hash:  {}", if dh { "OK" } else { "MISMATCH" });
            }
            if let Some(sc) = &r.seal_crypto_status {
                println!("  seal maker:    {sc:?}");
            }
            if let Some(auth) = r.seal_cert_authorized {
                println!(
                    "  seal certList: {}",
                    if auth { "AUTHORIZED" } else { "NOT AUTHORIZED" }
                );
            }
            for w in &r.validity_warnings {
                println!("  validity warn: {w}");
            }
            if !r.uncovered_files.is_empty() {
                println!(
                    "  uncovered ({}): {}",
                    r.uncovered_files.len(),
                    r.uncovered_files
                        .iter()
                        .take(5)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            if let Some(cert) = &r.signer_cert {
                println!(
                    "  signer cert:   CN={} | Org={} | Issuer={}",
                    cert.subject_cn.as_deref().unwrap_or("-"),
                    cert.subject_org.as_deref().unwrap_or("-"),
                    cert.issuer_cn.as_deref().unwrap_or("-")
                );
                println!("  cert validity: {} .. {}", cert.not_before, cert.not_after);
                println!("  cert sha256:   {}", cert.sha256_fingerprint);
            }
            println!(
                "  trust chain:   {}",
                match &r.trust_status {
                    TrustStatus::TrustedByAnchor => "trusted by supplied CA anchor".to_string(),
                    TrustStatus::CertRevoked(msg) => format!("REVOKED ({msg})"),
                    TrustStatus::UntrustedNoAnchor =>
                        "NOT verified against a CA root (math check only)".to_string(),
                    TrustStatus::CertInvalid(e) => e.clone(),
                    TrustStatus::NoCertificate => "no certificate".to_string(),
                }
            );
            println!("  protected files ({}):", r.references.len());
            for rf in &r.references {
                println!("    [{:?}] {} ({})", rf.status, rf.file_ref, rf.method);
            }
        }
        println!(
            "\nNote: mathematical SM2/digest checks do not prove CA trust without a configured root CA."
        );
    }

    let all_ok = reports
        .iter()
        .all(|r| r.crypto_ok() && !matches!(r.trust_status, TrustStatus::CertRevoked(_)));
    Ok(if all_ok && !verification_incomplete {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn warning_blocks_verification(warning: &str) -> bool {
    warning.starts_with("Signatures ") || warning.starts_with("Signature ")
}

fn parse_region(s: &str) -> Option<(u32, u32, u32, u32)> {
    let values: Vec<u32> = s
        .split(',')
        .map(|token| token.trim().parse())
        .collect::<std::result::Result<_, _>>()
        .ok()?;
    match values.as_slice() {
        &[x, y, width, height] if width > 0 && height > 0 => Some((x, y, width, height)),
        _ => None,
    }
}

fn crop(rgba: &[u8], w: u32, h: u32, x: u32, y: u32, cw: u32, ch: u32) -> (Vec<u8>, u32, u32) {
    let cw = cw.min(w.saturating_sub(x));
    let ch = ch.min(h.saturating_sub(y));
    let mut out = Vec::with_capacity((cw * ch * 4) as usize);
    for row in y..y + ch {
        let start = ((row * w + x) * 4) as usize;
        out.extend_from_slice(&rgba[start..start + (cw * 4) as usize]);
    }
    (out, cw, ch)
}

fn read_ofd(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let declared = file.metadata()?.len();
    read_limited(
        file,
        declared,
        ofdmanager_core::container::ContainerLimits::default().max_archive_bytes,
    )
}

fn read_limited<R: Read>(reader: R, declared: u64, limit: u64) -> std::io::Result<Vec<u8>> {
    if declared > limit {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("input declares {declared} bytes; limit is {limit}"),
        ));
    }
    let initial_capacity = usize::try_from(declared.min(limit).min(1024 * 1024)).unwrap_or(0);
    let mut bytes = Vec::with_capacity(initial_capacity);
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("input exceeds the {limit} byte limit"),
        ));
    }
    Ok(bytes)
}

fn face_source_path(database: &fontdb::Database, id: fontdb::ID) -> Option<PathBuf> {
    match &database.face(id)?.source {
        fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => Some(path.clone()),
        fontdb::Source::Binary(_) => None,
    }
}

fn load_system_face(
    database: &fontdb::Database,
    id: fontdb::ID,
    seen_faces: &mut std::collections::HashSet<fontdb::ID>,
    seen_files: &mut std::collections::HashSet<PathBuf>,
    fonts: &mut Vec<Arc<Vec<u8>>>,
    font_bytes: &mut u64,
) {
    if !seen_faces.insert(id) {
        return;
    }
    // `.ttc` font collections (e.g. macOS Songti.ttc = 64 MB) contain
    // multiple families and weights in a single file; reading the same file
    // once registers every face inside it without blowing the memory budget.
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

/// Load local OS exact declared fonts first, followed by SIL OFL 1.1 bundled
/// fallback fonts and deduplicated common system CJK fonts.
fn load_fallback_fonts(doc: &ofdmanager_core::Document) -> Vec<Arc<Vec<u8>>> {
    let mut fonts = Vec::new();
    let mut font_bytes = 0u64;

    let mut database = fontdb::Database::new();
    database.load_system_fonts();

    let mut queried = std::collections::HashSet::new();
    let mut seen_faces = std::collections::HashSet::new();
    let mut seen_files = std::collections::HashSet::new();

    // 1. Load local OS fonts matching the OFD document's exact declared FamilyName
    //    and FontName FIRST (e.g. SimSun/SimHei on Windows or locally installed fonts).
    let declared_names = doc.resources.fonts.iter().flat_map(|font| {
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

    // 2. Append deterministic SIL OFL 1.1 bundled fallback fonts BEFORE large
    //    system CJK collections so Noto Serif/Sans SC are never starved.
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ofd-core/assets/fonts");
    for data in ofdmanager_core::fonts::BUNDLED_OFL_FONTS
        .iter()
        .filter_map(|name| std::fs::read(dir.join(name)).ok())
    {
        push_fallback_font(&mut fonts, &mut font_bytes, data);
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

    fonts
}

fn pick_ofl_or_first_font(fonts: &[Arc<Vec<u8>>]) -> Option<Arc<Vec<u8>>> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ofd-core/assets/fonts");
    for name in ofdmanager_core::fonts::BUNDLED_OFL_FONTS {
        if let Ok(data) = std::fs::read(dir.join(name)) {
            return Some(Arc::new(data));
        }
    }
    fonts.first().cloned()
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn bounded_input_read_rejects_declared_and_streamed_oversize() {
        assert!(read_limited(Cursor::new(b"small"), 6, 5).is_err());
        assert!(read_limited(Cursor::new(b"123456"), 0, 5).is_err());
        assert_eq!(read_limited(Cursor::new(b"12345"), 5, 5).unwrap(), b"12345");
    }

    #[test]
    fn fallback_font_budget_is_cumulative() {
        let mut fonts = Vec::new();
        let mut total = MAX_FALLBACK_FONT_BYTES - 2;
        push_fallback_font(&mut fonts, &mut total, vec![0; 2]);
        push_fallback_font(&mut fonts, &mut total, vec![0; 1]);
        assert_eq!(fonts.len(), 1);
        assert_eq!(total, MAX_FALLBACK_FONT_BYTES);
    }

    #[test]
    fn region_validation_rejects_invalid_fields() {
        assert_eq!(parse_region("1,2,3,4"), Some((1, 2, 3, 4)));
        assert_eq!(parse_region("1,bad,2,3,4"), None);
        assert_eq!(parse_region("1,2,3"), None);
        assert_eq!(parse_region("1,2,0,4"), None);
    }

    #[test]
    fn signature_parse_failures_block_verification_but_appearance_warnings_do_not() {
        assert!(warning_blocks_verification(
            "Signatures Doc_0/Signs.xml: unreadable"
        ));
        assert!(warning_blocks_verification(
            "Signature Doc_0/Sign.xml: malformed xml"
        ));
        assert!(!warning_blocks_verification(
            "Seal appearance for Signature Doc_0/Sign.xml: no renderable seal picture"
        ));
        assert!(!warning_blocks_verification(
            "unresolved image resource id 7"
        ));
    }
}
