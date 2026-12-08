//! Streaming O(1)-memory OFD → PDF exporter supporting both:
//! - **Searchable PDF** (high-DPI JPEG page image + `3 Tr` invisible CJK/Latin
//!   text layer backed by a tiny subsetted CIDFont + `/ToUnicode` CMap), and
//! - **Image-only PDF** (zero text layer, unlimited page count).

use std::collections::BTreeSet;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use image::codecs::jpeg::JpegEncoder;
use image::ExtendedColorType;
use ofdmanager_core::geom::MM_PER_INCH;
use ofdmanager_core::model::{Document, OutlineItem};
use ofdmanager_core::render::{RenderLimits, RenderOptions, RenderSession};
use ofdmanager_core::text::{extract_page_text_with, PageText, TextExtractOptions};
use pdf_writer::types::TextRenderingMode;
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str, TextStr};

use crate::font::{deflate, PreparedFont};
use crate::{PdfError, Result};

const PT_PER_INCH: f32 = 72.0;
const MM_TO_PT: f32 = PT_PER_INCH / MM_PER_INCH;

/// Options controlling [`export_pdf`].
#[derive(Clone)]
pub struct PdfExportOptions {
    /// Rasterization DPI (72..=600, default 300 for sharp invoice printing).
    pub dpi: f32,
    /// JPEG compression quality (60..=100, default 92).
    pub jpeg_quality: u8,
    /// Overlay an invisible (`3 Tr`) searchable/copyable text layer.
    pub searchable_text: bool,
    /// Optional 0-based page indices to export. `None` exports all pages in order.
    pub page_indices: Option<Vec<usize>>,
    /// Include document outline/bookmarks in the PDF catalog.
    pub include_outlines: bool,
    /// Fallback fonts injected into `ofd-core`'s rasterizer and text extractor.
    pub fallback_fonts: Vec<Arc<Vec<u8>>>,
    /// Font bytes used for subsetting the invisible `3 Tr` text layer. If `None`,
    /// the exporter picks the first usable font from `fallback_fonts` or embedded fonts.
    pub text_layer_font: Option<Arc<Vec<u8>>>,
    /// Per-page rasterization resource limits.
    pub render_limits: RenderLimits,
    /// Render in print mode (excludes annotations marked `Print="false"` per
    /// GB/T 33190 §15.2). Defaults to `false`.
    pub for_print: bool,
    /// Optional explicit PDF title (defaults to OFD metadata title).
    pub title: Option<String>,
}

impl Default for PdfExportOptions {
    fn default() -> Self {
        Self {
            dpi: 300.0,
            jpeg_quality: 92,
            searchable_text: true,
            page_indices: None,
            include_outlines: true,
            fallback_fonts: Vec::new(),
            text_layer_font: None,
            render_limits: RenderLimits::default(),
            for_print: false,
            title: None,
        }
    }
}

/// Progress update emitted after each page finishes.
#[derive(Debug, Clone, Copy)]
pub struct PdfExportProgress {
    pub current: usize,
    pub total: usize,
    pub page_index: usize,
}

/// Summary returned by [`export_pdf`].
#[derive(Debug, Clone)]
pub struct PdfExportSummary {
    pub page_count: usize,
    pub dpi: f32,
    pub searchable: bool,
    pub bytes_written: u64,
}

/// Parse a 1-based user page-range expression like `"1-3, 5, 8-10"` into
/// deduplicated 0-based page indices validated against `page_count`.
pub fn parse_page_range(spec: &str, page_count: usize) -> Result<Vec<usize>> {
    if page_count == 0 {
        return Err(PdfError::InvalidOption("document has no pages".into()));
    }
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Ok((0..page_count).collect());
    }

    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for part in trimmed.split([',', '，']) {
        let token = part.trim();
        if token.is_empty() {
            continue;
        }
        if let Some((start_s, end_s)) = token.split_once('-') {
            let start: usize = start_s
                .trim()
                .parse()
                .map_err(|_| PdfError::InvalidOption(format!("invalid page range '{token}'")))?;
            let end: usize = end_s
                .trim()
                .parse()
                .map_err(|_| PdfError::InvalidOption(format!("invalid page range '{token}'")))?;
            if start == 0 || end == 0 || start > end || end > page_count {
                return Err(PdfError::InvalidOption(format!(
                    "page range '{token}' is outside 1..={page_count}"
                )));
            }
            for p in start..=end {
                let idx = p - 1;
                if seen.insert(idx) {
                    out.push(idx);
                }
            }
        } else {
            let p: usize = token
                .parse()
                .map_err(|_| PdfError::InvalidOption(format!("invalid page number '{token}'")))?;
            if p == 0 || p > page_count {
                return Err(PdfError::InvalidOption(format!(
                    "page {p} is outside 1..={page_count}"
                )));
            }
            let idx = p - 1;
            if seen.insert(idx) {
                out.push(idx);
            }
        }
    }

    if out.is_empty() {
        return Err(PdfError::InvalidOption(
            "page range matched no pages".into(),
        ));
    }
    Ok(out)
}

/// Export an OFD [`Document`] to PDF, writing the final bytes into `writer`.
///
/// Renders one page at a time via [`RenderSession`], immediately encodes it to
/// JPEG and drops the RGBA bitmap so memory stays bounded even on 500-page
/// documents at 300 DPI.
pub fn export_pdf<W, F>(
    doc: &Document,
    options: &PdfExportOptions,
    writer: &mut W,
    cancel: Option<&AtomicBool>,
    mut on_progress: F,
) -> Result<PdfExportSummary>
where
    W: Write,
    F: FnMut(PdfExportProgress),
{
    if doc.pages.is_empty() {
        return Err(PdfError::InvalidOption(
            "OFD document contains no pages".into(),
        ));
    }
    if !options.dpi.is_finite() || !(72.0..=600.0).contains(&options.dpi) {
        return Err(PdfError::InvalidOption(
            "DPI must be between 72 and 600".into(),
        ));
    }
    let quality = options.jpeg_quality.clamp(60, 100);

    let selected_pages: Vec<usize> = match &options.page_indices {
        Some(indices) => {
            if indices.is_empty() {
                return Err(PdfError::InvalidOption("no pages selected".into()));
            }
            for &idx in indices {
                if idx >= doc.pages.len() {
                    return Err(PdfError::InvalidOption(format!(
                        "page index {idx} out of bounds (document has {} pages)",
                        doc.pages.len()
                    )));
                }
            }
            indices.clone()
        }
        None => (0..doc.pages.len()).collect(),
    };

    check_cancelled(cancel)?;

    // Pass 1 (lightweight, pure geometry): extract text for selected pages and
    // build a single minimal subsetted CIDFont covering only used characters.
    let mut extracted_pages: Vec<Option<PageText>> = Vec::with_capacity(selected_pages.len());
    let mut used_chars: BTreeSet<char> = BTreeSet::new();

    if options.searchable_text {
        let text_opts = TextExtractOptions {
            fallback_fonts: options.fallback_fonts.clone(),
            limits: options.render_limits.clone(),
        };
        for &page_idx in &selected_pages {
            check_cancelled(cancel)?;
            match extract_page_text_with(doc, page_idx, &text_opts) {
                Ok(pt) => {
                    for line in &pt.lines {
                        for span in &line.spans {
                            for ch in span.text.chars() {
                                used_chars.insert(ch);
                            }
                        }
                    }
                    extracted_pages.push(Some(pt));
                }
                Err(_) => extracted_pages.push(None),
            }
        }
    } else {
        extracted_pages.resize_with(selected_pages.len(), || None);
    }

    let prepared_font = if options.searchable_text && !used_chars.is_empty() {
        pick_text_layer_font(doc, options)
            .and_then(|bytes| PreparedFont::build(bytes, used_chars.iter().copied()).ok())
    } else {
        None
    };

    // Allocate fixed top-level PDF object IDs.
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
    let font_ref = match &prepared_font {
        Some(pf) => Some(pf.write_to_pdf(&mut pdf, &mut next_ref)?),
        None => None,
    };

    let render_opts = RenderOptions {
        fallback_fonts: options.fallback_fonts.clone(),
        for_print: options.for_print,
        limits: options.render_limits.clone(),
        ..Default::default()
    };
    let mut session = RenderSession::new(doc, render_opts);

    let total = selected_pages.len();
    let mut page_refs = Vec::with_capacity(total);
    let mut doc_page_to_pdf_ref = std::collections::HashMap::with_capacity(total);

    for (pos, &page_idx) in selected_pages.iter().enumerate() {
        check_cancelled(cancel)?;

        let page = &doc.pages[page_idx];
        let area = page
            .area
            .unwrap_or(doc.page_area)
            .render_box()
            .ok_or_else(|| {
                PdfError::InvalidOption(format!("page {} has no physical area", page_idx + 1))
            })?;
        let width_pt = area.w * MM_TO_PT;
        let height_pt = area.h * MM_TO_PT;

        // Render -> JPEG encode -> drop RGBA bitmap immediately (O(1) peak RAM!).
        let bitmap = session.render_page(page_idx, options.dpi)?;
        let bmp_w = bitmap.width;
        let bmp_h = bitmap.height;
        let jpeg_bytes = encode_rgba_as_jpeg(&bitmap.rgba, bmp_w, bmp_h, quality)?;
        drop(bitmap);

        let image_id = next_ref();
        let content_id = next_ref();
        let page_id = next_ref();
        page_refs.push(page_id);
        doc_page_to_pdf_ref.insert(page_idx, page_id);

        // Write DCTDecode JPEG Image XObject.
        {
            let mut img = pdf.image_xobject(image_id, &jpeg_bytes);
            img.filter(Filter::DctDecode);
            img.width(bmp_w as i32);
            img.height(bmp_h as i32);
            img.color_space().device_rgb();
            img.bits_per_component(8);
        }

        // Build page content stream: 1:1 mm image + optional invisible text layer.
        let mut content = Content::new();
        content.save_state();
        content.transform([width_pt, 0.0, 0.0, height_pt, 0.0, 0.0]);
        content.x_object(Name(b"Im0"));
        content.restore_state();

        if let (Some(pf), Some(pt)) = (&prepared_font, extracted_pages[pos].as_ref()) {
            write_invisible_text_layer(&mut content, pf, pt, area.h);
        }

        let compressed_content = deflate(&content.finish())?;
        pdf.stream(content_id, &compressed_content)
            .filter(Filter::FlateDecode);

        // Write Page dictionary.
        {
            let mut pdf_page = pdf.page(page_id);
            pdf_page.parent(page_tree_id);
            pdf_page.media_box(Rect::new(0.0, 0.0, width_pt, height_pt));
            pdf_page.contents(content_id);
            let mut res = pdf_page.resources();
            res.x_objects().pair(Name(b"Im0"), image_id);
            if let Some(fref) = font_ref {
                res.fonts().pair(Name(b"F0"), fref);
            }
            res.finish();
        }

        on_progress(PdfExportProgress {
            current: pos + 1,
            total,
            page_index: page_idx,
        });
    }

    // Write Page Tree.
    pdf.pages(page_tree_id)
        .kids(page_refs.iter().copied())
        .count(page_refs.len() as i32);

    // Optional PDF Outline / Bookmarks tree.
    let outline_root_id = if options.include_outlines && !doc.outline.is_empty() {
        write_outlines(&mut pdf, &doc.outline, &doc_page_to_pdf_ref, &mut next_ref)
    } else {
        None
    };

    // Catalog.
    {
        let mut catalog = pdf.catalog(catalog_id);
        catalog.pages(page_tree_id);
        if let Some(oid) = outline_root_id {
            catalog.outlines(oid);
        }
    }

    // Document Info metadata (explicitly marks non-original copy notice).
    {
        let title = options
            .title
            .as_deref()
            .or(doc.metadata.title.as_deref())
            .unwrap_or("OFD Document");
        let mode_label = if prepared_font.is_some() {
            "Searchable PDF copy (non-original; does not replace signed OFD original)"
        } else {
            "Image-only PDF copy (non-original; does not replace signed OFD original)"
        };
        let mut info = pdf.document_info(info_id);
        info.title(TextStr(title));
        if let Some(author) = doc.metadata.author.as_deref() {
            info.author(TextStr(author));
        }
        info.subject(TextStr(mode_label));
        info.creator(TextStr("OFD Manager"));
        info.producer(TextStr("OFD Manager / ofd-pdf"));
    }

    let bytes = pdf.finish();
    let len = bytes.len() as u64;
    writer.write_all(&bytes)?;
    writer.flush()?;

    Ok(PdfExportSummary {
        page_count: total,
        dpi: options.dpi,
        searchable: prepared_font.is_some(),
        bytes_written: len,
    })
}

fn write_invisible_text_layer(
    content: &mut Content,
    pf: &PreparedFont,
    page_text: &PageText,
    page_height_mm: f32,
) {
    content.begin_text();
    content.set_text_rendering_mode(TextRenderingMode::Invisible);

    for line in &page_text.lines {
        for span in &line.spans {
            let font_pt = (span.font_size_mm * MM_TO_PT).clamp(1.0, 400.0);
            let (encoded, natural_w1000) = pf.encode_text(&span.text);
            if encoded.is_empty() {
                continue;
            }
            let target_w_pt = (span.bbox.w * MM_TO_PT).max(0.5);
            let natural_w_pt = (natural_w1000 * font_pt / 1000.0).max(0.1);
            let h_scale_pct = if line.vertical {
                100.0
            } else {
                ((target_w_pt / natural_w_pt) * 100.0).clamp(15.0, 400.0)
            };

            let x_pt = span.bbox.x * MM_TO_PT;
            let baseline_y_pt = (page_height_mm - span.baseline_origin.y) * MM_TO_PT;

            content.set_font(Name(b"F0"), font_pt);
            content.set_horizontal_scaling(h_scale_pct);
            if line.vertical {
                // 90-degree clockwise rotation for vertical CJK columns.
                content.set_text_matrix([0.0, -1.0, 1.0, 0.0, x_pt, baseline_y_pt]);
            } else {
                content.set_text_matrix([1.0, 0.0, 0.0, 1.0, x_pt, baseline_y_pt]);
            }
            content.show(Str(&encoded));
        }
    }

    content.end_text();
}

fn write_outlines(
    pdf: &mut Pdf,
    items: &[OutlineItem],
    page_map: &std::collections::HashMap<usize, Ref>,
    next_ref: &mut impl FnMut() -> Ref,
) -> Option<Ref> {
    // Flatten valid outline items into top-level bookmarks for reliable reader support.
    fn collect<'a>(
        items: &'a [OutlineItem],
        page_map: &std::collections::HashMap<usize, Ref>,
        out: &mut Vec<(&'a str, Ref)>,
    ) {
        for item in items {
            if let Some(pidx) = item.page_index {
                if let Some(&pref) = page_map.get(&pidx) {
                    out.push((item.title.as_str(), pref));
                }
            }
            collect(&item.children, page_map, out);
        }
    }

    let mut entries = Vec::new();
    collect(items, page_map, &mut entries);
    if entries.is_empty() {
        return None;
    }

    let root_id = next_ref();
    let item_ids: Vec<Ref> = (0..entries.len()).map(|_| next_ref()).collect();

    pdf.outline(root_id)
        .first(item_ids[0])
        .last(*item_ids.last().unwrap())
        .count(item_ids.len() as i32);

    for (i, &(title, page_ref)) in entries.iter().enumerate() {
        let mut oi = pdf.outline_item(item_ids[i]);
        oi.title(TextStr(title));
        oi.parent(root_id);
        if i > 0 {
            oi.prev(item_ids[i - 1]);
        }
        if i + 1 < item_ids.len() {
            oi.next(item_ids[i + 1]);
        }
        oi.dest().page(page_ref).fit();
    }

    Some(root_id)
}

fn pick_text_layer_font<'a>(doc: &'a Document, options: &'a PdfExportOptions) -> Option<&'a [u8]> {
    if let Some(ref f) = options.text_layer_font {
        if skrifa::FontRef::from_index(f, 0).is_ok() {
            return Some(f.as_slice());
        }
    }
    for f in &options.fallback_fonts {
        if skrifa::FontRef::from_index(f, 0).is_ok() {
            return Some(f.as_slice());
        }
    }
    for f in &doc.resources.fonts {
        if let Some(ref bytes) = f.data {
            if skrifa::FontRef::from_index(bytes, 0).is_ok() {
                return Some(bytes.as_slice());
            }
        }
    }
    None
}

fn encode_rgba_as_jpeg(rgba: &[u8], width: u32, height: u32, quality: u8) -> Result<Vec<u8>> {
    let mut rgb = Vec::with_capacity(rgba.len() / 4 * 3);
    for px in rgba.as_chunks::<4>().0 {
        rgb.extend_from_slice(&px[..3]);
    }
    let mut jpeg = Vec::with_capacity(rgb.len() / 16);
    JpegEncoder::new_with_quality(&mut jpeg, quality)
        .encode(&rgb, width, height, ExtendedColorType::Rgb8)
        .map_err(|e| PdfError::ImageEncode(e.to_string()))?;
    Ok(jpeg)
}

fn check_cancelled(cancel: Option<&AtomicBool>) -> Result<()> {
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        Err(PdfError::Cancelled)
    } else {
        Ok(())
    }
}
