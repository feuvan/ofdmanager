//! Persistent OFD trust store and official NRCAC / China Tax CA & CRL sync.
//!
//! Security model:
//! 1. Official national root CAs (NRCAC SM2/RSA roots + China Tax CA bundle) are
//!    compiled directly into `ofd-core` via `include_bytes!` (read-only `.rodata`)
//!    so local filesystem hooks cannot replace or disable the root of trust.
//! 2. Synced operating / application CAs (`yyCAzs`) and CRLs (`zszxlb`) fetched
//!    from `https://www.rootca.gov.cn` are cryptographically verified against the
//!    root CAs **both** at download time and again whenever reloaded from disk,
//!    together with a SHA-256 integrity check against the recorded fingerprint.
//! 3. All HTTP requests enforce HTTPS and a strict host allowlist (including
//!    across HTTP redirects).

use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use ofdmanager_core::sign::{
    builtin_app_ca_anchors, builtin_root_anchors, inspect_certificate_der, inspect_crl_der,
    parse_crls_pem_or_der, parse_trust_anchors_pem_or_der, verify_cert_chains_to_any,
    verify_cert_self_signed, verify_cert_signed_by_any, verify_crl_signed_by_any,
};
use reqwest::{blocking::Client, redirect};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

const INDEX_FILE: &str = "index.json";
const CRL_INDEX_FILE: &str = "crls-index.json";
const SYNC_STATE_FILE: &str = "sync-state.json";
const MAX_CERT_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_REMOTE_BYTES: usize = 4 * 1024 * 1024;
const MAX_FEED_PAGES: usize = 50;
pub const DEFAULT_AUTO_SYNC_INTERVAL_SECS: u64 = 24 * 60 * 60;

const ALLOWED_SYNC_HOSTS: &[&str] = &["www.rootca.gov.cn", "inv-veri.chinatax.gov.cn"];

const NRCAC_ROOT_FEEDS: &[&str] = &[
    "https://www.rootca.gov.cn/CAzs/gCAzs/gjdzrzgzsyqh/NewsList_0.json",
    "https://www.rootca.gov.cn/CAzs/gCAzs/gjdzrzgzswyq/NewsList_0.json",
];
const CHINATAX_P7B_URL: &str =
    "https://inv-veri.chinatax.gov.cn/fpcygzfw/static_res/files/download/zhfwpt/taxca.p7b";
const NRCAC_APP_CA_FEED_PREFIX: &str = "https://www.rootca.gov.cn/CAzs/yyCAzs/NewsList_";
const NRCAC_CRL_FEED_URL: &str = "https://www.rootca.gov.cn/CAzs/zszxlb/NewsList_0.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AnchorCategory {
    Root,
    AppCa,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrustOrigin {
    Builtin,
    Synced,
    Manual,
}

fn default_origin_manual() -> TrustOrigin {
    TrustOrigin::Manual
}

fn default_category_root() -> AnchorCategory {
    AnchorCategory::Root
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredAnchorRecord {
    pub fingerprint: String,
    pub file_name: String,
    pub source_name: String,
    pub enabled: bool,
    pub added_at: String,
    pub subject_cn: Option<String>,
    pub subject_org: Option<String>,
    pub subject_ou: Option<String>,
    pub issuer_cn: Option<String>,
    pub issuer_org: Option<String>,
    pub serial_hex: String,
    pub not_before: String,
    pub not_after: String,
    pub public_key_alg: String,
    pub self_signed: bool,
    pub is_ca: bool,
    #[serde(default = "default_category_root")]
    pub category: AnchorCategory,
    #[serde(default = "default_origin_manual")]
    pub origin: TrustOrigin,
    #[serde(default)]
    pub source_url: Option<String>,
    #[serde(default)]
    pub immutable: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportTrustAnchorsResult {
    pub added: usize,
    pub skipped_duplicates: usize,
    pub anchors: Vec<StoredAnchorRecord>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredCrlRecord {
    pub fingerprint: String,
    pub file_name: String,
    pub source_name: String,
    pub enabled: bool,
    pub added_at: String,
    pub issuer_cn: Option<String>,
    pub issuer_org: Option<String>,
    pub this_update: String,
    pub next_update: Option<String>,
    pub revoked_count: usize,
    pub signature_alg: String,
    #[serde(default = "default_origin_manual")]
    pub origin: TrustOrigin,
    #[serde(default)]
    pub source_url: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportCrlsResult {
    pub added: usize,
    pub skipped_duplicates: usize,
    pub crls: Vec<StoredCrlRecord>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustSyncState {
    pub last_roots_sync_at: Option<String>,
    pub last_app_cas_sync_at: Option<String>,
    pub last_crls_sync_at: Option<String>,
    pub last_sync_epoch_secs: Option<u64>,
    pub last_error: Option<String>,
    #[serde(default = "default_true")]
    pub auto_sync_enabled: bool,
}

impl Default for TrustSyncState {
    fn default() -> Self {
        Self {
            last_roots_sync_at: None,
            last_app_cas_sync_at: None,
            last_crls_sync_at: None,
            last_sync_epoch_secs: None,
            last_error: None,
            auto_sync_enabled: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncRequest {
    #[serde(default = "default_true")]
    pub roots: bool,
    #[serde(default = "default_true")]
    pub app_cas: bool,
    #[serde(default = "default_true")]
    pub crls: bool,
    #[serde(default)]
    pub force: bool,
}

impl Default for SyncRequest {
    fn default() -> Self {
        Self {
            roots: true,
            app_cas: true,
            crls: true,
            force: false,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncSummary {
    pub roots_added: usize,
    pub roots_skipped: usize,
    pub app_cas_added: usize,
    pub app_cas_skipped: usize,
    pub app_cas_rejected: usize,
    pub crls_updated: usize,
    pub crls_skipped: usize,
    pub crls_rejected: usize,
    pub warnings: Vec<String>,
    pub sync_state: TrustSyncState,
    pub anchors: Vec<StoredAnchorRecord>,
    pub crls: Vec<StoredCrlRecord>,
}

#[derive(Clone, Debug, Default)]
pub struct EffectiveTrustMaterial {
    pub trust_anchors: Vec<Vec<u8>>,
    pub crls: Vec<Vec<u8>>,
}

fn index_path(store_dir: &Path) -> PathBuf {
    store_dir.join(INDEX_FILE)
}

fn crl_index_path(store_dir: &Path) -> PathBuf {
    store_dir.join(CRL_INDEX_FILE)
}

fn sync_state_path(store_dir: &Path) -> PathBuf {
    store_dir.join(SYNC_STATE_FILE)
}

fn cert_file_name(fingerprint: &str) -> String {
    let hex: String = fingerprint
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    format!("{hex}.der")
}

fn crl_file_name(fingerprint: &str) -> String {
    let hex: String = fingerprint
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    format!("{hex}.crl")
}

fn sha256_colon_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn now_iso8601_utc() -> String {
    let secs = now_epoch_secs();
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let ss = rem % 60;
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

/// Build the immutable, compiled-in national root CA and NRCAC-chained
/// operating/sub-CA records directly from read-only binary `.rodata`.
pub fn builtin_anchor_records() -> Vec<StoredAnchorRecord> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (category, items) in [
        (AnchorCategory::Root, builtin_root_anchors()),
        (AnchorCategory::AppCa, builtin_app_ca_anchors()),
    ] {
        for item in items {
            let Some(info) = inspect_certificate_der(&item.der) else {
                continue;
            };
            if !seen.insert(info.sha256_fingerprint.clone()) {
                continue;
            }
            out.push(StoredAnchorRecord {
                fingerprint: info.sha256_fingerprint,
                file_name: String::new(),
                source_name: item.label.to_string(),
                enabled: true,
                added_at: "内置".to_string(),
                subject_cn: info.subject_cn,
                subject_org: info.subject_org,
                subject_ou: info.subject_ou,
                issuer_cn: info.issuer_cn,
                issuer_org: info.issuer_org,
                serial_hex: info.serial_hex,
                not_before: info.not_before,
                not_after: info.not_after,
                public_key_alg: info.public_key_alg,
                self_signed: info.self_signed,
                is_ca: info.is_ca,
                category,
                origin: TrustOrigin::Builtin,
                source_url: Some(item.source_url.to_string()),
                immutable: true,
            });
        }
    }
    out
}

fn builtin_root_fingerprint_set() -> HashSet<String> {
    builtin_anchor_records()
        .into_iter()
        .map(|r| r.fingerprint)
        .collect()
}

fn list_disk_anchors(store_dir: &Path) -> Result<Vec<StoredAnchorRecord>, String> {
    let path = index_path(store_dir);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw =
        fs::read_to_string(&path).map_err(|e| format!("无法读取本地根证书信任库索引：{e}"))?;
    let mut records: Vec<StoredAnchorRecord> =
        serde_json::from_str(&raw).map_err(|e| format!("本地根证书信任库索引格式损坏：{e}"))?;
    let builtin_fps = builtin_root_fingerprint_set();
    records.retain(|rec| {
        !rec.file_name.is_empty()
            && !builtin_fps.contains(&rec.fingerprint)
            && store_dir.join(&rec.file_name).is_file()
    });
    for rec in &mut records {
        rec.immutable = false;
        if rec.origin == TrustOrigin::Builtin {
            rec.origin = TrustOrigin::Manual;
        }
    }
    Ok(records)
}

/// Return all trust anchors: immutable compiled-in national roots first,
/// followed by synced and manually imported certificates from disk.
pub fn list_anchors(store_dir: &Path) -> Result<Vec<StoredAnchorRecord>, String> {
    let mut all = builtin_anchor_records();
    all.extend(list_disk_anchors(store_dir)?);
    Ok(all)
}

fn save_index(store_dir: &Path, disk_records: &[StoredAnchorRecord]) -> Result<(), String> {
    fs::create_dir_all(store_dir)
        .map_err(|e| format!("无法创建根证书信任库目录 {}：{e}", store_dir.display()))?;
    let json = serde_json::to_vec_pretty(disk_records)
        .map_err(|e| format!("序列化根证书索引失败：{e}"))?;
    write_atomic(&index_path(store_dir), &json)
}

fn save_crl_index(store_dir: &Path, records: &[StoredCrlRecord]) -> Result<(), String> {
    fs::create_dir_all(store_dir)
        .map_err(|e| format!("无法创建根证书信任库目录 {}：{e}", store_dir.display()))?;
    let json =
        serde_json::to_vec_pretty(records).map_err(|e| format!("序列化 CRL 索引失败：{e}"))?;
    write_atomic(&crl_index_path(store_dir), &json)
}

pub fn load_sync_state(store_dir: &Path) -> TrustSyncState {
    let path = sync_state_path(store_dir);
    let Ok(raw) = fs::read_to_string(path) else {
        return TrustSyncState::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_sync_state(store_dir: &Path, state: &TrustSyncState) -> Result<(), String> {
    fs::create_dir_all(store_dir)
        .map_err(|e| format!("无法创建根证书信任库目录 {}：{e}", store_dir.display()))?;
    let json = serde_json::to_vec_pretty(state).map_err(|e| format!("序列化同步状态失败：{e}"))?;
    write_atomic(&sync_state_path(store_dir), &json)
}

pub fn set_auto_sync_enabled(store_dir: &Path, enabled: bool) -> Result<TrustSyncState, String> {
    let mut state = load_sync_state(store_dir);
    state.auto_sync_enabled = enabled;
    save_sync_state(store_dir, &state)?;
    Ok(state)
}

/// Returns true when auto-sync is enabled and the last sync either never ran or
/// is older than `max_age_secs`.
pub fn needs_auto_sync(store_dir: &Path, max_age_secs: u64) -> bool {
    let state = load_sync_state(store_dir);
    if !state.auto_sync_enabled {
        return false;
    }
    match state.last_sync_epoch_secs {
        None => true,
        Some(ts) => now_epoch_secs().saturating_sub(ts) >= max_age_secs,
    }
}

fn write_atomic(target: &Path, data: &[u8]) -> Result<(), String> {
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| format!("无法创建目录 {}：{e}", parent.display()))?;
    let tmp = parent.join(format!(
        ".trust-{}-{}.tmp",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let res = (|| {
        let mut f = fs::File::create(&tmp)
            .map_err(|e| format!("无法写入临时文件 {}：{e}", tmp.display()))?;
        f.write_all(data)
            .map_err(|e| format!("写入证书数据失败：{e}"))?;
        f.sync_all().map_err(|e| format!("落盘证书数据失败：{e}"))?;
        Ok::<(), String>(())
    })();
    if let Err(err) = res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    #[cfg(windows)]
    if target.exists() {
        let _ = fs::remove_file(target);
    }
    fs::rename(&tmp, target).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("保存信任库文件失败：{e}")
    })
}

pub fn import_anchor_files(
    store_dir: &Path,
    paths: &[String],
    added_at: &str,
) -> Result<ImportTrustAnchorsResult, String> {
    fs::create_dir_all(store_dir)
        .map_err(|e| format!("无法创建根证书信任库目录 {}：{e}", store_dir.display()))?;
    let builtin_fps = builtin_root_fingerprint_set();
    let mut disk_records = list_disk_anchors(store_dir)?;
    let mut added = 0usize;
    let mut skipped_duplicates = 0usize;

    for raw_path in paths {
        let trimmed = raw_path.trim();
        if trimmed.is_empty() {
            continue;
        }
        let path = Path::new(trimmed);
        let meta = fs::metadata(path).map_err(|e| format!("无法读取证书文件 {trimmed}：{e}"))?;
        if meta.len() > MAX_CERT_FILE_BYTES {
            return Err(format!("证书文件 {trimmed} 超过 16 MB 上限"));
        }
        let bytes = fs::read(path).map_err(|e| format!("无法读取证书文件 {trimmed}：{e}"))?;
        let ders = parse_trust_anchors_pem_or_der(&bytes);
        if ders.is_empty() {
            return Err(format!(
                "文件 {trimmed} 中未解析出有效的 X.509 / PKCS#7 (.p7b) 证书"
            ));
        }
        let source_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| trimmed.to_string());

        for der in ders {
            let Some(info) = inspect_certificate_der(&der) else {
                continue;
            };
            if builtin_fps.contains(&info.sha256_fingerprint)
                || disk_records
                    .iter()
                    .any(|existing| existing.fingerprint == info.sha256_fingerprint)
            {
                skipped_duplicates += 1;
                continue;
            }
            let file_name = cert_file_name(&info.sha256_fingerprint);
            write_atomic(&store_dir.join(&file_name), &der)?;
            let category = if info.self_signed {
                AnchorCategory::Root
            } else {
                AnchorCategory::AppCa
            };
            disk_records.push(StoredAnchorRecord {
                fingerprint: info.sha256_fingerprint,
                file_name,
                source_name: source_name.clone(),
                enabled: true,
                added_at: added_at.to_string(),
                subject_cn: info.subject_cn,
                subject_org: info.subject_org,
                subject_ou: info.subject_ou,
                issuer_cn: info.issuer_cn,
                issuer_org: info.issuer_org,
                serial_hex: info.serial_hex,
                not_before: info.not_before,
                not_after: info.not_after,
                public_key_alg: info.public_key_alg,
                self_signed: info.self_signed,
                is_ca: info.is_ca,
                category,
                origin: TrustOrigin::Manual,
                source_url: None,
                immutable: false,
            });
            added += 1;
        }
    }

    save_index(store_dir, &disk_records)?;
    Ok(ImportTrustAnchorsResult {
        added,
        skipped_duplicates,
        anchors: list_anchors(store_dir)?,
    })
}

pub fn toggle_anchor(
    store_dir: &Path,
    fingerprint: &str,
    enabled: bool,
) -> Result<Vec<StoredAnchorRecord>, String> {
    if builtin_root_fingerprint_set().contains(fingerprint) {
        return Err("内置国家根证书受防篡改保护，不能禁用或修改".to_string());
    }
    let mut disk_records = list_disk_anchors(store_dir)?;
    let Some(item) = disk_records
        .iter_mut()
        .find(|r| r.fingerprint == fingerprint)
    else {
        return Err(format!("未找到指纹为 {fingerprint} 的证书"));
    };
    item.enabled = enabled;
    save_index(store_dir, &disk_records)?;
    list_anchors(store_dir)
}

pub fn remove_anchor(
    store_dir: &Path,
    fingerprint: &str,
) -> Result<Vec<StoredAnchorRecord>, String> {
    if builtin_root_fingerprint_set().contains(fingerprint) {
        return Err("内置国家根证书受防篡改保护，不能删除".to_string());
    }
    let mut disk_records = list_disk_anchors(store_dir)?;
    let Some(pos) = disk_records
        .iter()
        .position(|r| r.fingerprint == fingerprint)
    else {
        return Err(format!("未找到指纹为 {fingerprint} 的证书"));
    };
    let removed = disk_records.remove(pos);
    let cert_path = store_dir.join(&removed.file_name);
    if cert_path.exists() {
        let _ = fs::remove_file(cert_path);
    }
    save_index(store_dir, &disk_records)?;
    list_anchors(store_dir)
}

pub fn list_crls(store_dir: &Path) -> Result<Vec<StoredCrlRecord>, String> {
    let path = crl_index_path(store_dir);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(&path).map_err(|e| format!("无法读取本地 CRL 索引：{e}"))?;
    let mut records: Vec<StoredCrlRecord> =
        serde_json::from_str(&raw).map_err(|e| format!("本地 CRL 索引格式损坏：{e}"))?;
    records.retain(|rec| store_dir.join(&rec.file_name).is_file());
    Ok(records)
}

pub fn import_crl_files(
    store_dir: &Path,
    paths: &[String],
    added_at: &str,
) -> Result<ImportCrlsResult, String> {
    fs::create_dir_all(store_dir)
        .map_err(|e| format!("无法创建根证书信任库目录 {}：{e}", store_dir.display()))?;
    let mut records = list_crls(store_dir)?;
    let mut added = 0usize;
    let mut skipped_duplicates = 0usize;

    for raw_path in paths {
        let trimmed = raw_path.trim();
        if trimmed.is_empty() {
            continue;
        }
        let path = Path::new(trimmed);
        let meta = fs::metadata(path).map_err(|e| format!("无法读取 CRL 文件 {trimmed}：{e}"))?;
        if meta.len() > MAX_CERT_FILE_BYTES {
            return Err(format!("CRL 文件 {trimmed} 超过 16 MB 上限"));
        }
        let bytes = fs::read(path).map_err(|e| format!("无法读取 CRL 文件 {trimmed}：{e}"))?;
        let ders = parse_crls_pem_or_der(&bytes);
        if ders.is_empty() {
            return Err(format!(
                "文件 {trimmed} 中未解析出有效的 X.509 注销列表 (.crl)"
            ));
        }
        let source_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| trimmed.to_string());

        for der in ders {
            let Some(info) = inspect_crl_der(&der) else {
                continue;
            };
            if records
                .iter()
                .any(|existing| existing.fingerprint == info.sha256_fingerprint)
            {
                skipped_duplicates += 1;
                continue;
            }
            let file_name = crl_file_name(&info.sha256_fingerprint);
            write_atomic(&store_dir.join(&file_name), &der)?;
            records.push(StoredCrlRecord {
                fingerprint: info.sha256_fingerprint,
                file_name,
                source_name: source_name.clone(),
                enabled: true,
                added_at: added_at.to_string(),
                issuer_cn: info.issuer_cn,
                issuer_org: info.issuer_org,
                this_update: info.this_update,
                next_update: info.next_update,
                revoked_count: info.revoked_count,
                signature_alg: info.signature_alg,
                origin: TrustOrigin::Manual,
                source_url: None,
            });
            added += 1;
        }
    }

    save_crl_index(store_dir, &records)?;
    Ok(ImportCrlsResult {
        added,
        skipped_duplicates,
        crls: records,
    })
}

pub fn toggle_crl(
    store_dir: &Path,
    fingerprint: &str,
    enabled: bool,
) -> Result<Vec<StoredCrlRecord>, String> {
    let mut records = list_crls(store_dir)?;
    let Some(item) = records.iter_mut().find(|r| r.fingerprint == fingerprint) else {
        return Err(format!("未找到指纹为 {fingerprint} 的注销列表"));
    };
    item.enabled = enabled;
    save_crl_index(store_dir, &records)?;
    Ok(records)
}

pub fn remove_crl(store_dir: &Path, fingerprint: &str) -> Result<Vec<StoredCrlRecord>, String> {
    let mut records = list_crls(store_dir)?;
    let Some(pos) = records.iter().position(|r| r.fingerprint == fingerprint) else {
        return Err(format!("未找到指纹为 {fingerprint} 的注销列表"));
    };
    let removed = records.remove(pos);
    let crl_path = store_dir.join(&removed.file_name);
    if crl_path.exists() {
        let _ = fs::remove_file(crl_path);
    }
    save_crl_index(store_dir, &records)?;
    Ok(records)
}

/// Load effective trust anchors + CRLs for verification with defense-in-depth
/// against local filesystem hooks:
/// - Compiled-in national roots and NRCAC-chained CWCA/AISINO sub-CAs are read
///   directly from `.rodata` (never disk).
/// - Every disk `.der` / `.crl` is checked against its recorded SHA-256.
/// - Every synced `AppCa` cert is cryptographically re-verified via multi-hop
///   chain walking (`Root → Level-1 OpCA → Level-2 SubCA`) against the trusted
///   root CAs before being admitted, and every synced `CRL` is re-verified
///   against the admitted CA pool.
pub fn load_effective_trust_material(
    store_dir: &Path,
    include_builtin_roots: bool,
) -> EffectiveTrustMaterial {
    let mut root_ders: Vec<Vec<u8>> = Vec::new();
    let mut extra_anchors: Vec<Vec<u8>> = Vec::new();
    let mut seen_anchors: HashSet<Vec<u8>> = HashSet::new();

    if include_builtin_roots {
        for b in builtin_root_anchors() {
            if seen_anchors.insert(b.der.clone()) {
                root_ders.push(b.der);
            }
        }
        for b in builtin_app_ca_anchors() {
            if seen_anchors.insert(b.der.clone()) {
                extra_anchors.push(b.der);
            }
        }
    }

    let disk_records = list_disk_anchors(store_dir).unwrap_or_default();

    // First pass: load enabled root CAs (manual or synced) whose SHA-256 matches.
    for rec in disk_records
        .iter()
        .filter(|r| r.enabled && r.category == AnchorCategory::Root)
    {
        let Ok(bytes) = fs::read(store_dir.join(&rec.file_name)) else {
            continue;
        };
        if sha256_colon_hex(&bytes) != rec.fingerprint {
            continue;
        }
        if seen_anchors.insert(bytes.clone()) {
            root_ders.push(bytes);
        }
    }

    // Second pass: read enabled operating/sub-CA candidates with SHA-256 integrity
    // verified against index metadata, then validate synced entries via multi-hop
    // cryptographic chain verification (`Root -> OpCA -> SubCA`) against `root_ders`.
    let mut disk_app_candidates: Vec<(TrustOrigin, Vec<u8>)> = Vec::new();
    for rec in disk_records
        .iter()
        .filter(|r| r.enabled && r.category == AnchorCategory::AppCa)
    {
        let Ok(bytes) = fs::read(store_dir.join(&rec.file_name)) else {
            continue;
        };
        if sha256_colon_hex(&bytes) != rec.fingerprint {
            continue;
        }
        disk_app_candidates.push((rec.origin, bytes));
    }

    let mut intermediate_pool: Vec<Vec<u8>> = extra_anchors.clone();
    intermediate_pool.extend(disk_app_candidates.iter().map(|(_, b)| b.clone()));

    for (origin, bytes) in disk_app_candidates {
        if origin == TrustOrigin::Synced
            && !verify_cert_chains_to_any(&bytes, &intermediate_pool, &root_ders)
        {
            continue;
        }
        if seen_anchors.insert(bytes.clone()) {
            extra_anchors.push(bytes);
        }
    }

    let mut trust_anchors = root_ders.clone();
    trust_anchors.extend(extra_anchors);

    // Load enabled CRLs with SHA-256 check; synced CRLs must verify against a root/CA.
    let mut crls: Vec<Vec<u8>> = Vec::new();
    let mut seen_crls: HashSet<Vec<u8>> = HashSet::new();
    for rec in list_crls(store_dir)
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r.enabled)
    {
        let Ok(bytes) = fs::read(store_dir.join(&rec.file_name)) else {
            continue;
        };
        if sha256_colon_hex(&bytes) != rec.fingerprint {
            continue;
        }
        if rec.origin == TrustOrigin::Synced && !verify_crl_signed_by_any(&bytes, &trust_anchors) {
            continue;
        }
        if seen_crls.insert(bytes.clone()) {
            crls.push(bytes);
        }
    }

    EffectiveTrustMaterial {
        trust_anchors,
        crls,
    }
}

// ---------------------------------------------------------------------------
// Official HTTPS Sync Engine (www.rootca.gov.cn + inv-veri.chinatax.gov.cn)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct RootCaNewsFeed {
    #[serde(default)]
    info: Vec<RootCaNewsItem>,
    #[serde(rename = "pageNum", default)]
    page_num: usize,
}

#[derive(Deserialize)]
struct RootCaNewsItem {
    #[serde(default)]
    title: String,
    #[serde(default)]
    sourcelink: String,
    #[serde(default)]
    relation: Vec<RootCaRelationItem>,
}

#[derive(Deserialize)]
struct RootCaRelationItem {
    #[serde(default)]
    title: String,
    #[serde(default)]
    sourcelink: String,
}

fn validate_allowed_url(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw.trim()).map_err(|e| format!("无效的同步 URL ({raw})：{e}"))?;
    if url.scheme() != "https" {
        return Err(format!("拒绝非 HTTPS 同步地址：{raw}"));
    }
    let host = url.host_str().unwrap_or_default();
    if !ALLOWED_SYNC_HOSTS.contains(&host) {
        return Err(format!("拒绝不在官方白名单中的主机：{host}"));
    }
    Ok(url)
}

fn build_http_client() -> Result<Client, String> {
    let policy = redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 3 {
            return attempt.error("重定向次数过多");
        }
        let u = attempt.url();
        if u.scheme() == "https" && ALLOWED_SYNC_HOSTS.contains(&u.host_str().unwrap_or_default()) {
            attempt.follow()
        } else {
            attempt.error("拒绝重定向到非官方白名单主机")
        }
    });
    Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(30))
        .redirect(policy)
        .user_agent(concat!("OFDManager/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("初始化 HTTPS 客户端失败：{e}"))
}

fn fetch_bounded_bytes(client: &Client, raw_url: &str) -> Result<Vec<u8>, String> {
    let url = validate_allowed_url(raw_url)?;
    let resp = client
        .get(url.clone())
        .send()
        .map_err(|e| format!("请求 {url} 失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("请求 {url} 返回 HTTP {}", resp.status().as_u16()));
    }
    let mut buf = Vec::new();
    let mut limited = resp.take((MAX_REMOTE_BYTES + 1) as u64);
    limited
        .read_to_end(&mut buf)
        .map_err(|e| format!("读取响应 {url} 失败：{e}"))?;
    if buf.len() > MAX_REMOTE_BYTES {
        return Err(format!("响应 {url} 超过安全大小上限"));
    }
    Ok(buf)
}

fn fetch_feed(client: &Client, raw_url: &str) -> Result<RootCaNewsFeed, String> {
    let bytes = fetch_bounded_bytes(client, raw_url)?;
    serde_json::from_slice(&bytes).map_err(|e| format!("解析官方列表 {raw_url} 失败：{e}"))
}

/// Synchronize official root CAs, operating / application CAs, and/or CRLs from
/// `https://www.rootca.gov.cn` and `https://inv-veri.chinatax.gov.cn`.
///
/// Cryptographic admission rules:
/// - Root CAs must parse cleanly and self-verify (or chain inside the `.p7b` bundle).
/// - Application CAs (`yyCAzs`) MUST verify cryptographically against a trusted
///   (compiled-in or synced) Root CA; any unverified certificate is rejected.
/// - CRLs (`zszxlb`) MUST verify cryptographically against a trusted Root CA;
///   forged or unverified CRLs are rejected.
pub fn sync_official_trust_store(
    store_dir: &Path,
    request: &SyncRequest,
) -> Result<SyncSummary, String> {
    fs::create_dir_all(store_dir)
        .map_err(|e| format!("无法创建根证书信任库目录 {}：{e}", store_dir.display()))?;

    let client = build_http_client()?;
    let now_iso = now_iso8601_utc();
    let mut summary = SyncSummary::default();
    let mut state = load_sync_state(store_dir);

    let builtin_fps = builtin_root_fingerprint_set();
    let mut disk_anchors = list_disk_anchors(store_dir)?;
    let mut disk_crls = list_crls(store_dir)?;

    // Build the root CA DER pool (always starts with immutable compiled-in roots).
    let mut root_ders: Vec<Vec<u8>> = builtin_root_anchors().into_iter().map(|b| b.der).collect();
    for rec in disk_anchors
        .iter()
        .filter(|r| r.enabled && r.category == AnchorCategory::Root)
    {
        if let Ok(bytes) = fs::read(store_dir.join(&rec.file_name)) {
            if sha256_colon_hex(&bytes) == rec.fingerprint {
                root_ders.push(bytes);
            }
        }
    }

    // 1. Sync Root CAs (NRCAC extended + original + China Tax p7b)
    if request.roots {
        let mut root_sources: Vec<(String, String)> = Vec::new();
        for &feed_url in NRCAC_ROOT_FEEDS {
            match fetch_feed(&client, feed_url) {
                Ok(feed) => {
                    for item in feed.info {
                        if !item.sourcelink.trim().is_empty() {
                            root_sources.push((item.title, item.sourcelink));
                        }
                    }
                }
                Err(e) => summary.warnings.push(format!("根证书列表同步失败：{e}")),
            }
        }
        root_sources.push((
            "国家税务总局电子发票 CA 证书包".to_string(),
            CHINATAX_P7B_URL.to_string(),
        ));

        for (title, link) in root_sources {
            match fetch_bounded_bytes(&client, &link) {
                Ok(bytes) => {
                    let ders = parse_trust_anchors_pem_or_der(&bytes);
                    if ders.is_empty() {
                        summary
                            .warnings
                            .push(format!("未能解析根证书文件 {title} ({link})"));
                        continue;
                    }
                    for der in &ders {
                        // Must either self-verify or chain to another cert in this bundle / root pool.
                        if !verify_cert_self_signed(der)
                            && !verify_cert_signed_by_any(der, &ders)
                            && !verify_cert_signed_by_any(der, &root_ders)
                        {
                            summary
                                .warnings
                                .push(format!("根证书 {title} 未通过密码学自签校验，已跳过"));
                            continue;
                        }
                        let Some(info) = inspect_certificate_der(der) else {
                            continue;
                        };
                        if builtin_fps.contains(&info.sha256_fingerprint)
                            || disk_anchors
                                .iter()
                                .any(|r| r.fingerprint == info.sha256_fingerprint)
                        {
                            summary.roots_skipped += 1;
                            continue;
                        }
                        let file_name = cert_file_name(&info.sha256_fingerprint);
                        write_atomic(&store_dir.join(&file_name), der)?;
                        disk_anchors.push(StoredAnchorRecord {
                            fingerprint: info.sha256_fingerprint,
                            file_name,
                            source_name: title.clone(),
                            enabled: true,
                            added_at: now_iso.clone(),
                            subject_cn: info.subject_cn,
                            subject_org: info.subject_org,
                            subject_ou: info.subject_ou,
                            issuer_cn: info.issuer_cn,
                            issuer_org: info.issuer_org,
                            serial_hex: info.serial_hex,
                            not_before: info.not_before,
                            not_after: info.not_after,
                            public_key_alg: info.public_key_alg,
                            self_signed: info.self_signed,
                            is_ca: info.is_ca,
                            category: AnchorCategory::Root,
                            origin: TrustOrigin::Synced,
                            source_url: Some(link.clone()),
                            immutable: false,
                        });
                        root_ders.push(der.clone());
                        summary.roots_added += 1;
                    }
                }
                Err(e) => summary
                    .warnings
                    .push(format!("下载根证书 {title} 失败：{e}")),
            }
        }
        state.last_roots_sync_at = Some(now_iso.clone());
    }

    // 2. Sync Operating / Application CAs (www.rootca.gov.cn/CAzs/yyCAzs)
    if request.app_cas {
        let mut seen_urls: HashSet<String> = HashSet::new();
        let mut app_entries: Vec<(String, String)> = Vec::new();
        let first_url = format!("{NRCAC_APP_CA_FEED_PREFIX}0.json");
        match fetch_feed(&client, &first_url) {
            Ok(first_feed) => {
                let total_pages = first_feed.page_num.clamp(1, MAX_FEED_PAGES);
                let mut collect = |feed: RootCaNewsFeed| {
                    for item in feed.info {
                        if !item.sourcelink.trim().is_empty()
                            && seen_urls.insert(item.sourcelink.clone())
                        {
                            app_entries.push((item.title.clone(), item.sourcelink));
                        }
                        for rel in item.relation {
                            if !rel.sourcelink.trim().is_empty()
                                && seen_urls.insert(rel.sourcelink.clone())
                            {
                                let name = if rel.title.trim().is_empty() {
                                    item.title.clone()
                                } else {
                                    rel.title
                                };
                                app_entries.push((name, rel.sourcelink));
                            }
                        }
                    }
                };
                collect(first_feed);
                for page in 1..total_pages {
                    let url = format!("{NRCAC_APP_CA_FEED_PREFIX}{page}.json");
                    match fetch_feed(&client, &url) {
                        Ok(feed) => collect(feed),
                        Err(e) => summary
                            .warnings
                            .push(format!("读取应用证书列表第 {} 页失败：{e}", page + 1)),
                    }
                }
            }
            Err(e) => summary.warnings.push(format!("应用证书列表同步失败：{e}")),
        }

        // Known intermediate pool (compiled-in App CAs + verified disk App CAs)
        // so multi-hop sub-CAs (Root -> OpCA -> SubCA) verify cleanly.
        let mut known_intermediates: Vec<Vec<u8>> = builtin_app_ca_anchors()
            .into_iter()
            .map(|b| b.der)
            .collect();
        for rec in disk_anchors
            .iter()
            .filter(|r| r.enabled && r.category == AnchorCategory::AppCa)
        {
            if let Ok(bytes) = fs::read(store_dir.join(&rec.file_name)) {
                if sha256_colon_hex(&bytes) == rec.fingerprint {
                    known_intermediates.push(bytes);
                }
            }
        }

        // Index already-synced valid URLs so incremental sync skips redundant downloads.
        let cached_valid_urls: HashSet<String> = if request.force {
            HashSet::new()
        } else {
            disk_anchors
                .iter()
                .filter(|r| r.origin == TrustOrigin::Synced && r.category == AnchorCategory::AppCa)
                .filter_map(|r| {
                    let url = r.source_url.as_ref()?;
                    let bytes = fs::read(store_dir.join(&r.file_name)).ok()?;
                    if sha256_colon_hex(&bytes) == r.fingerprint
                        && verify_cert_chains_to_any(&bytes, &known_intermediates, &root_ders)
                    {
                        Some(url.clone())
                    } else {
                        None
                    }
                })
                .collect()
        };

        for (title, link) in app_entries {
            if cached_valid_urls.contains(&link) {
                summary.app_cas_skipped += 1;
                continue;
            }
            match fetch_bounded_bytes(&client, &link) {
                Ok(bytes) => {
                    let ders = parse_trust_anchors_pem_or_der(&bytes);
                    if ders.is_empty() {
                        summary.app_cas_rejected += 1;
                        continue;
                    }
                    let mut candidate_pool = known_intermediates.clone();
                    candidate_pool.extend(ders.iter().cloned());
                    for der in ders {
                        // Cryptographic admission gate: MUST chain to a trusted Root CA!
                        if !verify_cert_chains_to_any(&der, &candidate_pool, &root_ders) {
                            summary.app_cas_rejected += 1;
                            summary
                                .warnings
                                .push(format!("应用证书 {title} 未链至受信任国家根证书，已拒绝"));
                            continue;
                        }
                        let Some(info) = inspect_certificate_der(&der) else {
                            summary.app_cas_rejected += 1;
                            continue;
                        };
                        known_intermediates.push(der.clone());
                        if builtin_fps.contains(&info.sha256_fingerprint) {
                            summary.app_cas_skipped += 1;
                            continue;
                        }
                        if let Some(existing) = disk_anchors
                            .iter_mut()
                            .find(|r| r.fingerprint == info.sha256_fingerprint)
                        {
                            if existing.source_url.is_none() {
                                existing.source_url = Some(link.clone());
                            }
                            summary.app_cas_skipped += 1;
                            continue;
                        }
                        let file_name = cert_file_name(&info.sha256_fingerprint);
                        write_atomic(&store_dir.join(&file_name), &der)?;
                        disk_anchors.push(StoredAnchorRecord {
                            fingerprint: info.sha256_fingerprint,
                            file_name,
                            source_name: title.clone(),
                            enabled: true,
                            added_at: now_iso.clone(),
                            subject_cn: info.subject_cn,
                            subject_org: info.subject_org,
                            subject_ou: info.subject_ou,
                            issuer_cn: info.issuer_cn,
                            issuer_org: info.issuer_org,
                            serial_hex: info.serial_hex,
                            not_before: info.not_before,
                            not_after: info.not_after,
                            public_key_alg: info.public_key_alg,
                            self_signed: info.self_signed,
                            is_ca: info.is_ca,
                            category: AnchorCategory::AppCa,
                            origin: TrustOrigin::Synced,
                            source_url: Some(link.clone()),
                            immutable: false,
                        });
                        summary.app_cas_added += 1;
                    }
                }
                Err(e) => summary
                    .warnings
                    .push(format!("下载应用证书 {title} 失败：{e}")),
            }
        }
        state.last_app_cas_sync_at = Some(now_iso.clone());
    }

    // 3. Sync Certificate Revocation Lists (www.rootca.gov.cn/CAzs/zszxlb)
    if request.crls {
        match fetch_feed(&client, NRCAC_CRL_FEED_URL) {
            Ok(feed) => {
                // Track latest synced CRL per (issuer_cn, issuer_org, signature_alg) so stale
                // snapshots get replaced cleanly instead of piling up.
                let mut issuer_files_to_prune: HashMap<
                    (Option<String>, Option<String>, String),
                    String,
                > = HashMap::new();
                for item in feed.info {
                    if item.sourcelink.trim().is_empty() {
                        continue;
                    }
                    match fetch_bounded_bytes(&client, &item.sourcelink) {
                        Ok(bytes) => {
                            let ders = parse_crls_pem_or_der(&bytes);
                            if ders.is_empty() {
                                summary.crls_rejected += 1;
                                continue;
                            }
                            for der in ders {
                                // Cryptographic admission gate: CRL MUST be signed by a trusted Root CA!
                                if !verify_crl_signed_by_any(&der, &root_ders) {
                                    summary.crls_rejected += 1;
                                    summary.warnings.push(format!(
                                        "注销列表 {} 未通过国家根证书签名校验，已拒绝",
                                        item.title
                                    ));
                                    continue;
                                }
                                let Some(info) = inspect_crl_der(&der) else {
                                    summary.crls_rejected += 1;
                                    continue;
                                };
                                if disk_crls
                                    .iter()
                                    .any(|r| r.fingerprint == info.sha256_fingerprint)
                                {
                                    summary.crls_skipped += 1;
                                    continue;
                                }
                                let file_name = crl_file_name(&info.sha256_fingerprint);
                                write_atomic(&store_dir.join(&file_name), &der)?;
                                let key = (
                                    info.issuer_cn.clone(),
                                    info.issuer_org.clone(),
                                    info.signature_alg.clone(),
                                );
                                // Remove superseded synced CRL for the same issuer + algorithm.
                                disk_crls.retain(|old| {
                                    let same_issuer = old.origin == TrustOrigin::Synced
                                        && (
                                            old.issuer_cn.clone(),
                                            old.issuer_org.clone(),
                                            old.signature_alg.clone(),
                                        ) == key;
                                    if same_issuer {
                                        issuer_files_to_prune
                                            .insert(key.clone(), old.file_name.clone());
                                        false
                                    } else {
                                        true
                                    }
                                });
                                disk_crls.push(StoredCrlRecord {
                                    fingerprint: info.sha256_fingerprint,
                                    file_name,
                                    source_name: item.title.clone(),
                                    enabled: true,
                                    added_at: now_iso.clone(),
                                    issuer_cn: info.issuer_cn,
                                    issuer_org: info.issuer_org,
                                    this_update: info.this_update,
                                    next_update: info.next_update,
                                    revoked_count: info.revoked_count,
                                    signature_alg: info.signature_alg,
                                    origin: TrustOrigin::Synced,
                                    source_url: Some(item.sourcelink.clone()),
                                });
                                summary.crls_updated += 1;
                            }
                        }
                        Err(e) => summary
                            .warnings
                            .push(format!("下载注销列表 {} 失败：{e}", item.title)),
                    }
                }
                for old_file in issuer_files_to_prune.into_values() {
                    let _ = fs::remove_file(store_dir.join(old_file));
                }
                state.last_crls_sync_at = Some(now_iso.clone());
            }
            Err(e) => summary.warnings.push(format!("注销列表同步失败：{e}")),
        }
    }

    save_index(store_dir, &disk_anchors)?;
    save_crl_index(store_dir, &disk_crls)?;

    state.last_sync_epoch_secs = Some(now_epoch_secs());
    state.last_error = if summary.warnings.is_empty() {
        None
    } else {
        Some(summary.warnings.join("；"))
    };
    save_sync_state(store_dir, &state)?;

    summary.sync_state = state;
    summary.anchors = list_anchors(store_dir)?;
    summary.crls = list_crls(store_dir)?;
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_CRL_B64: &str = "\
MIIBHTCBhwIBATANBgkqhkiG9w0BAQsFADAuMRowGAYDVQQDDBFPRkQgQ1JMIFRl\
c3QgUm9vdDEQMA4GA1UECgwHVGVzdE9yZxcNMjYxMjA4MDYxMTE1WhcNMjcwMTA3\
MDYxMTE1WjAVMBMCAhABFw0yNjEyMDgwNjExMTVaoA4wDDAKBgNVHRQEAwIBATAN\
BgkqhkiG9w0BAQsFAAOBgQBH+0/VkQ+yUEHqF28RW1Lwhaq2LWqf4wdOXC/GbveK\
XYvxUekpiRcm6KY1dBHd06xDrhUdzNeI2HF5XJBagtk8SMvKRytaqTnpFtXVfO9s\
9rwGrST3cRDCg9+OzxY1qwHk6czWt3XfREwv/tweMNtkkcfHCrFyBUkVIYI3gDVp\
yA==";

    const TEST_ROOT_B64: &str = "\
MIICFzCCAYCgAwIBAgIUFqdcgXFJv8pq8lFl0p624nLYzr0wDQYJKoZIhvcNAQEL\
BQAwLjEaMBgGA1UEAwwRT0ZEIENSTCBUZXN0IFJvb3QxEDAOBgNVBAoMB1Rlc3RP\
cmcwHhcNMjYxMjA4MDYxMTE1WhcNMzYxMjA1MDYxMTE1WjAuMRowGAYDVQQDDBFP\
RkQgQ1JMIFRlc3QgUm9vdDEQMA4GA1UECgwHVGVzdE9yZzCBnzANBgkqhkiG9w0B\
AQEFAAOBjQAwgYkCgYEA4HaxIAjZ7kFcONK5yO2Hz3TylzMb+MgHYJCQAxxAipup\
y42Qq+cLLaLCc/siHVP8xtyY7KcnpRvmUcilL1C7gbUgVfg1A9Bci1XhRz1npydu\
aoVu3ULGz/nFg07JtNtlXxyrRo0kB+gx50pvAEkz9d2hOsV7HlAKibYxYqPAUGsC\
AwEAAaMyMDAwHQYDVR0OBBYEFFxxJ+XpRFs0O4I5EiJUrZ1WuzMYMA8GA1UdEwEB\
/wQFMAMBAf8wDQYJKoZIhvcNAQELBQADgYEAu9c5MULfReIDrl8dP3x7BHmz6O89\
5yD5IHZKiaV3yRyRAk+rxM23BOZ3vWWLvw9Um4kYrL9uXhU4Mats8YuuMdvUy4Ew\
04MKTqQ0UHEtKkI3AaDpbeE2Hw2bKWUUINaMTCf1Qnf8WxPfb+KPIafjaJ4xgAVh\
vP85rWWPD5FroxI=";

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ofd-trust-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn builtin_roots_are_present_and_immutable() {
        let dir = temp_dir("builtins");
        let anchors = list_anchors(&dir).unwrap();
        assert!(anchors.len() >= 9);
        assert!(anchors
            .iter()
            .all(|a| a.origin == TrustOrigin::Builtin && a.immutable));

        let fp = anchors[0].fingerprint.clone();
        assert!(toggle_anchor(&dir, &fp, false).is_err());
        assert!(remove_anchor(&dir, &fp).is_err());

        let mat = load_effective_trust_material(&dir, true);
        assert!(mat.trust_anchors.len() >= 9);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tampered_synced_app_ca_on_disk_is_rejected_on_load() {
        let dir = temp_dir("tamper");
        // Plant a fake "synced" AppCa cert signed by a rogue root (not NRCAC).
        let cert_file = dir.join("rogue.cer");
        fs::write(&cert_file, TEST_ROOT_B64.as_bytes()).unwrap();
        let res = import_anchor_files(
            &dir,
            &[cert_file.to_string_lossy().into_owned()],
            "2026-12-08T00:00:00Z",
        )
        .unwrap();
        assert_eq!(res.added, 1);

        // Rewrite index to pretend the rogue cert was an official synced AppCa.
        let mut disk = list_disk_anchors(&dir).unwrap();
        disk[0].origin = TrustOrigin::Synced;
        disk[0].category = AnchorCategory::AppCa;
        save_index(&dir, &disk).unwrap();

        // Reload MUST reject the rogue synced AppCa because no compiled-in national root signed it!
        let builtin_count = builtin_root_anchors().len() + builtin_app_ca_anchors().len();
        let mat = load_effective_trust_material(&dir, true);
        assert_eq!(mat.trust_anchors.len(), builtin_count);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn crl_store_imports_deduplicates_toggles_and_removes() {
        let dir = temp_dir("crl");
        let crl_file = dir.join("sample.crl");
        fs::write(&crl_file, TEST_CRL_B64.as_bytes()).unwrap();
        let store_dir = dir.join("store");

        let res1 = import_crl_files(
            &store_dir,
            &[crl_file.to_string_lossy().into_owned()],
            "2026-12-08T00:00:00Z",
        )
        .unwrap();
        assert_eq!(res1.added, 1);
        assert_eq!(res1.skipped_duplicates, 0);
        assert_eq!(
            load_effective_trust_material(&store_dir, false).crls.len(),
            1
        );

        let res2 = import_crl_files(
            &store_dir,
            &[crl_file.to_string_lossy().into_owned()],
            "2026-12-08T00:00:00Z",
        )
        .unwrap();
        assert_eq!(res2.added, 0);
        assert_eq!(res2.skipped_duplicates, 1);

        let fp = res1.crls[0].fingerprint.clone();
        toggle_crl(&store_dir, &fp, false).unwrap();
        assert_eq!(
            load_effective_trust_material(&store_dir, false).crls.len(),
            0
        );

        toggle_crl(&store_dir, &fp, true).unwrap();
        assert_eq!(
            load_effective_trust_material(&store_dir, false).crls.len(),
            1
        );

        assert!(remove_crl(&store_dir, &fp).unwrap().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn allowlist_rejects_non_https_and_unknown_hosts() {
        assert!(
            validate_allowed_url("https://www.rootca.gov.cn/CAzs/zszxlb/NewsList_0.json").is_ok()
        );
        assert!(validate_allowed_url(CHINATAX_P7B_URL).is_ok());
        assert!(
            validate_allowed_url("http://www.rootca.gov.cn/CAzs/zszxlb/NewsList_0.json").is_err()
        );
        assert!(validate_allowed_url("https://evil.example.com/fake.cer").is_err());
    }
}
