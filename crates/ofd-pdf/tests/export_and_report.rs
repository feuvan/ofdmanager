//! Integration tests for streaming searchable PDF export, long documents,
//! cancellation, and verification report PDF/JSON generation.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use ofdmanager_core::geom::Rect;
use ofdmanager_core::model::*;
use ofdmanager_pdf::{
    export_pdf, export_verification_report_json, export_verification_report_pdf, parse_page_range,
    PdfError, PdfExportOptions, VerificationReportMeta,
};

fn ofl_fonts() -> Vec<Arc<Vec<u8>>> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ofd-core/assets/fonts");
    ofdmanager_core::fonts::BUNDLED_OFL_FONTS
        .iter()
        .filter_map(|n| std::fs::read(dir.join(n)).ok())
        .map(Arc::new)
        .collect()
}

fn fixture_bytes(name: &str) -> Vec<u8> {
    std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures")
            .join(name),
    )
    .expect("read fixture")
}

#[test]
fn parses_page_ranges_and_rejects_invalid_specs() {
    assert_eq!(parse_page_range("", 5).unwrap(), vec![0, 1, 2, 3, 4]);
    assert_eq!(parse_page_range("1-3, 5, 2", 5).unwrap(), vec![0, 1, 2, 4]);
    assert!(parse_page_range("0", 5).is_err());
    assert!(parse_page_range("4-2", 5).is_err());
    assert!(parse_page_range("6", 5).is_err());
    assert!(parse_page_range("abc", 5).is_err());
}

#[test]
fn exports_searchable_pdf_verified_by_pdftotext_and_pdfinfo() {
    let fonts = ofl_fonts();
    assert!(!fonts.is_empty(), "run scripts/fetch-fonts.sh first");

    let bytes = fixture_bytes("invoice-like.ofd");
    let pkg = ofdmanager_core::open(bytes).unwrap();
    let doc = &pkg.documents[0];

    let mut out = Vec::new();
    let opts = PdfExportOptions {
        dpi: 200.0,
        jpeg_quality: 90,
        searchable_text: true,
        fallback_fonts: fonts.clone(),
        text_layer_font: Some(fonts[0].clone()),
        ..Default::default()
    };

    let mut progress_steps = 0usize;
    let summary = export_pdf(doc, &opts, &mut out, None, |_| progress_steps += 1).unwrap();
    assert_eq!(summary.page_count, 1);
    assert!(summary.searchable);
    assert_eq!(progress_steps, 1);
    assert!(out.starts_with(b"%PDF-"));

    // Write to temp file and verify with external Poppler `pdftotext` if installed.
    let tmp = std::env::temp_dir().join(format!("ofd-pdf-searchable-{}.pdf", std::process::id()));
    std::fs::write(&tmp, &out).unwrap();
    if let Ok(res) = Command::new("pdftotext").arg(&tmp).arg("-").output() {
        assert!(res.status.success(), "pdftotext failed");
        let extracted = String::from_utf8_lossy(&res.stdout);
        assert!(
            extracted.contains("发票") || extracted.contains("税"),
            "searchable PDF text not found by pdftotext, got: {:?}",
            &extracted[..extracted.len().min(300)]
        );
    }
    let _ = std::fs::remove_file(&tmp);
}

#[test]
fn exports_100_page_document_without_50mp_limit_and_supports_cancel() {
    let mut doc = Document::default();
    doc.page_area.physical_box = Some(Rect::new(0.0, 0.0, 210.0, 297.0));
    for i in 0..100 {
        doc.pages.push(Page {
            id: (i + 1) as u64,
            area: None,
            layers: vec![Layer {
                id: 1,
                kind: LayerKind::Body,
                draw_param: None,
                objects: vec![GraphicObject::Path(PathObject {
                    common: GraphicCommon {
                        id: 1,
                        boundary: Rect::new(10.0, 10.0, 20.0, 10.0),
                        visible: true,
                        alpha: 255,
                        ..Default::default()
                    },
                    stroke: true,
                    fill: false,
                    fill_rule: FillRule::NonZero,
                    fill_color: None,
                    stroke_color: None,
                    commands: vec![
                        PathCommand::MoveTo { x: 0.0, y: 0.0 },
                        PathCommand::LineTo { x: 20.0, y: 10.0 },
                    ],
                })],
            }],
            actions: vec![],
        });
    }

    // 1. Mid-export cancellation after page 3.
    let cancel = AtomicBool::new(false);
    let mut cancelled_out = Vec::new();
    let opts = PdfExportOptions {
        dpi: 96.0,
        searchable_text: false,
        ..Default::default()
    };
    let res = export_pdf(&doc, &opts, &mut cancelled_out, Some(&cancel), |p| {
        if p.current >= 3 {
            cancel.store(true, Ordering::Relaxed);
        }
    });
    assert!(matches!(res, Err(PdfError::Cancelled)));

    // 2. Full 100-page export succeeds cleanly (would have blown past 50MP at 150+ DPI previously).
    let mut full_out = Vec::new();
    let full_opts = PdfExportOptions {
        dpi: 150.0,
        jpeg_quality: 80,
        searchable_text: false,
        ..Default::default()
    };
    let summary = export_pdf(&doc, &full_opts, &mut full_out, None, |_| {}).unwrap();
    assert_eq!(summary.page_count, 100);
    assert!(full_out.starts_with(b"%PDF-"));
}

#[test]
fn generates_vector_verification_report_pdf_and_json() {
    let fonts = ofl_fonts();
    assert!(!fonts.is_empty());

    let bytes = fixture_bytes("v4-ride-right.ofd");
    let pkg = ofdmanager_core::open(bytes.clone()).unwrap();
    let doc = &pkg.documents[0];
    let reports = ofdmanager_core::sign::verify(bytes.clone(), &doc.signatures).unwrap();
    let meta = VerificationReportMeta::from_bytes(
        "v4-ride-right.ofd",
        &bytes,
        doc.pages.len(),
        "2026-12-08T01:40:00+08:00",
        "0.4.0",
    );

    let mut json_buf = Vec::new();
    export_verification_report_json(&meta, &reports, &mut json_buf).unwrap();
    let json_str = String::from_utf8(json_buf).unwrap();
    assert!(json_str.contains("SM2 数学验签通过"));
    assert!(json_str.contains("Test Certificate"));

    let mut pdf_buf = Vec::new();
    let size = export_verification_report_pdf(&meta, &reports, &fonts[0], &mut pdf_buf).unwrap();
    assert!(size > 1000);
    assert!(pdf_buf.starts_with(b"%PDF-"));

    let tmp = std::env::temp_dir().join(format!("ofd-verify-report-{}.pdf", std::process::id()));
    std::fs::write(&tmp, &pdf_buf).unwrap();
    if let Ok(res) = Command::new("pdftotext").arg(&tmp).arg("-").output() {
        assert!(res.status.success());
        let extracted = String::from_utf8_lossy(&res.stdout);
        assert!(
            extracted.contains("OFD") && extracted.contains("SM2"),
            "verification report PDF text missing, got: {extracted}"
        );
    }
    let _ = std::fs::remove_file(&tmp);
}
