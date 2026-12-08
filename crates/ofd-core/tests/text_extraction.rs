//! Integration tests for pure-Rust text extraction and full-document search.

use std::path::PathBuf;

use ofdmanager_core::geom::{Matrix, Rect};
use ofdmanager_core::model::*;
use ofdmanager_core::text::{
    extract_document_text, extract_page_text, search_document, SearchOptions,
};

fn fixture_doc(name: &str) -> Document {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name);
    let bytes = std::fs::read(&path).expect("read fixture");
    let mut pkg = ofdmanager_core::open(bytes).expect("parse fixture");
    pkg.documents.remove(0)
}

#[test]
fn extracts_readable_text_and_valid_boxes_from_real_fixtures() {
    for name in [
        "helloworld.ofd",
        "invoice-like.ofd",
        "outline-actions.ofd",
        "zsbk.ofd",
    ] {
        let doc = fixture_doc(name);
        let pages = extract_document_text(&doc).expect("extract document text");
        assert_eq!(pages.len(), doc.pages.len());

        let total_chars: usize = pages.iter().map(|p| p.full_text.chars().count()).sum();
        assert!(total_chars > 0, "{name}: expected non-empty extracted text");

        for page in &pages {
            for line in &page.lines {
                assert!(line.bbox.w > 0.0 && line.bbox.h > 0.0);
                for span in &line.spans {
                    for cb in &span.chars {
                        assert!(cb.bbox.x.is_finite() && cb.bbox.y.is_finite());
                        assert!(cb.bbox.w > 0.0 && cb.bbox.h > 0.0);
                        assert!(
                            cb.bbox.x >= -0.05
                                && cb.bbox.y >= -0.05
                                && cb.bbox.x + cb.bbox.w <= page.width_mm + 0.05
                                && cb.bbox.y + cb.bbox.h <= page.height_mm + 0.05,
                            "{name} page {}: char {:?} box {:?} out of page {}x{}",
                            page.page_index,
                            cb.text,
                            cb.bbox,
                            page.width_mm,
                            page.height_mm
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn helloworld_and_invoice_search_find_expected_hits() {
    let hw = fixture_doc("helloworld.ofd");
    let page0 = extract_page_text(&hw, 0).unwrap();
    let hits = search_document(
        &hw,
        "ofd reader",
        SearchOptions {
            case_sensitive: false,
        },
    )
    .unwrap();
    assert!(
        !hits.is_empty(),
        "expected 'OFD Reader' hit in helloworld.ofd, got full_text: {:?}",
        page0.full_text
    );
    assert_eq!(hits[0].page_index, 0);
    assert!(!hits[0].rects.is_empty());
    let zh_hits = search_document(&hw, "你好呀", SearchOptions::default()).unwrap();
    assert_eq!(zh_hits.len(), 1);

    let inv = fixture_doc("invoice-like.ofd");
    let inv_page = extract_page_text(&inv, 0).unwrap();
    assert!(
        inv_page.full_text.contains("发票") || inv_page.full_text.contains("税"),
        "expected Chinese invoice text, got: {}",
        &inv_page.full_text[..inv_page.full_text.len().min(300)]
    );
}

#[test]
fn cgtransform_ligature_and_composite_and_vertical_text_extract_accurately() {
    let mut doc = Document::default();
    doc.page_area.physical_box = Some(Rect::new(0.0, 0.0, 210.0, 297.0));

    // Composite unit containing text
    doc.resources
        .composite_graphic_units
        .push(CompositeGraphicUnit {
            id: 99,
            width: 80.0,
            height: 20.0,
            objects: vec![GraphicObject::Text(TextObject {
                common: GraphicCommon {
                    id: 101,
                    boundary: Rect::new(5.0, 2.0, 70.0, 15.0),
                    visible: true,
                    alpha: 255,
                    ctm: Matrix::IDENTITY,
                    ..Default::default()
                },
                font_id: 1,
                font_size: 4.0,
                h_scale: 1.0,
                fill: true,
                stroke: false,
                read_direction: Direction(0),
                char_direction: Direction(0),
                weight: 400,
                italic: false,
                fill_color: None,
                stroke_color: None,
                cg_transforms: vec![],
                runs: vec![TextRun {
                    text: "CompositeOK".into(),
                    origin_x: 0.0,
                    origin_y: 8.0,
                    delta_x: vec![2.5],
                    delta_y: vec![],
                }],
            })],
        });

    let page = Page {
        id: 1,
        area: None,
        layers: vec![Layer {
            id: 1,
            kind: LayerKind::Body,
            draw_param: None,
            objects: vec![
                // Ligature CGTransform: 2 chars "fi" -> 1 glyph slot, followed by "le"
                GraphicObject::Text(TextObject {
                    common: GraphicCommon {
                        id: 1,
                        boundary: Rect::new(10.0, 10.0, 100.0, 20.0),
                        visible: true,
                        alpha: 255,
                        ctm: Matrix::IDENTITY,
                        ..Default::default()
                    },
                    font_id: 1,
                    font_size: 5.0,
                    h_scale: 1.0,
                    fill: true,
                    stroke: false,
                    read_direction: Direction(0),
                    char_direction: Direction(0),
                    weight: 400,
                    italic: false,
                    fill_color: None,
                    stroke_color: None,
                    cg_transforms: vec![CgTransform {
                        code_position: 0,
                        code_count: 2,
                        glyphs: vec![42],
                        glyph_count: 1,
                    }],
                    runs: vec![TextRun {
                        text: "file".into(),
                        origin_x: 0.0,
                        origin_y: 10.0,
                        delta_x: vec![4.0, 2.5, 2.5],
                        delta_y: vec![],
                    }],
                }),
                // Composite reference placed at (10, 40)
                GraphicObject::Composite(CompositeObject {
                    common: GraphicCommon {
                        id: 2,
                        boundary: Rect::new(10.0, 40.0, 80.0, 20.0),
                        visible: true,
                        alpha: 255,
                        ctm: Matrix::IDENTITY,
                        ..Default::default()
                    },
                    resource_id: 99,
                }),
                // Vertical text column
                GraphicObject::Text(TextObject {
                    common: GraphicCommon {
                        id: 3,
                        boundary: Rect::new(150.0, 10.0, 20.0, 60.0),
                        visible: true,
                        alpha: 255,
                        ctm: Matrix::IDENTITY,
                        ..Default::default()
                    },
                    font_id: 1,
                    font_size: 5.0,
                    h_scale: 1.0,
                    fill: true,
                    stroke: false,
                    read_direction: Direction(90),
                    char_direction: Direction(0),
                    weight: 400,
                    italic: false,
                    fill_color: None,
                    stroke_color: None,
                    cg_transforms: vec![],
                    runs: vec![TextRun {
                        text: "竖排测试".into(),
                        origin_x: 5.0,
                        origin_y: 8.0,
                        delta_x: vec![],
                        delta_y: vec![6.0],
                    }],
                }),
            ],
        }],
        actions: vec![],
    };
    doc.pages.push(page);

    let extracted = extract_page_text(&doc, 0).unwrap();
    assert!(
        extracted.full_text.contains("file"),
        "got: {}",
        extracted.full_text
    );
    assert!(
        extracted.full_text.contains("CompositeOK"),
        "got: {}",
        extracted.full_text
    );
    assert!(
        extracted.full_text.contains("竖排测试"),
        "got: {}",
        extracted.full_text
    );

    let hits = search_document(&doc, "file", SearchOptions::default()).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].rects.len(), 1);
    // "file" starts near x=10mm, width ~ 4 + 2.5 + 2.5 = 9mm
    assert!((hits[0].rects[0].x - 10.0).abs() < 1.0);
}
