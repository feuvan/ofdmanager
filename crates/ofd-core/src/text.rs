//! Pure-Rust text extraction and full-document search (GB/T 33190-2016 §11).
//!
//! Coordinates are in **page-relative millimetres** with top-left origin (`+X`
//! right, `+Y` down) after subtracting the page's `PhysicalBox` origin — the
//! exact same coordinate frame used by [`crate::render`].
//!
//! Positioning reuses the renderer's `DeltaX`/`DeltaY`/`CGTransform`/`Boundary`/
//! `CTM`/`ReadDirection` logic so interactive text layers, search highlights,
//! and searchable PDF invisible text (`3 Tr`) align 1:1 with rasterized glyphs.

use std::collections::HashMap;
use std::sync::Arc;

use skrifa::raw::TableProvider;
use skrifa::{FontRef, MetadataProvider};

use crate::error::{OfdError, Result};
use crate::fonts::FontResolver;
use crate::geom::{Matrix, Point, Rect};
use crate::model::*;
use crate::render::{
    advance, cg_transform_index, glyph_advance, normalize_direction, read_advance_vector,
    RenderLimits,
};

/// Extracted text for a single page, grouped into lines in visual reading order.
#[derive(Debug, Clone)]
pub struct PageText {
    pub page_index: usize,
    pub width_mm: f32,
    pub height_mm: f32,
    pub lines: Vec<TextLine>,
    /// All lines joined with `'\n'` in visual reading order.
    pub full_text: String,
}

/// A visually grouped line (or column for vertical text) of extracted text.
#[derive(Debug, Clone)]
pub struct TextLine {
    pub text: String,
    pub bbox: Rect,
    pub spans: Vec<TextSpan>,
    pub vertical: bool,
}

/// A contiguous run of text from one `TextCode` / `TextObject`.
#[derive(Debug, Clone)]
pub struct TextSpan {
    pub text: String,
    pub bbox: Rect,
    pub baseline_origin: Point,
    pub font_size_mm: f32,
    pub read_direction: u16,
    pub chars: Vec<CharBox>,
}

/// One positioned character (or multi-code ligature cluster) in page mm space.
#[derive(Debug, Clone)]
pub struct CharBox {
    /// Original Unicode text for this cluster (usually 1 char, or >1 for ligatures).
    pub text: String,
    /// Axis-aligned bounding box in page mm.
    pub bbox: Rect,
    /// Baseline origin in page mm.
    pub baseline: Point,
    /// Advance width/height along the reading axis in mm.
    pub advance_mm: f32,
}

/// Options controlling text extraction.
#[derive(Debug, Clone, Default)]
pub struct TextExtractOptions {
    /// Optional host-supplied fallback fonts (used only to improve metric
    /// fallback when a `TextCode` omits both `DeltaX` and `DeltaY`).
    pub fallback_fonts: Vec<Arc<Vec<u8>>>,
    /// Resource limits preventing malicious documents from exhausting memory.
    pub limits: RenderLimits,
}

/// Options for [`search_document`].
#[derive(Debug, Clone, Copy, Default)]
pub struct SearchOptions {
    pub case_sensitive: bool,
}

/// A single match returned by [`search_document`].
#[derive(Debug, Clone)]
pub struct SearchHit {
    pub page_index: usize,
    pub line_index: usize,
    /// Character offset within `PageText::lines[line_index].text`.
    pub char_start: usize,
    /// Character length of the match within the line.
    pub char_len: usize,
    /// Short contextual snippet around the match.
    pub snippet: String,
    /// Highlight rectangles in page mm space (merged per contiguous span).
    pub rects: Vec<Rect>,
}

/// Extract structured text and bounding boxes for a single page.
pub fn extract_page_text(doc: &Document, page_index: usize) -> Result<PageText> {
    extract_page_text_with(doc, page_index, &TextExtractOptions::default())
}

/// Extract structured text for a single page with explicit options.
pub fn extract_page_text_with(
    doc: &Document,
    page_index: usize,
    opts: &TextExtractOptions,
) -> Result<PageText> {
    let mut extractor = TextExtractor::new(doc, opts);
    extractor.extract_page(page_index)
}

/// Extract structured text for every page of a document, reusing font metrics.
pub fn extract_document_text(doc: &Document) -> Result<Vec<PageText>> {
    extract_document_text_with(doc, &TextExtractOptions::default())
}

/// Extract structured text for every page with explicit options.
pub fn extract_document_text_with(
    doc: &Document,
    opts: &TextExtractOptions,
) -> Result<Vec<PageText>> {
    let mut extractor = TextExtractor::new(doc, opts);
    let mut pages = Vec::with_capacity(doc.pages.len());
    for i in 0..doc.pages.len() {
        pages.push(extractor.extract_page(i)?);
    }
    Ok(pages)
}

/// Search across all pages of a document and return page/line coordinates and
/// exact mm highlight boxes for every match.
pub fn search_document(doc: &Document, query: &str, opts: SearchOptions) -> Result<Vec<SearchHit>> {
    let pages = extract_document_text(doc)?;
    Ok(search_extracted_pages(&pages, query, opts))
}

/// Search across already-extracted [`PageText`] slices without re-extracting.
pub fn search_extracted_pages(
    pages: &[PageText],
    query: &str,
    opts: SearchOptions,
) -> Vec<SearchHit> {
    let trimmed = query;
    if trimmed.is_empty() {
        return Vec::new();
    }
    let needle_chars: Vec<char> = if opts.case_sensitive {
        trimmed.chars().collect()
    } else {
        trimmed.to_lowercase().chars().collect()
    };
    if needle_chars.is_empty() {
        return Vec::new();
    }

    let mut hits = Vec::new();
    for page in pages {
        for (line_index, line) in page.lines.iter().enumerate() {
            search_line(
                page.page_index,
                line_index,
                line,
                &needle_chars,
                opts,
                &mut hits,
            );
        }
    }
    hits
}

/// Reusable text extractor for a document (shares parsed font metrics & indexes).
pub struct TextExtractor<'a> {
    doc: &'a Document,
    fonts: FontResolver,
    composites: HashMap<u64, &'a CompositeGraphicUnit>,
    limits: RenderLimits,
}

impl<'a> TextExtractor<'a> {
    pub fn new(doc: &'a Document, opts: &TextExtractOptions) -> Self {
        let mut composites = HashMap::new();
        for unit in &doc.resources.composite_graphic_units {
            composites.entry(unit.id).or_insert(unit);
        }
        Self {
            doc,
            fonts: FontResolver::with_bundled(&doc.resources.fonts, &opts.fallback_fonts),
            composites,
            limits: opts.limits.clone(),
        }
    }

    pub fn extract_page(&mut self, page_index: usize) -> Result<PageText> {
        let doc = self.doc;
        let page = doc
            .pages
            .get(page_index)
            .ok_or_else(|| OfdError::Malformed(format!("no page {page_index}")))?;
        let area = page
            .area
            .unwrap_or(doc.page_area)
            .render_box()
            .ok_or_else(|| OfdError::Malformed("page has no area".into()))?;
        if !area.w.is_finite() || !area.h.is_finite() || area.w <= 0.0 || area.h <= 0.0 {
            return Err(OfdError::Malformed(format!("invalid page area {area:?}")));
        }

        let page_rect = Rect::new(0.0, 0.0, area.w, area.h);
        let root_transform = Matrix::new(1.0, 0.0, 0.0, 1.0, -area.x, -area.y);
        let mut ctx = ExtractCtx {
            extractor: self,
            spans: Vec::new(),
            objects_visited: 0,
            glyphs_visited: 0,
            composite_stack: Vec::new(),
        };

        for kind in [
            LayerKind::Background,
            LayerKind::Body,
            LayerKind::Foreground,
            LayerKind::Custom,
        ] {
            for layer in page.layers.iter().filter(|l| l.kind == kind) {
                for obj in &layer.objects {
                    ctx.visit_object(obj, root_transform, page_rect)?;
                }
            }
        }

        for annot in doc
            .annotations
            .iter()
            .filter(|a| a.page_id == page.id && a.visible)
        {
            for obj in &annot.objects {
                ctx.visit_object(obj, root_transform, page_rect)?;
            }
        }

        let lines = group_spans_into_lines(ctx.spans);
        let full_text = lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");

        Ok(PageText {
            page_index,
            width_mm: area.w,
            height_mm: area.h,
            lines,
            full_text,
        })
    }
}

struct ExtractCtx<'e, 'a> {
    extractor: &'e mut TextExtractor<'a>,
    spans: Vec<TextSpan>,
    objects_visited: u64,
    glyphs_visited: u64,
    composite_stack: Vec<u64>,
}

impl<'e, 'a> ExtractCtx<'e, 'a> {
    fn visit_object(
        &mut self,
        obj: &GraphicObject,
        parent_to_page: Matrix,
        clip_rect: Rect,
    ) -> Result<()> {
        self.objects_visited = self.objects_visited.saturating_add(1);
        if self.objects_visited > self.extractor.limits.max_rendered_objects {
            return Err(OfdError::ResourceLimit(
                "text extraction exceeded max object limit".into(),
            ));
        }

        match obj {
            GraphicObject::Text(t) if t.common.visible && t.common.alpha > 0 => {
                self.extract_text_object(t, parent_to_page, clip_rect)?;
            }
            GraphicObject::Group(children) => {
                for child in children {
                    self.visit_object(child, parent_to_page, clip_rect)?;
                }
            }
            GraphicObject::Composite(co) if co.common.visible && co.common.alpha > 0 => {
                if self.composite_stack.len() >= self.extractor.limits.max_composite_depth
                    || self.composite_stack.contains(&co.resource_id)
                {
                    return Ok(());
                }
                let Some(&unit) = self.extractor.composites.get(&co.resource_id) else {
                    return Ok(());
                };
                if !unit.width.is_finite()
                    || !unit.height.is_finite()
                    || unit.width <= 0.0
                    || unit.height <= 0.0
                {
                    return Ok(());
                }
                let placement =
                    translate(co.common.boundary.x, co.common.boundary.y).then(&parent_to_page);
                let boundary_page = transform_rect(
                    Rect::new(
                        0.0,
                        0.0,
                        co.common.boundary.w.max(0.0),
                        co.common.boundary.h.max(0.0),
                    ),
                    placement,
                );
                let Some(next_clip) = intersect_rect(clip_rect, boundary_page) else {
                    return Ok(());
                };
                let child_to_page = co.common.ctm.then(&placement);
                self.composite_stack.push(co.resource_id);
                for child in &unit.objects {
                    self.visit_object(child, child_to_page, next_clip)?;
                }
                self.composite_stack.pop();
            }
            _ => {}
        }
        Ok(())
    }

    fn extract_text_object(
        &mut self,
        t: &TextObject,
        parent_to_page: Matrix,
        clip_rect: Rect,
    ) -> Result<()> {
        if !t.font_size.is_finite()
            || t.font_size <= 0.0
            || !t.h_scale.is_finite()
            || t.h_scale <= 0.0
            || !t.common.boundary.w.is_finite()
            || !t.common.boundary.h.is_finite()
            || t.common.boundary.w <= 0.0
            || t.common.boundary.h <= 0.0
        {
            return Ok(());
        }

        let placement = translate(t.common.boundary.x, t.common.boundary.y).then(&parent_to_page);
        let boundary_page = transform_rect(
            Rect::new(0.0, 0.0, t.common.boundary.w, t.common.boundary.h),
            placement,
        );
        let Some(effective_clip) = intersect_rect(clip_rect, boundary_page) else {
            return Ok(());
        };
        let obj_to_page = t.common.ctm.then(&placement);

        // Resolve font metrics if available (optional: text extraction still works
        // accurately via DeltaX/DeltaY + font_size even when a font isn't loaded).
        let resolved = self
            .extractor
            .fonts
            .resolve_styled(t.font_id, t.weight, t.italic);
        let face_opt = resolved
            .as_ref()
            .and_then(|f| FontRef::from_index(&f.data, f.index).ok());
        let (asc_ratio, desc_ratio) = face_opt
            .as_ref()
            .and_then(|f| {
                let upem = f.head().ok()?.units_per_em();
                if upem == 0 {
                    return None;
                }
                let hhea = f.hhea().ok()?;
                let upem = f32::from(upem);
                let asc = (f32::from(hhea.ascender().to_i16()) / upem).clamp(0.65, 1.15);
                let desc = (f32::from(-hhea.descender().to_i16()) / upem).clamp(0.10, 0.40);
                Some((asc, desc))
            })
            .unwrap_or((0.88, 0.16));

        let ascent = t.font_size * asc_ratio;
        let descent = t.font_size * desc_ratio;
        let h_scale = t.h_scale;
        let read_direction = normalize_direction(t.read_direction);
        let vertical = read_direction == 90 || read_direction == 270;

        // Concatenate all source characters across runs so cross-run CGTransforms
        // slice the exact right source substring.
        let all_chars: Vec<char> = t.runs.iter().flat_map(|r| r.text.chars()).collect();
        let cg_index = cg_transform_index(&t.cg_transforms);

        let mut global_idx = 0usize;
        let mut covered_until = 0usize;

        for run in &t.runs {
            if !run.origin_x.is_finite()
                || !run.origin_y.is_finite()
                || run.delta_x.iter().any(|v| !v.is_finite())
                || run.delta_y.iter().any(|v| !v.is_finite())
            {
                continue;
            }
            let run_chars: Vec<char> = run.text.chars().collect();
            self.glyphs_visited = self.glyphs_visited.saturating_add(run_chars.len() as u64);
            if self.glyphs_visited > self.extractor.limits.max_rendered_glyphs {
                return Err(OfdError::ResourceLimit(
                    "text extraction exceeded max glyph limit".into(),
                ));
            }

            // Build paired (source_text, glyph_slot_count) clusters for this run,
            // honoring CGTransform code/glyph cardinalities (GB/T 33190 §11.4).
            let mut clusters: Vec<(String, usize)> = Vec::new();
            let mut idx = covered_until
                .saturating_sub(global_idx)
                .min(run_chars.len());
            while idx < run_chars.len() {
                let source_index = global_idx.saturating_add(idx);
                if let Some(cg) = cg_index.get(&source_index).copied() {
                    let code_count = cg.code_count.max(1);
                    let glyph_count = cg.glyph_count.max(1);
                    let end = source_index.saturating_add(code_count).min(all_chars.len());
                    if code_count == glyph_count {
                        for &ch in &all_chars[source_index..end] {
                            clusters.push((ch.to_string(), 1));
                        }
                    } else {
                        let s: String = all_chars[source_index..end].iter().collect();
                        clusters.push((s, glyph_count));
                    }
                    covered_until = covered_until.max(source_index.saturating_add(code_count));
                    idx = covered_until
                        .saturating_sub(global_idx)
                        .min(run_chars.len());
                    continue;
                }
                if source_index >= covered_until {
                    clusters.push((run_chars[idx].to_string(), 1));
                }
                idx += 1;
            }
            global_idx = global_idx.saturating_add(run_chars.len());

            let mut pen_x = run.origin_x;
            let mut pen_y = run.origin_y;
            let mut slot_k = 0usize;
            let mut char_boxes = Vec::with_capacity(clusters.len());

            for (cluster_text, slot_count) in clusters {
                let start_x = pen_x;
                let start_y = pen_y;
                let mut total_dx = 0.0_f32;
                let mut total_dy = 0.0_f32;

                for _ in 0..slot_count {
                    let fallback = if run.delta_x.is_empty() && run.delta_y.is_empty() {
                        let first_ch = cluster_text.chars().next().unwrap_or(' ');
                        let adv = estimate_char_advance(
                            first_ch,
                            face_opt.as_ref(),
                            t.font_size,
                            h_scale,
                        );
                        read_advance_vector(adv, read_direction)
                    } else {
                        (0.0, 0.0)
                    };
                    let dx = advance(&run.delta_x, slot_k, fallback.0);
                    let dy = advance(&run.delta_y, slot_k, fallback.1);
                    total_dx += dx;
                    total_dy += dy;
                    pen_x += dx;
                    pen_y += dy;
                    slot_k += 1;
                }

                let first_ch = cluster_text.chars().next().unwrap_or(' ');
                let nominal_w =
                    estimate_char_advance(first_ch, face_opt.as_ref(), t.font_size, h_scale);

                let obj_box = if vertical {
                    let h = if total_dy.abs() > 0.01 {
                        total_dy.abs().clamp(t.font_size * 0.4, t.font_size * 2.0)
                    } else {
                        t.font_size
                    };
                    let y0 = if read_direction == 270 {
                        start_y - h
                    } else {
                        start_y - ascent
                    };
                    Rect::new(
                        start_x - nominal_w * 0.1,
                        y0,
                        nominal_w.max(t.font_size * 0.5),
                        h,
                    )
                } else {
                    let w = if total_dx.abs() > 0.01 {
                        total_dx.abs().clamp(t.font_size * 0.2, t.font_size * 2.5)
                    } else {
                        nominal_w
                    };
                    let x0 = if read_direction == 180 {
                        start_x - w
                    } else {
                        start_x
                    };
                    Rect::new(x0, start_y - ascent, w, ascent + descent)
                };

                let page_box = transform_rect(obj_box, obj_to_page);
                let baseline_pt = obj_to_page.apply(Point::new(start_x, start_y));
                let adv_mm = if vertical {
                    total_dy.abs().max(page_box.h)
                } else {
                    total_dx.abs().max(page_box.w)
                };

                // Keep only characters whose box intersects the effective clip & page.
                if let Some(clipped) = intersect_rect(page_box, effective_clip) {
                    if clipped.w > 0.01 && clipped.h > 0.01 {
                        char_boxes.push(CharBox {
                            text: cluster_text,
                            bbox: clipped,
                            baseline: baseline_pt,
                            advance_mm: adv_mm,
                        });
                    }
                }
            }

            if !char_boxes.is_empty() {
                let text: String = char_boxes.iter().map(|c| c.text.as_str()).collect();
                if !text.trim().is_empty() {
                    let bbox = union_boxes(&char_boxes);
                    let baseline_origin = char_boxes[0].baseline;
                    let page_font_size = estimate_scaled_font_size(t.font_size, obj_to_page);
                    self.spans.push(TextSpan {
                        text,
                        bbox,
                        baseline_origin,
                        font_size_mm: page_font_size,
                        read_direction,
                        chars: char_boxes,
                    });
                }
            }
        }

        Ok(())
    }
}

fn estimate_char_advance(ch: char, face: Option<&FontRef>, font_size: f32, h_scale: f32) -> f32 {
    if let Some(face) = face {
        let upem = face.head().map(|h| h.units_per_em()).unwrap_or(0);
        if upem > 0 {
            if let Some(gid) = face.charmap().map(ch) {
                let gscale = font_size / f32::from(upem);
                return glyph_advance(gid, face, gscale, font_size) * h_scale;
            }
        }
    }
    if ch.is_ascii() {
        font_size * 0.55 * h_scale
    } else {
        font_size * h_scale
    }
}

fn estimate_scaled_font_size(font_size: f32, m: Matrix) -> f32 {
    let sy = (m.c * m.c + m.d * m.d).sqrt();
    let sx = (m.a * m.a + m.b * m.b).sqrt();
    let scale = if sy > 0.001 { sy } else { sx.max(1.0) };
    (font_size * scale).max(0.5)
}

fn translate(dx: f32, dy: f32) -> Matrix {
    Matrix::new(1.0, 0.0, 0.0, 1.0, dx, dy)
}

fn transform_rect(r: Rect, m: Matrix) -> Rect {
    let corners = [
        m.apply(Point::new(r.x, r.y)),
        m.apply(Point::new(r.x + r.w, r.y)),
        m.apply(Point::new(r.x, r.y + r.h)),
        m.apply(Point::new(r.x + r.w, r.y + r.h)),
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for p in corners {
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    Rect::new(
        min_x,
        min_y,
        (max_x - min_x).max(0.0),
        (max_y - min_y).max(0.0),
    )
}

fn intersect_rect(a: Rect, b: Rect) -> Option<Rect> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x + a.w).min(b.x + b.w);
    let y1 = (a.y + a.h).min(b.y + b.h);
    if x1 > x0 && y1 > y0 {
        Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
    } else {
        None
    }
}

fn union_rect(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.min(b.x);
    let y0 = a.y.min(b.y);
    let x1 = (a.x + a.w).max(b.x + b.w);
    let y1 = (a.y + a.h).max(b.y + b.h);
    Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

fn union_boxes(boxes: &[CharBox]) -> Rect {
    let mut r = boxes[0].bbox;
    for c in &boxes[1..] {
        r = union_rect(r, c.bbox);
    }
    r
}

fn group_spans_into_lines(spans: Vec<TextSpan>) -> Vec<TextLine> {
    let mut horiz: Vec<TextSpan> = Vec::new();
    let mut vert: Vec<TextSpan> = Vec::new();
    for s in spans {
        if s.read_direction == 90 || s.read_direction == 270 {
            vert.push(s);
        } else {
            horiz.push(s);
        }
    }

    let mut lines = Vec::new();

    // Horizontal lines: cluster by baseline_y, then sort within line by x.
    horiz.sort_by(|a, b| {
        a.baseline_origin
            .y
            .total_cmp(&b.baseline_origin.y)
            .then_with(|| a.bbox.x.total_cmp(&b.bbox.x))
    });
    let mut h_groups: Vec<(f32, f32, Vec<TextSpan>)> = Vec::new();
    for span in horiz {
        let by = span.baseline_origin.y;
        let fs = span.font_size_mm;
        if let Some(group) = h_groups
            .iter_mut()
            .rev()
            .find(|(gy, gfs, _)| (by - *gy).abs() <= 0.45 * fs.min(*gfs).max(1.0))
        {
            let n = group.2.len() as f32;
            group.0 = (group.0 * n + by) / (n + 1.0);
            group.1 = group.1.min(fs);
            group.2.push(span);
        } else {
            h_groups.push((by, fs, vec![span]));
        }
    }
    for (_, _, mut group) in h_groups {
        group.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
        lines.push(build_line(group, false));
    }

    // Vertical columns: cluster by center x, then sort top-to-bottom.
    vert.sort_by(|a, b| {
        a.bbox
            .x
            .total_cmp(&b.bbox.x)
            .then_with(|| a.bbox.y.total_cmp(&b.bbox.y))
    });
    let mut v_groups: Vec<(f32, f32, Vec<TextSpan>)> = Vec::new();
    for span in vert {
        let cx = span.bbox.x + span.bbox.w * 0.5;
        let fs = span.font_size_mm;
        if let Some(group) = v_groups
            .iter_mut()
            .rev()
            .find(|(gx, gfs, _)| (cx - *gx).abs() <= 0.55 * fs.min(*gfs).max(1.0))
        {
            group.2.push(span);
        } else {
            v_groups.push((cx, fs, vec![span]));
        }
    }
    for (_, _, mut group) in v_groups {
        group.sort_by(|a, b| a.bbox.y.total_cmp(&b.bbox.y));
        lines.push(build_line(group, true));
    }

    lines.sort_by(|a, b| {
        a.bbox
            .y
            .total_cmp(&b.bbox.y)
            .then_with(|| a.bbox.x.total_cmp(&b.bbox.x))
    });
    lines
}

fn build_line(spans: Vec<TextSpan>, vertical: bool) -> TextLine {
    let mut bbox = spans[0].bbox;
    let mut text = String::new();
    let mut prev_end: Option<f32> = None;
    let mut prev_fs = spans[0].font_size_mm;

    for span in &spans {
        bbox = union_rect(bbox, span.bbox);
        if let Some(end) = prev_end {
            let gap = if vertical {
                span.bbox.y - end
            } else {
                span.bbox.x - end
            };
            let avg_fs = (prev_fs + span.font_size_mm) * 0.5;
            let needs_space = gap > avg_fs * 0.35
                && !text.ends_with(char::is_whitespace)
                && !span.text.starts_with(char::is_whitespace);
            if needs_space {
                text.push(' ');
            }
        }
        text.push_str(&span.text);
        prev_end = Some(if vertical {
            span.bbox.y + span.bbox.h
        } else {
            span.bbox.x + span.bbox.w
        });
        prev_fs = span.font_size_mm;
    }

    TextLine {
        text,
        bbox,
        spans,
        vertical,
    }
}

fn search_line(
    page_index: usize,
    line_index: usize,
    line: &TextLine,
    needle: &[char],
    opts: SearchOptions,
    hits: &mut Vec<SearchHit>,
) {
    // Build a parallel mapping from each char in `line.text` to an optional Rect
    // (inserted synthetic spaces map to None).
    let mut line_chars: Vec<(char, Option<Rect>)> = Vec::new();
    let mut prev_end: Option<f32> = None;
    let mut prev_fs = line.spans.first().map(|s| s.font_size_mm).unwrap_or(3.0);

    for span in &line.spans {
        if let Some(end) = prev_end {
            let gap = if line.vertical {
                span.bbox.y - end
            } else {
                span.bbox.x - end
            };
            let avg_fs = (prev_fs + span.font_size_mm) * 0.5;
            let last_is_ws = line_chars.last().is_some_and(|(c, _)| c.is_whitespace());
            let next_is_ws = span.text.starts_with(char::is_whitespace);
            if gap > avg_fs * 0.35 && !last_is_ws && !next_is_ws {
                line_chars.push((' ', None));
            }
        }
        for cb in &span.chars {
            for ch in cb.text.chars() {
                line_chars.push((ch, Some(cb.bbox)));
            }
        }
        prev_end = Some(if line.vertical {
            span.bbox.y + span.bbox.h
        } else {
            span.bbox.x + span.bbox.w
        });
        prev_fs = span.font_size_mm;
    }

    // Build normalized stream tracking original char index in `line_chars`.
    let mut norm: Vec<(char, usize)> = Vec::with_capacity(line_chars.len());
    for (orig_idx, &(ch, _)) in line_chars.iter().enumerate() {
        if opts.case_sensitive {
            norm.push((ch, orig_idx));
        } else {
            for lc in ch.to_lowercase() {
                norm.push((lc, orig_idx));
            }
        }
    }

    if needle.len() > norm.len() {
        return;
    }

    let mut pos = 0usize;
    while pos + needle.len() <= norm.len() {
        let matched = needle
            .iter()
            .enumerate()
            .all(|(k, &nc)| norm[pos + k].0 == nc);
        if matched {
            let orig_start = norm[pos].1;
            let orig_end = norm[pos + needle.len() - 1].1 + 1;
            let mut rects: Vec<Rect> = Vec::new();
            for &(_, rect_opt) in &line_chars[orig_start..orig_end] {
                if let Some(r) = rect_opt {
                    if let Some(last) = rects.last_mut() {
                        // Merge horizontally overlapping or adjacent boxes on the same line.
                        let tol = r.h.max(last.h) * 0.6;
                        if !line.vertical
                            && r.x <= last.x + last.w + tol
                            && r.x + r.w >= last.x - tol
                        {
                            *last = union_rect(*last, r);
                            continue;
                        }
                    }
                    rects.push(r);
                }
            }
            if rects.is_empty() {
                rects.push(line.bbox);
            }
            let snippet_start = orig_start.saturating_sub(16);
            let snippet_end = (orig_end + 16).min(line_chars.len());
            let snippet: String = line_chars[snippet_start..snippet_end]
                .iter()
                .map(|(c, _)| *c)
                .collect();

            hits.push(SearchHit {
                page_index,
                line_index,
                char_start: orig_start,
                char_len: orig_end - orig_start,
                snippet,
                rects,
            });
            pos += needle.len();
        } else {
            pos += 1;
        }
    }
}
