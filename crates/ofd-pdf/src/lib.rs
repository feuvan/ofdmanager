//! Streaming, O(1)-memory searchable PDF export and verification report
//! generation for OFD documents.
//!
//! Pure Rust (no filesystem, threading, or UI dependencies): callers pass a
//! parsed [`ofdmanager_core::Document`] and write to any [`std::io::Write`] sink.

mod font;
pub mod report;
pub mod searchable;

pub use report::{
    export_verification_report_json, export_verification_report_pdf, VerificationReportMeta,
};
pub use searchable::{
    export_pdf, parse_page_range, PdfExportOptions, PdfExportProgress, PdfExportSummary,
};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum PdfError {
    #[error("OFD error: {0}")]
    Ofd(#[from] ofdmanager_core::OfdError),
    #[error("invalid export option: {0}")]
    InvalidOption(String),
    #[error("PDF export cancelled")]
    Cancelled,
    #[error("image encoding failed: {0}")]
    ImageEncode(String),
    #[error("font embedding failed: {0}")]
    Font(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, PdfError>;
