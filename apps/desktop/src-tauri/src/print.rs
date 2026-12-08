use std::path::Path;

#[cfg(target_os = "macos")]
extern "C" {
    fn ofd_macos_print_pdf(
        pdf_path_utf8: *const std::ffi::c_char,
        job_title_utf8: *const std::ffi::c_char,
        delete_after: std::ffi::c_int,
    ) -> std::ffi::c_int;
}

/// Present the native OS print dialog for a 1:1 mm PDF generated for printing.
/// On macOS this opens `NSPrintOperation` (`kPDFPrintPageScaleNone`) attached to
/// the current window and deletes `pdf_path` automatically after printing.
pub fn print_pdf_file(pdf_path: &Path, job_title: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::CString;
        let path_c = CString::new(pdf_path.to_string_lossy().as_bytes())
            .map_err(|_| "打印文件路径包含无效字符".to_string())?;
        let title_c = CString::new(job_title.as_bytes())
            .unwrap_or_else(|_| CString::new("OFD Document").unwrap());
        let rc = unsafe { ofd_macos_print_pdf(path_c.as_ptr(), title_c.as_ptr(), 1) };
        if rc != 0 {
            let _ = std::fs::remove_file(pdf_path);
            return Err(format!("无法启动系统打印面板（错误码 {rc}）"));
        }
        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = job_title;
        // Fallback on Windows/Linux: open the exact 1:1 mm print PDF with the system viewer/printer.
        #[cfg(target_os = "windows")]
        let status = std::process::Command::new("cmd")
            .args(["/C", "start", "", &pdf_path.to_string_lossy()])
            .status();
        #[cfg(not(target_os = "windows"))]
        let status = std::process::Command::new("xdg-open")
            .arg(pdf_path)
            .status();
        status
            .map_err(|e| format!("无法调用系统打印程序：{e}"))
            .and_then(|s| {
                if s.success() {
                    Ok(())
                } else {
                    Err("系统打印程序返回失败状态".to_string())
                }
            })
    }
}
