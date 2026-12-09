use anyhow::{anyhow, Context, Result};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    env,
    ffi::OsString,
    fs,
    io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(not(windows))]
use std::process::Command;

const DEFAULT_RELEASE_API_URL: &str =
    "https://api.github.com/repos/g0083/ZeroConvert-IME/releases/latest";
const DEFAULT_RELEASES_LIST_API_URL: &str =
    "https://api.github.com/repos/g0083/ZeroConvert-IME/releases?per_page=20";
const RELEASE_API_URL_ENV: &str = "AZOOKEY_UPDATE_RELEASE_API_URL";
const CURRENT_VERSION_ENV: &str = "AZOOKEY_UPDATE_CURRENT_VERSION";
const LEGACY_INSTALLER_ASSET_NAME: &str = "azookey-setup.exe";
const ZEROCONVERT_INSTALLER_ASSET_NAME: &str = "zeroconvert-setup.exe";
const UPDATE_DOWNLOAD_STAGING_PREFIX: &str = "azookey-update-";
const SHA256SUMS_ASSET_NAME: &str = "SHA256SUMS.txt";
const UPDATE_HELPER_EXE_NAME: &str = "azookey-updater-helper.exe";
const INSTALLER_LOCK_SHARE_MODE: u32 = 0x0000_0001;
const PROTECTED_UPDATE_STAGING_DIRECTORY_NAME: &str = ".azookey-updater-staging";
const UPDATE_RESULT_FILENAME: &str = "update-result.json";
const UPDATE_RESULT_REGISTRY_KEY: &str = r"Software\Azookey";
const UPDATE_RESULT_REGISTRY_VALUE: &str = "UpdateResultJson";
const PENDING_UPDATE_REQUEST_REGISTRY_VALUE: &str = "PendingUpdateRequestId";
const BUILD_VERSION: &str = env!("AZOOKEY_BUILD_VERSION");
const PROTECTED_INSTALL_DIR_NAMES: &[&str] = &["ZeroConvert IME", "Azookey"];
const PARALLEL_DOWNLOAD_CONNECTIONS: usize = 4;
const PARALLEL_DOWNLOAD_MIN_BYTES: u64 = 2 * 1024 * 1024;
const DOWNLOAD_IO_BUFFER_BYTES: usize = 256 * 1024;

#[cfg(windows)]
fn reject_reparse_point(path: &Path, label: &str) -> Result<()> {
    use std::os::windows::fs::MetadataExt;

    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
    let metadata = fs::symlink_metadata(path)
        .with_context(|| format!("failed to inspect {label}: {}", path.display()))?;
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(anyhow!("{label} is a reparse point: {}", path.display()));
    }
    Ok(())
}

#[cfg(windows)]
fn protected_install_directory(executable: &Path) -> Result<PathBuf> {
    use windows::Win32::{
        Foundation::HANDLE,
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath, KF_FLAG_DEFAULT},
    };

    let raw_program_files =
        unsafe { SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, HANDLE::default()) }
            .context("failed to resolve Program Files")?;
    let program_files_string = unsafe { raw_program_files.to_string() };
    unsafe { CoTaskMemFree(Some(raw_program_files.0.cast())) };
    let program_files = PathBuf::from(
        program_files_string.context("Program Files is not valid UTF-16")?,
    );

    let install_dir = executable
        .parent()
        .ok_or_else(|| anyhow!("updater executable has no parent"))?;
    reject_reparse_point(install_dir, "updater install directory")?;
    let actual = fs::canonicalize(install_dir).with_context(|| {
        format!(
            "failed to canonicalize updater install directory: {}",
            install_dir.display()
        )
    })?;

    for dir_name in PROTECTED_INSTALL_DIR_NAMES {
        let candidate = program_files.join(dir_name);
        if !candidate.exists() {
            continue;
        }
        reject_reparse_point(&candidate, "expected install directory")?;
        let expected = fs::canonicalize(&candidate).with_context(|| {
            format!(
                "failed to canonicalize expected install directory: {}",
                candidate.display()
            )
        })?;
        if actual
            .to_string_lossy()
            .eq_ignore_ascii_case(&expected.to_string_lossy())
        {
            return Ok(actual);
        }
    }

    Err(anyhow!(
        "自動アップデートはインストール版（Program Files\\ZeroConvert IME）でのみ実行できます。リリースページからインストーラーをダウンロードして更新してください。"
    ))
}

#[derive(Debug, Deserialize, Clone)]
struct ReleaseAsset {
    name: String,
    #[serde(default)]
    browser_download_url: String,
    #[serde(default)]
    size: Option<u64>,
}

#[derive(Debug, Deserialize, Clone)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Serialize, Clone, PartialEq, Eq)]
pub struct UpdateCheckResponse {
    pub current_version: String,
    pub latest_version: String,
    pub latest_tag: String,
    pub release_name: String,
    pub release_url: String,
    pub release_notes: String,
    pub installer_asset_name: Option<String>,
    pub installer_size: Option<u64>,
    pub update_available: bool,
}

#[derive(Debug, Serialize, Clone, PartialEq, Eq)]
pub struct UpdateProgressEvent {
    pub stage: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: Option<u8>,
    pub bytes_per_sec: Option<u64>,
}

#[derive(Debug, Serialize, Clone, PartialEq, Eq)]
pub struct UpdateStartResponse {
    pub latest_version: String,
    pub installer_path: String,
    pub result_path: String,
    pub install_log_path: String,
    pub launched: bool,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
pub struct UpdateInstallResult {
    pub status: String,
    pub exit_code: Option<i32>,
    pub needs_restart: bool,
    pub message: String,
    pub completed_at: String,
    pub installer_path: Option<String>,
    pub install_log_path: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
struct ProtectedUpdateResult {
    request_id: String,
    result: UpdateInstallResult,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct UpdateResultTarget {
    user_sid: String,
    request_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ReleaseAssets {
    installer_name: String,
    installer_url: String,
    installer_size: Option<u64>,
    sha256sums_url: String,
}

pub async fn check_for_updates() -> Result<UpdateCheckResponse> {
    let release = fetch_latest_release().await?;
    update_check_response(&release)
}

pub async fn download_and_launch_update<F>(on_progress: F) -> Result<UpdateStartResponse>
where
    F: FnMut(UpdateProgressEvent),
{
    download_and_launch_update_impl(false, on_progress).await
}

pub async fn download_and_launch_update_for_integration_test() -> Result<UpdateStartResponse> {
    download_and_launch_update_impl(true, |_| {}).await
}

async fn download_and_launch_update_impl<F>(
    silent_installer: bool,
    mut on_progress: F,
) -> Result<UpdateStartResponse>
where
    F: FnMut(UpdateProgressEvent),
{
    let release = fetch_latest_release().await?;
    let check = update_check_response(&release)?;
    if !check.update_available {
        return Err(anyhow!("利用可能な更新はありません"));
    }

    let assets = select_release_assets(&release)?;
    let client = http_client()?;
    on_progress(UpdateProgressEvent {
        stage: "downloading".to_string(),
        downloaded_bytes: 0,
        total_bytes: assets.installer_size,
        percent: Some(0),
        bytes_per_sec: None,
    });

    let sha256sums = download_text(&client, &assets.sha256sums_url).await?;
    let expected_hash = parse_sha256sum(&sha256sums, &assets.installer_name)?;

    let staging_dir = updater_staging_dir()?;
    fs::create_dir_all(&staging_dir).with_context(|| {
        format!(
            "failed to create update staging dir: {}",
            staging_dir.display()
        )
    })?;
    let installer_path = staging_dir.join(&assets.installer_name);
    let actual_hash = match download_file_with_sha256(
        &client,
        &assets.installer_url,
        &installer_path,
        assets.installer_size,
        &mut on_progress,
    )
    .await
    {
        Ok(hash) => hash,
        Err(error) => {
            cleanup_owned_update_staging(&installer_path);
            return Err(error);
        }
    };

    on_progress(UpdateProgressEvent {
        stage: "verifying".to_string(),
        downloaded_bytes: assets.installer_size.unwrap_or(0),
        total_bytes: assets.installer_size,
        percent: Some(100),
        bytes_per_sec: None,
    });

    if !hashes_match(&expected_hash, &actual_hash) {
        cleanup_owned_update_staging(&installer_path);
        return Err(anyhow!(
            "インストーラーの SHA-256 検証に失敗しました: expected {}, actual {}",
            expected_hash,
            actual_hash
        ));
    }

    on_progress(UpdateProgressEvent {
        stage: "launching".to_string(),
        downloaded_bytes: assets.installer_size.unwrap_or(0),
        total_bytes: assets.installer_size,
        percent: Some(100),
        bytes_per_sec: None,
    });

    let launch_result = (|| -> Result<(PathBuf, PathBuf)> {
        let result_path = update_result_path()?;
        let install_log_path = staging_dir.join("azookey-update-install.log");
        delete_legacy_update_result(&result_path)?;
        let result_target = prepare_update_result_target()?;
        if let Err(error) = launch_installer_helper(
            &installer_path,
            &expected_hash,
            &result_path,
            &install_log_path,
            silent_installer,
            &result_target,
        ) {
            let _ = clear_protected_update_result();
            return Err(error);
        }
        Ok((result_path, install_log_path))
    })();
    let (result_path, install_log_path) = match launch_result {
        Ok(paths) => paths,
        Err(error) => {
            cleanup_owned_update_staging(&installer_path);
            return Err(error);
        }
    };

    Ok(UpdateStartResponse {
        latest_version: check.latest_version,
        installer_path: installer_path.display().to_string(),
        result_path: result_path.display().to_string(),
        install_log_path: install_log_path.display().to_string(),
        launched: true,
    })
}

#[cfg(windows)]
pub fn show_windows_update_notification(
    hwnd_raw: isize,
    latest_version: &str,
    release_name: Option<&str>,
) -> Result<()> {
    use std::ffi::OsStr;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::{
        Foundation::HWND,
        UI::Shell::{
            Shell_NotifyIconW, NIF_INFO, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
            NOTIFYICONDATAW,
        },
    };

    if hwnd_raw == 0 {
        return Ok(());
    }

    fn write_wide_slice(dest: &mut [u16], text: &str) {
        dest.fill(0);
        let encoded: Vec<u16> = OsStr::new(text).encode_wide().collect();
        let copy_len = encoded.len().min(dest.len().saturating_sub(1));
        dest[..copy_len].copy_from_slice(&encoded[..copy_len]);
    }

    let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
    let icon_id: u32 = 0x5A43_0001;
    let title = "ZeroCon IME の更新があります";
    let body = match release_name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) if !name.contains(latest_version) => format!(
            "新しいバージョン v{latest_version}（{name}）を利用できます。設定画面の「ZeroConについて」から更新できます。"
        ),
        _ => format!(
            "新しいバージョン v{latest_version} を利用できます。設定画面の「ZeroConについて」から更新できます。"
        ),
    };

    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: icon_id,
        uFlags: NIF_TIP | NIF_INFO,
        dwInfoFlags: NIIF_INFO,
        ..Default::default()
    };
    write_wide_slice(&mut data.szTip, "ZeroCon IME");
    write_wide_slice(&mut data.szInfoTitle, title);
    write_wide_slice(&mut data.szInfo, &body);

    unsafe {
        let added = Shell_NotifyIconW(NIM_ADD, &data).as_bool();
        if !added {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    // Remove the temporary tray icon once the OS toast has been handed off to
    // the Windows notification center.
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(12));
        let remove_data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: HWND(hwnd_raw as *mut core::ffi::c_void),
            uID: icon_id,
            ..Default::default()
        };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &remove_data);
        }
    });

    Ok(())
}

#[cfg(not(windows))]
pub fn show_windows_update_notification(
    _hwnd_raw: isize,
    _latest_version: &str,
    _release_name: Option<&str>,
) -> Result<()> {
    Ok(())
}

pub fn take_update_install_result() -> Result<Option<UpdateInstallResult>> {
    let path = update_result_path()?;
    // The elevated helper writes the current result to the launching user's
    // explicit HKEY_USERS hive, rather than its own HKCU. The request id stored
    // by that user before elevation prevents a stale helper from publishing to
    // a newer update request. Prefer it over the pre-#129 AppData file.
    let Some((data, from_legacy_file)) =
        select_update_result_data(read_protected_update_result()?, &path)?
    else {
        return Ok(None);
    };
    let mut result: UpdateInstallResult = serde_json::from_str(&data)
        .with_context(|| format!("failed to parse update result: {}", path.display()))?;
    normalize_update_install_result(&mut result);
    if from_legacy_file {
        delete_legacy_update_result(&path)?;
    } else {
        clear_protected_update_result()?;
        // Best-effort cleanup of a stale pre-#129 result. It must never prevent
        // consuming the authenticated current result from the registry.
        let _ = delete_legacy_update_result(&path);
    }
    Ok(Some(result))
}

fn select_update_result_data(
    protected_result: Option<String>,
    legacy_path: &Path,
) -> Result<Option<(String, bool)>> {
    if let Some(data) = protected_result {
        return Ok(Some((data, false)));
    }
    if legacy_path.exists() {
        let data = fs::read_to_string(legacy_path)
            .with_context(|| format!("failed to read update result: {}", legacy_path.display()))?;
        return Ok(Some((data, true)));
    }
    Ok(None)
}

fn normalize_update_install_result(result: &mut UpdateInstallResult) {
    if result.exit_code == Some(3010) {
        result.status = "success".to_string();
        result.needs_restart = true;
    }

    if result.status == "success" {
        result.message = if result.needs_restart {
            "更新が完了しました。Windows の再起動が必要です。".to_string()
        } else {
            "更新が完了しました。".to_string()
        };
        return;
    }

    if result.status == "failed" {
        if let Some(exit_code) = result.exit_code {
            result.message = format!("更新に失敗しました。終了コード: {exit_code}");
        }
    }
}

fn pick_best_windows_release(releases: &[GithubRelease]) -> Option<GithubRelease> {
    let mut best: Option<(Version, GithubRelease)> = None;
    for release in releases {
        if release.draft || release.prerelease {
            continue;
        }
        let Ok(normalized) = normalize_version(&release.tag_name) else {
            continue;
        };
        let Ok(version) = parse_version(&normalized) else {
            continue;
        };
        if select_release_assets(release).is_err() {
            continue;
        }
        match &best {
            Some((best_version, _)) if &version <= best_version => {}
            _ => best = Some((version, release.clone())),
        }
    }
    best.map(|(_, release)| release)
}

async fn fetch_latest_release() -> Result<GithubRelease> {
    let custom_url = env::var(RELEASE_API_URL_ENV)
        .ok()
        .filter(|value| !value.trim().is_empty());
    let url = custom_url
        .clone()
        .unwrap_or_else(|| DEFAULT_RELEASE_API_URL.to_string());
    let client = http_client()?;
    let response = client
        .get(&url)
        .send()
        .await
        .with_context(|| format!("failed to request latest release: {url}"))?
        .error_for_status()
        .with_context(|| format!("latest release request failed: {url}"))?;

    let latest = response
        .json::<GithubRelease>()
        .await
        .context("failed to parse latest release response")?;

    if custom_url.is_some()
        || (normalize_version(&latest.tag_name).is_ok() && select_release_assets(&latest).is_ok())
    {
        return Ok(latest);
    }

    let list_response = client
        .get(DEFAULT_RELEASES_LIST_API_URL)
        .send()
        .await
        .with_context(|| format!("failed to request releases list: {DEFAULT_RELEASES_LIST_API_URL}"))?
        .error_for_status()
        .with_context(|| format!("releases list request failed: {DEFAULT_RELEASES_LIST_API_URL}"))?;
    let releases = list_response
        .json::<Vec<GithubRelease>>()
        .await
        .context("failed to parse releases list response")?;

    pick_best_windows_release(&releases).ok_or_else(|| {
        anyhow!("Windows インストーラーを含む公開リリースが見つかりませんでした")
    })
}

fn http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent("zeroconvert-ime-updater")
        .build()
        .context("failed to build HTTP client")
}

#[cfg(test)]
fn release_api_url() -> String {
    env::var(RELEASE_API_URL_ENV)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_RELEASE_API_URL.to_string())
}

fn current_version_string() -> Result<String> {
    if let Ok(version) = env::var(CURRENT_VERSION_ENV) {
        let trimmed = version.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_string());
        }
    }

    Ok(BUILD_VERSION.to_string())
}

fn update_check_response(release: &GithubRelease) -> Result<UpdateCheckResponse> {
    let current_version = current_version_string()?;
    let latest_version = normalize_version(&release.tag_name)?;
    let current = parse_version(&current_version)?;
    let latest = parse_version(&latest_version)?;
    let assets = select_release_assets(release).ok();

    Ok(UpdateCheckResponse {
        current_version,
        latest_version,
        latest_tag: release.tag_name.clone(),
        release_name: release.name.clone(),
        release_url: release.html_url.clone(),
        release_notes: release.body.clone(),
        installer_asset_name: assets.as_ref().map(|a| a.installer_name.clone()),
        installer_size: assets.as_ref().and_then(|a| a.installer_size),
        update_available: latest > current,
    })
}

fn normalize_version(value: &str) -> Result<String> {
    let trimmed = value.trim();
    let without_prefix = trimmed.strip_prefix('v').unwrap_or(trimmed);
    parse_version(without_prefix)?;
    Ok(without_prefix.to_string())
}

fn parse_version(value: &str) -> Result<Version> {
    Version::parse(value.trim().strip_prefix('v').unwrap_or(value.trim()))
        .with_context(|| format!("invalid version: {value}"))
}

fn find_installer_asset<'a>(release: &'a GithubRelease) -> Result<&'a ReleaseAsset> {
    let normalized_tag = release.tag_name.trim();
    let normalized_ver = normalize_version(normalized_tag).ok();

    let mut exact_candidates = Vec::new();
    if !normalized_tag.is_empty() {
        exact_candidates.push(format!("ZeroConvert-IME-setup-{normalized_tag}.exe"));
    }
    if let Some(ver) = &normalized_ver {
        exact_candidates.push(format!("ZeroConvert-IME-setup-v{ver}.exe"));
    }
    exact_candidates.push(ZEROCONVERT_INSTALLER_ASSET_NAME.to_string());
    exact_candidates.push(LEGACY_INSTALLER_ASSET_NAME.to_string());

    for expected in &exact_candidates {
        if let Some(asset) = release
            .assets
            .iter()
            .find(|asset| asset.name.eq_ignore_ascii_case(expected))
        {
            if asset.browser_download_url.trim().is_empty() {
                return Err(anyhow!(
                    "release asset has no download URL: {}",
                    asset.name
                ));
            }
            return Ok(asset);
        }
    }

    if let Some(asset) = release.assets.iter().find(|asset| {
        let lower = asset.name.to_ascii_lowercase();
        lower.starts_with("zeroconvert-ime-setup-") && lower.ends_with(".exe")
    }) {
        if asset.browser_download_url.trim().is_empty() {
            return Err(anyhow!(
                "release asset has no download URL: {}",
                asset.name
            ));
        }
        return Ok(asset);
    }

    Err(anyhow!(
        "release asset not found: ZeroConvert-IME-setup-{}.exe",
        normalized_tag
    ))
}

fn select_release_assets(release: &GithubRelease) -> Result<ReleaseAssets> {
    let installer = find_installer_asset(release)?;
    let sha256sums = find_asset_download_url(&release.assets, SHA256SUMS_ASSET_NAME)?;
    Ok(ReleaseAssets {
        installer_name: installer.name.clone(),
        installer_url: installer.browser_download_url.clone(),
        installer_size: installer.size,
        sha256sums_url: sha256sums.to_string(),
    })
}

fn find_asset_download_url<'a>(assets: &'a [ReleaseAsset], name: &str) -> Result<&'a str> {
    let asset = assets
        .iter()
        .find(|asset| asset.name == name)
        .ok_or_else(|| anyhow!("release asset not found: {name}"))?;
    if asset.browser_download_url.trim().is_empty() {
        return Err(anyhow!("release asset has no download URL: {name}"));
    }
    Ok(&asset.browser_download_url)
}

async fn download_text(client: &reqwest::Client, url: &str) -> Result<String> {
    client
        .get(url)
        .send()
        .await
        .with_context(|| format!("failed to download {url}"))?
        .error_for_status()
        .with_context(|| format!("download failed: {url}"))?
        .text()
        .await
        .with_context(|| format!("failed to read text response: {url}"))
}

fn split_byte_ranges(total_bytes: u64, parts: usize) -> Vec<(u64, u64)> {
    if total_bytes == 0 || parts == 0 {
        return Vec::new();
    }
    let part_count = (parts as u64).min(total_bytes);
    let base = total_bytes / part_count;
    let remainder = total_bytes % part_count;
    let mut ranges = Vec::with_capacity(part_count as usize);
    let mut start = 0_u64;
    for index in 0..part_count {
        let len = base + u64::from(index < remainder);
        let end = start + len - 1;
        ranges.push((start, end));
        start = end + 1;
    }
    ranges
}

fn calc_bytes_per_sec(downloaded_bytes: u64, started_at: Instant) -> Option<u64> {
    let elapsed_ms = started_at.elapsed().as_millis();
    if downloaded_bytes == 0 || elapsed_ms < 250 {
        return None;
    }
    Some(((downloaded_bytes as u128 * 1000) / elapsed_ms) as u64)
}

fn parallel_part_path(destination: &Path, index: usize) -> PathBuf {
    let mut file_name = destination
        .file_name()
        .map(OsString::from)
        .unwrap_or_else(|| OsString::from(LEGACY_INSTALLER_ASSET_NAME));
    file_name.push(format!(".part.{index}"));
    destination.with_file_name(file_name)
}

fn cleanup_parallel_part_paths(destination: &Path, count: usize) {
    for index in 0..count {
        let _ = fs::remove_file(parallel_part_path(destination, index));
    }
}

struct RangeProbe {
    resolved_url: String,
    total_bytes: u64,
    supports_ranges: bool,
}

async fn probe_range_support(client: &reqwest::Client, url: &str) -> Option<RangeProbe> {
    let response = client
        .head(url)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let supports_ranges = response
        .headers()
        .get(reqwest::header::ACCEPT_RANGES)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.to_ascii_lowercase().contains("bytes"))
        .unwrap_or(false);
    let total_bytes = response.content_length()?;
    let resolved_url = response.url().to_string();
    Some(RangeProbe {
        resolved_url,
        total_bytes,
        supports_ranges,
    })
}

enum RangeChunkError {
    Unsupported,
    Failed(anyhow::Error),
}

async fn try_download_parallel_with_sha256<F>(
    client: &reqwest::Client,
    probe: &RangeProbe,
    destination: &Path,
    on_progress: &mut F,
) -> std::result::Result<String, RangeChunkError>
where
    F: FnMut(UpdateProgressEvent),
{
    let ranges = split_byte_ranges(probe.total_bytes, PARALLEL_DOWNLOAD_CONNECTIONS);
    if ranges.len() <= 1 {
        return Err(RangeChunkError::Unsupported);
    }

    cleanup_parallel_part_paths(destination, ranges.len());
    let downloaded_counter = Arc::new(AtomicU64::new(0));
    let cancelled = Arc::new(AtomicBool::new(false));
    let started_at = Instant::now();
    let total_bytes = probe.total_bytes;

    let mut handles = Vec::with_capacity(ranges.len());
    for (index, (start, end)) in ranges.iter().copied().enumerate() {
        let worker_client = client.clone();
        let worker_url = probe.resolved_url.clone();
        let part_path = parallel_part_path(destination, index);
        let counter = Arc::clone(&downloaded_counter);
        let cancel_flag = Arc::clone(&cancelled);
        let expected_len = end - start + 1;

        handles.push(tokio::spawn(async move {
            let mut response = worker_client
                .get(&worker_url)
                .header(reqwest::header::RANGE, format!("bytes={start}-{end}"))
                .send()
                .await
                .with_context(|| format!("failed to download range {start}-{end}"))
                .map_err(RangeChunkError::Failed)?;
            if response.status() != reqwest::StatusCode::PARTIAL_CONTENT {
                cancel_flag.store(true, Ordering::Relaxed);
                return Err(RangeChunkError::Unsupported);
            }
            let file = fs::File::create(&part_path)
                .with_context(|| format!("failed to create part file: {}", part_path.display()))
                .map_err(RangeChunkError::Failed)?;
            let mut writer = BufWriter::with_capacity(DOWNLOAD_IO_BUFFER_BYTES, file);
            let mut written: u64 = 0;

            while let Some(chunk) = response
                .chunk()
                .await
                .with_context(|| format!("failed to read range {start}-{end}"))
                .map_err(RangeChunkError::Failed)?
            {
                if cancel_flag.load(Ordering::Relaxed) {
                    return Err(RangeChunkError::Failed(anyhow!("download cancelled")));
                }
                writer
                    .write_all(&chunk)
                    .with_context(|| format!("failed to write part file: {}", part_path.display()))
                    .map_err(RangeChunkError::Failed)?;
                let len = chunk.len() as u64;
                written = written.saturating_add(len);
                counter.fetch_add(len, Ordering::Relaxed);
            }
            writer
                .flush()
                .with_context(|| format!("failed to flush part file: {}", part_path.display()))
                .map_err(RangeChunkError::Failed)?;
            if written != expected_len {
                cancel_flag.store(true, Ordering::Relaxed);
                return Err(RangeChunkError::Failed(anyhow!(
                    "range {start}-{end} size mismatch: expected {expected_len}, got {written}"
                )));
            }
            Ok::<PathBuf, RangeChunkError>(part_path)
        }));
    }

    let mut last_percent: Option<u8> = None;
    while !handles.iter().all(|handle| handle.is_finished()) {
        tokio::time::sleep(Duration::from_millis(120)).await;
        let downloaded = downloaded_counter.load(Ordering::Relaxed).min(total_bytes);
        let percent = Some(((downloaded.saturating_mul(100)) / total_bytes).min(100) as u8);
        on_progress(UpdateProgressEvent {
            stage: "downloading".to_string(),
            downloaded_bytes: downloaded,
            total_bytes: Some(total_bytes),
            percent,
            bytes_per_sec: calc_bytes_per_sec(downloaded, started_at),
        });
        last_percent = percent;
    }

    let mut part_paths = Vec::with_capacity(handles.len());
    for handle in handles {
        match handle.await {
            Ok(Ok(path)) => part_paths.push(path),
            Ok(Err(RangeChunkError::Unsupported)) => {
                cancelled.store(true, Ordering::Relaxed);
                cleanup_parallel_part_paths(destination, ranges.len());
                return Err(RangeChunkError::Unsupported);
            }
            Ok(Err(RangeChunkError::Failed(error))) => {
                cancelled.store(true, Ordering::Relaxed);
                cleanup_parallel_part_paths(destination, ranges.len());
                return Err(RangeChunkError::Failed(error));
            }
            Err(join_error) => {
                cancelled.store(true, Ordering::Relaxed);
                cleanup_parallel_part_paths(destination, ranges.len());
                return Err(RangeChunkError::Failed(anyhow!(
                    "parallel download worker panicked: {join_error}"
                )));
            }
        }
    }

    if last_percent != Some(100) {
        on_progress(UpdateProgressEvent {
            stage: "downloading".to_string(),
            downloaded_bytes: total_bytes,
            total_bytes: Some(total_bytes),
            percent: Some(100),
            bytes_per_sec: calc_bytes_per_sec(total_bytes, started_at),
        });
    }

    let partial = partial_download_path(destination);
    let out_file = fs::File::create(&partial)
        .with_context(|| format!("failed to create installer: {}", partial.display()))
        .map_err(RangeChunkError::Failed)?;
    let mut writer = BufWriter::with_capacity(DOWNLOAD_IO_BUFFER_BYTES, out_file);
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; DOWNLOAD_IO_BUFFER_BYTES];

    for part_path in &part_paths {
        let part_file = fs::File::open(part_path)
            .with_context(|| format!("failed to open part file: {}", part_path.display()))
            .map_err(RangeChunkError::Failed)?;
        let mut reader = BufReader::with_capacity(DOWNLOAD_IO_BUFFER_BYTES, part_file);
        loop {
            let read = reader
                .read(&mut buffer)
                .with_context(|| format!("failed to read part file: {}", part_path.display()))
                .map_err(RangeChunkError::Failed)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
            writer
                .write_all(&buffer[..read])
                .with_context(|| format!("failed to write installer: {}", partial.display()))
                .map_err(RangeChunkError::Failed)?;
        }
    }
    writer
        .flush()
        .with_context(|| format!("failed to flush installer: {}", partial.display()))
        .map_err(RangeChunkError::Failed)?;
    drop(writer);
    cleanup_parallel_part_paths(destination, ranges.len());

    let hash = format_sha256(&hasher.finalize());
    fs::rename(&partial, destination)
        .with_context(|| {
            format!(
                "failed to move installer into place: {}",
                destination.display()
            )
        })
        .map_err(RangeChunkError::Failed)?;
    Ok(hash)
}

async fn download_file_with_sha256<F>(
    client: &reqwest::Client,
    url: &str,
    destination: &Path,
    expected_size: Option<u64>,
    on_progress: &mut F,
) -> Result<String>
where
    F: FnMut(UpdateProgressEvent),
{
    cleanup_download_paths(destination);

    if let Some(probe) = probe_range_support(client, url).await {
        if probe.supports_ranges && probe.total_bytes >= PARALLEL_DOWNLOAD_MIN_BYTES {
            match try_download_parallel_with_sha256(client, &probe, destination, on_progress).await
            {
                Ok(hash) => return Ok(hash),
                Err(RangeChunkError::Unsupported) => {
                    cleanup_download_paths(destination);
                }
                Err(RangeChunkError::Failed(error)) => {
                    cleanup_download_paths(destination);
                    return Err(error);
                }
            }
        }
    }

    let mut response = client
        .get(url)
        .send()
        .await
        .with_context(|| format!("failed to download {url}"))?
        .error_for_status()
        .with_context(|| format!("download failed: {url}"))?;
    let total_bytes = response.content_length().or(expected_size);
    let partial = partial_download_path(destination);
    let file = fs::File::create(&partial)
        .with_context(|| format!("failed to create installer: {}", partial.display()))?;
    let mut writer = BufWriter::with_capacity(DOWNLOAD_IO_BUFFER_BYTES, file);
    let mut hasher = Sha256::new();
    let mut downloaded_bytes: u64 = 0;
    let started_at = Instant::now();
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    let mut last_percent: Option<u8> = None;

    while let Some(chunk) = response
        .chunk()
        .await
        .with_context(|| format!("failed to read binary response: {url}"))?
    {
        hasher.update(&chunk);
        writer
            .write_all(&chunk)
            .with_context(|| format!("failed to write installer: {}", partial.display()))?;
        downloaded_bytes = downloaded_bytes.saturating_add(chunk.len() as u64);
        let percent = total_bytes
            .filter(|&total| total > 0)
            .map(|total| ((downloaded_bytes.saturating_mul(100)) / total).min(100) as u8);
        if last_emit.elapsed() >= Duration::from_millis(120) || percent != last_percent {
            on_progress(UpdateProgressEvent {
                stage: "downloading".to_string(),
                downloaded_bytes,
                total_bytes,
                percent,
                bytes_per_sec: calc_bytes_per_sec(downloaded_bytes, started_at),
            });
            last_emit = Instant::now();
            last_percent = percent;
        }
    }
    writer
        .flush()
        .with_context(|| format!("failed to flush installer: {}", partial.display()))?;
    drop(writer);

    on_progress(UpdateProgressEvent {
        stage: "downloading".to_string(),
        downloaded_bytes,
        total_bytes: total_bytes.or(Some(downloaded_bytes)),
        percent: Some(100),
        bytes_per_sec: calc_bytes_per_sec(downloaded_bytes, started_at),
    });

    let digest = hasher.finalize();
    let hash = format_sha256(&digest);
    fs::rename(&partial, destination).with_context(|| {
        format!(
            "failed to move installer into place: {}",
            destination.display()
        )
    })?;
    Ok(hash)
}

fn cleanup_download_paths(destination: &Path) {
    let _ = fs::remove_file(destination);
    let _ = fs::remove_file(partial_download_path(destination));
    cleanup_parallel_part_paths(destination, PARALLEL_DOWNLOAD_CONNECTIONS);
}

fn is_safe_installer_filename(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && name.to_ascii_lowercase().ends_with(".exe")
}

fn is_owned_update_staging_installer(installer_path: &Path) -> bool {
    let Some(file_name) = installer_path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    if !is_safe_installer_filename(file_name) {
        return false;
    }
    let Some(staging_dir) = installer_path.parent() else {
        return false;
    };
    let Some(staging_name) = staging_dir.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let Some(nonce) = staging_name.strip_prefix(UPDATE_DOWNLOAD_STAGING_PREFIX) else {
        return false;
    };
    if nonce.is_empty() || !nonce.bytes().all(|byte| byte.is_ascii_digit()) {
        return false;
    }
    staging_dir.parent() == Some(env::temp_dir().as_path())
}

fn cleanup_owned_update_staging(installer_path: &Path) {
    if !is_owned_update_staging_installer(installer_path) {
        return;
    }
    cleanup_download_paths(installer_path);
    let Some(staging_dir) = installer_path.parent() else {
        return;
    };
    let _ = fs::remove_file(staging_dir.join("azookey-update-install.log"));
    let _ = fs::remove_dir(staging_dir);
}

fn partial_download_path(destination: &Path) -> PathBuf {
    let file_name = destination
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_else(|| "download".into());
    destination.with_file_name(format!("{file_name}.part"))
}

fn parse_sha256sum(contents: &str, filename: &str) -> Result<String> {
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let mut parts = trimmed.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(name) = parts.next() else {
            continue;
        };
        if name.trim_start_matches('*').eq_ignore_ascii_case(filename) {
            if hash.len() == 64 && hash.chars().all(|ch| ch.is_ascii_hexdigit()) {
                return Ok(hash.to_ascii_lowercase());
            }
            return Err(anyhow!("invalid SHA-256 hash for {filename}"));
        }
    }

    Err(anyhow!("SHA-256 hash not found for {filename}"))
}

fn hashes_match(expected: &str, actual: &str) -> bool {
    expected.eq_ignore_ascii_case(actual)
}

fn format_sha256(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn app_data_dir() -> Result<PathBuf> {
    let appdata = env::var_os("APPDATA").ok_or_else(|| anyhow!("APPDATA is not set"))?;
    Ok(PathBuf::from(appdata).join("Azookey"))
}

fn update_result_path() -> Result<PathBuf> {
    let dir = app_data_dir()?;
    fs::create_dir_all(&dir)
        .with_context(|| format!("failed to create app data dir: {}", dir.display()))?;
    Ok(dir.join(UPDATE_RESULT_FILENAME))
}

fn new_update_request_id() -> Result<String> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("system clock is before UNIX epoch")?
        .as_nanos();
    Ok(format!("{:x}-{:x}", std::process::id(), nonce))
}

fn is_supported_user_sid(value: &str) -> bool {
    let Some(rest) = value
        .strip_prefix("S-1-5-21-")
        .or_else(|| value.strip_prefix("S-1-12-1-"))
    else {
        return false;
    };
    !rest.is_empty()
        && rest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'-')
        && rest.split('-').all(|part| !part.is_empty())
}

fn is_update_request_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 96
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
}

#[cfg(windows)]
fn current_user_sid_string() -> Result<String> {
    use windows::{
        core::PWSTR,
        Win32::{
            Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL},
            Security::{
                Authorization::ConvertSidToStringSidW, GetTokenInformation, TokenUser, TOKEN_QUERY,
                TOKEN_USER,
            },
            System::Threading::{GetCurrentProcess, OpenProcessToken},
        },
    };

    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)
            .context("failed to open updater process token")?;
        let result = (|| -> Result<String> {
            let mut token_info_length = 0;
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut token_info_length);
            if token_info_length == 0 {
                return Err(anyhow!("failed to get updater user SID size"));
            }

            let mut token_info = vec![0_u8; token_info_length as usize];
            GetTokenInformation(
                token,
                TokenUser,
                Some(token_info.as_mut_ptr().cast()),
                token_info_length,
                &mut token_info_length,
            )
            .context("failed to get updater user SID")?;
            let token_user = &*(token_info.as_ptr() as *const TOKEN_USER);
            let mut sid_string = PWSTR::null();
            ConvertSidToStringSidW(token_user.User.Sid, &mut sid_string)
                .context("failed to convert updater user SID")?;
            let result = sid_string
                .to_string()
                .context("failed to decode updater user SID");
            let _ = LocalFree(HLOCAL(sid_string.as_ptr().cast()));
            result
        })();
        let _ = CloseHandle(token);
        result
    }
}

#[cfg(not(windows))]
fn current_user_sid_string() -> Result<String> {
    Ok("S-1-5-21-0".to_string())
}

#[cfg(windows)]
fn prepare_update_result_target() -> Result<UpdateResultTarget> {
    let user_sid = current_user_sid_string()?;
    if !is_supported_user_sid(&user_sid) {
        return Err(anyhow!("unsupported updater user SID: {user_sid}"));
    }
    let request_id = new_update_request_id()?;
    let key = windows_registry::CURRENT_USER
        .create(UPDATE_RESULT_REGISTRY_KEY)
        .context("failed to create updater request registry key")?;
    key.set_string(PENDING_UPDATE_REQUEST_REGISTRY_VALUE, &request_id)
        .context("failed to write updater request id")?;
    Ok(UpdateResultTarget {
        user_sid,
        request_id,
    })
}

#[cfg(not(windows))]
fn prepare_update_result_target() -> Result<UpdateResultTarget> {
    Ok(UpdateResultTarget {
        user_sid: current_user_sid_string()?,
        request_id: new_update_request_id()?,
    })
}

fn delete_legacy_update_result(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_file() || metadata.file_type().is_symlink() => {
            fs::remove_file(path).with_context(|| {
                format!("failed to remove legacy update result: {}", path.display())
            })?;
        }
        Ok(_) => {
            return Err(anyhow!(
                "legacy update result is not a file: {}",
                path.display()
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(error).with_context(|| {
                format!("failed to inspect legacy update result: {}", path.display())
            });
        }
    }

    if fs::symlink_metadata(path).is_ok() {
        return Err(anyhow!(
            "legacy update result still exists after deletion: {}",
            path.display()
        ));
    }
    Ok(())
}

fn updater_staging_dir() -> Result<PathBuf> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("system clock is before UNIX epoch")?
        .as_secs();
    Ok(env::temp_dir().join(format!("{UPDATE_DOWNLOAD_STAGING_PREFIX}{nonce}")))
}

#[cfg(windows)]
fn launch_installer_helper(
    installer_path: &Path,
    expected_hash: &str,
    result_path: &Path,
    install_log_path: &Path,
    silent_installer: bool,
    result_target: &UpdateResultTarget,
) -> Result<()> {
    use std::{ffi::OsStr, mem::size_of, os::windows::ffi::OsStrExt};
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::{CloseHandle, HANDLE},
            UI::{
                Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW},
                WindowsAndMessaging::SW_SHOWNORMAL,
            },
        },
    };

    let executable = env::current_exe().context("failed to resolve updater executable")?;
    let protected_helper = protected_install_directory(&executable)
        .ok()
        .map(|install_dir| (install_dir.join(UPDATE_HELPER_EXE_NAME), install_dir))
        .filter(|(helper_path, _)| helper_path.is_file());

    let Some((helper_path, install_dir)) = protected_helper else {
        // Trial or portable builds outside Program Files do not have a protected
        // helper. Launch the SHA-256-verified installer directly so Windows UAC
        // and the standard installer wizard handle installation safely.
        let verb: Vec<u16> = OsStr::new("open").encode_wide().chain(Some(0)).collect();
        let file: Vec<u16> = installer_path
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        let working_dir: Vec<u16> = installer_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        let mut execute_info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            lpDirectory: PCWSTR(working_dir.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe { ShellExecuteExW(&mut execute_info) }
            .context("検証済みインストーラーの起動に失敗しました")?;
        if execute_info.hProcess != HANDLE::default() {
            let _ = unsafe { CloseHandle(execute_info.hProcess) };
        }
        return Ok(());
    };
    reject_reparse_point(&helper_path, "protected updater helper")?;

    let quoted = |value: &OsStr| -> Result<String> {
        let value = value.to_string_lossy();
        if value.contains('"') {
            return Err(anyhow!("updater helper argument contains a quote"));
        }
        Ok(format!("\"{value}\""))
    };
    let mut parameters = format!(
        "--azookey-apply-update --installer-path {} --expected-sha256 {} --result-path {} --install-log-path {} --result-user-sid {} --result-request-id {}",
        quoted(installer_path.as_os_str())?,
        expected_hash,
        quoted(result_path.as_os_str())?,
        quoted(install_log_path.as_os_str())?,
        result_target.user_sid,
        result_target.request_id,
    );
    if silent_installer {
        parameters.push_str(" --silent");
    }

    let verb: Vec<u16> = OsStr::new("runas").encode_wide().chain(Some(0)).collect();
    let helper: Vec<u16> = helper_path
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let parameters: Vec<u16> = OsStr::new(&parameters)
        .encode_wide()
        .chain(Some(0))
        .collect();
    let working_dir: Vec<u16> = install_dir
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut execute_info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(helper.as_ptr()),
        lpParameters: PCWSTR(parameters.as_ptr()),
        lpDirectory: PCWSTR(working_dir.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut execute_info) }
        .context("failed to launch elevated protected updater helper")?;
    if execute_info.hProcess == HANDLE::default() {
        return Err(anyhow!(
            "ShellExecuteEx returned no updater helper process handle"
        ));
    }
    let _ = unsafe { CloseHandle(execute_info.hProcess) };

    Ok(())
}

#[cfg(not(windows))]
fn launch_installer_helper(
    installer_path: &Path,
    expected_hash: &str,
    result_path: &Path,
    install_log_path: &Path,
    silent_installer: bool,
    result_target: &UpdateResultTarget,
) -> Result<()> {
    let executable = env::current_exe().context("failed to resolve updater executable")?;
    let install_dir = executable
        .parent()
        .ok_or_else(|| anyhow!("updater executable has no parent"))?;
    let helper_path = install_dir.join(UPDATE_HELPER_EXE_NAME);
    let mut command = Command::new(&helper_path);
    command
        .arg("--azookey-apply-update")
        .arg("--installer-path")
        .arg(installer_path)
        .arg("--expected-sha256")
        .arg(expected_hash)
        .arg("--result-path")
        .arg(result_path)
        .arg("--install-log-path")
        .arg(install_log_path)
        .arg("--result-user-sid")
        .arg(&result_target.user_sid)
        .arg("--result-request-id")
        .arg(&result_target.request_id);
    if silent_installer {
        command.arg("--silent");
    }
    command
        .spawn()
        .context("failed to launch protected updater helper")?;
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct InstallerHelperArgs {
    installer_path: PathBuf,
    expected_sha256: String,
    result_path: PathBuf,
    install_log_path: PathBuf,
    result_target: UpdateResultTarget,
    silent: bool,
}

fn next_helper_arg(args: &mut impl Iterator<Item = OsString>, option: &str) -> Result<OsString> {
    args.next()
        .ok_or_else(|| anyhow!("missing value for updater helper option: {option}"))
}

fn parse_installer_helper_args(
    args: impl IntoIterator<Item = OsString>,
) -> Result<InstallerHelperArgs> {
    let mut args = args.into_iter();
    let mut installer_path = None;
    let mut expected_sha256 = None;
    let mut result_path = None;
    let mut install_log_path = None;
    let mut result_user_sid = None;
    let mut result_request_id = None;
    let mut silent = false;

    while let Some(option) = args.next() {
        match option.to_string_lossy().as_ref() {
            "--installer-path" => {
                installer_path = Some(PathBuf::from(next_helper_arg(
                    &mut args,
                    "--installer-path",
                )?));
            }
            "--expected-sha256" => {
                expected_sha256 = Some(
                    next_helper_arg(&mut args, "--expected-sha256")?
                        .to_string_lossy()
                        .into_owned(),
                );
            }
            "--result-path" => {
                result_path = Some(PathBuf::from(next_helper_arg(&mut args, "--result-path")?));
            }
            "--install-log-path" => {
                install_log_path = Some(PathBuf::from(next_helper_arg(
                    &mut args,
                    "--install-log-path",
                )?));
            }
            "--result-user-sid" => {
                result_user_sid = Some(
                    next_helper_arg(&mut args, "--result-user-sid")?
                        .to_string_lossy()
                        .into_owned(),
                );
            }
            "--result-request-id" => {
                result_request_id = Some(
                    next_helper_arg(&mut args, "--result-request-id")?
                        .to_string_lossy()
                        .into_owned(),
                );
            }
            "--silent" => silent = true,
            unexpected => return Err(anyhow!("unexpected updater helper option: {unexpected}")),
        }
    }

    let expected_sha256 = expected_sha256
        .filter(|value| is_sha256(value))
        .ok_or_else(|| anyhow!("missing or invalid expected installer SHA-256"))?;
    let user_sid = result_user_sid
        .filter(|value| is_supported_user_sid(value))
        .ok_or_else(|| anyhow!("missing or invalid updater result user SID"))?;
    let request_id = result_request_id
        .filter(|value| is_update_request_id(value))
        .ok_or_else(|| anyhow!("missing or invalid updater result request id"))?;
    Ok(InstallerHelperArgs {
        installer_path: installer_path.ok_or_else(|| anyhow!("missing installer path"))?,
        expected_sha256,
        result_path: result_path.ok_or_else(|| anyhow!("missing result path"))?,
        install_log_path: install_log_path.ok_or_else(|| anyhow!("missing install log path"))?,
        result_target: UpdateResultTarget {
            user_sid,
            request_id,
        },
        silent,
    })
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn sha256_from_reader(reader: &mut impl Read) -> Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = reader
            .read(&mut buffer)
            .context("failed to read installer")?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format_sha256(&hasher.finalize()))
}

fn completed_at_string() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    format!("unix:{seconds}")
}

#[cfg(not(windows))]
fn write_update_result(
    path: &Path,
    result: &UpdateInstallResult,
    _target: &UpdateResultTarget,
) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow!("update result path has no parent"))?;
    fs::create_dir_all(parent)
        .with_context(|| format!("failed to create update result dir: {}", parent.display()))?;
    let temporary = path.with_extension("json.tmp");
    let data = serde_json::to_vec_pretty(result).context("failed to serialize update result")?;
    fs::write(&temporary, data)
        .with_context(|| format!("failed to write update result: {}", temporary.display()))?;
    if path.exists() {
        fs::remove_file(path)
            .with_context(|| format!("failed to replace update result: {}", path.display()))?;
    }
    fs::rename(&temporary, path)
        .with_context(|| format!("failed to publish update result: {}", path.display()))?;
    Ok(())
}

#[cfg(windows)]
fn write_update_result(
    _path: &Path,
    result: &UpdateInstallResult,
    target: &UpdateResultTarget,
) -> Result<()> {
    let registry_path = user_update_result_registry_path(&target.user_sid)?;
    let envelope = ProtectedUpdateResult {
        request_id: target.request_id.clone(),
        result: result.clone(),
    };
    let data = serde_json::to_string_pretty(&envelope)
        .context("failed to serialize protected update result")?;
    let key = windows_registry::USERS
        .create(&registry_path)
        .context("failed to open launching user updater result registry key")?;
    let pending_request = key
        .get_string(PENDING_UPDATE_REQUEST_REGISTRY_VALUE)
        .context("launching user has no pending updater request")?;
    if pending_request != target.request_id {
        return Err(anyhow!(
            "launching user's pending updater request does not match helper request"
        ));
    }
    key.set_string(UPDATE_RESULT_REGISTRY_VALUE, &data)
        .context("failed to write launching user updater result registry value")?;
    Ok(())
}

#[cfg(windows)]
fn read_protected_update_result() -> Result<Option<String>> {
    let Some(request_id) = read_pending_update_request()? else {
        return Ok(None);
    };
    let key = match windows_registry::CURRENT_USER.open(UPDATE_RESULT_REGISTRY_KEY) {
        Ok(key) => key,
        Err(_) => return Ok(None),
    };
    let data = match key.get_string(UPDATE_RESULT_REGISTRY_VALUE) {
        Ok(value) => value,
        Err(_) => return Ok(None),
    };
    select_protected_update_result(&data, &request_id)
}

#[cfg(not(windows))]
fn read_protected_update_result() -> Result<Option<String>> {
    Ok(None)
}

fn select_protected_update_result(data: &str, request_id: &str) -> Result<Option<String>> {
    let envelope: ProtectedUpdateResult = serde_json::from_str(data)
        .context("failed to parse launching user updater result registry value")?;
    if envelope.request_id != request_id {
        return Ok(None);
    }
    serde_json::to_string(&envelope.result)
        .map(Some)
        .context("failed to serialize selected updater result")
}

#[cfg(windows)]
fn read_pending_update_request() -> Result<Option<String>> {
    let key = match windows_registry::CURRENT_USER.open(UPDATE_RESULT_REGISTRY_KEY) {
        Ok(key) => key,
        Err(_) => return Ok(None),
    };
    match key.get_string(PENDING_UPDATE_REQUEST_REGISTRY_VALUE) {
        Ok(value) if is_update_request_id(&value) => Ok(Some(value)),
        Ok(_) => Err(anyhow!("invalid pending updater request id")),
        Err(_) => Ok(None),
    }
}

#[cfg(not(windows))]
fn read_pending_update_request() -> Result<Option<String>> {
    Ok(None)
}

fn user_update_result_registry_path(user_sid: &str) -> Result<String> {
    if !is_supported_user_sid(user_sid) {
        return Err(anyhow!("unsupported updater result user SID: {user_sid}"));
    }
    Ok(format!("{user_sid}\\{UPDATE_RESULT_REGISTRY_KEY}"))
}

#[cfg(windows)]
fn clear_protected_update_result() -> Result<()> {
    let key = windows_registry::CURRENT_USER
        .create(UPDATE_RESULT_REGISTRY_KEY)
        .context("failed to open updater request registry key for deletion")?;
    let _ = key.remove_value(PENDING_UPDATE_REQUEST_REGISTRY_VALUE);
    let _ = key.remove_value(UPDATE_RESULT_REGISTRY_VALUE);
    if key
        .get_string(PENDING_UPDATE_REQUEST_REGISTRY_VALUE)
        .is_ok()
        || key.get_string(UPDATE_RESULT_REGISTRY_VALUE).is_ok()
    {
        return Err(anyhow!("failed to remove updater result/request values"));
    }
    Ok(())
}

#[cfg(not(windows))]
fn clear_protected_update_result() -> Result<()> {
    Ok(())
}

#[derive(Debug)]
struct InstallerExecution {
    exit_code: i32,
    install_log_path: PathBuf,
}

#[cfg(windows)]
fn execute_verified_installer(
    installer_path: &Path,
    expected_sha256: &str,
    _requested_install_log_path: &Path,
    silent: bool,
) -> Result<InstallerExecution> {
    use std::{
        mem::size_of,
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt},
        process,
    };
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0},
            System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE},
            UI::{
                Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW},
                WindowsAndMessaging::SW_SHOWNORMAL,
            },
        },
    };

    // The download directory is user-writable and may contain reparse points.
    // Pin the downloaded bytes with a deny-write/delete handle, then copy those
    // exact bytes into a Program Files child that an unprivileged process cannot
    // replace before execution.
    let mut installer = fs::OpenOptions::new()
        .read(true)
        .share_mode(INSTALLER_LOCK_SHARE_MODE)
        .open(installer_path)
        .with_context(|| format!("failed to lock installer: {}", installer_path.display()))?;
    let actual_hash = sha256_from_reader(&mut installer)?;
    if !hashes_match(expected_sha256, &actual_hash) {
        return Err(anyhow!(
            "installer changed before elevation: expected {}, actual {}",
            expected_sha256,
            actual_hash
        ));
    }

    let helper_executable = env::current_exe().context("failed to resolve updater helper")?;
    let install_dir = protected_install_directory(&helper_executable)?;
    reject_reparse_point(&helper_executable, "protected updater helper")?;

    let protected_staging_dir = install_dir.join(PROTECTED_UPDATE_STAGING_DIRECTORY_NAME);
    fs::create_dir_all(&protected_staging_dir).with_context(|| {
        format!(
            "failed to create protected updater staging dir: {}",
            protected_staging_dir.display()
        )
    })?;
    reject_reparse_point(
        &protected_staging_dir,
        "protected updater staging directory",
    )?;

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let protected_installer_path = protected_staging_dir.join(format!(
        ".zeroconvert-setup-verified-{}-{nonce}.exe",
        process::id()
    ));
    let protected_install_log_path = protected_staging_dir.join(format!(
        "azookey-update-install-{}-{nonce}.log",
        process::id()
    ));
    struct ProtectedInstallerCleanup {
        file: PathBuf,
        directory: PathBuf,
    }
    impl Drop for ProtectedInstallerCleanup {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.file);
            let _ = fs::remove_dir(&self.directory);
        }
    }
    let _protected_cleanup = ProtectedInstallerCleanup {
        file: protected_installer_path.clone(),
        directory: protected_staging_dir.clone(),
    };
    let mut protected_installer = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .share_mode(INSTALLER_LOCK_SHARE_MODE)
        .open(&protected_installer_path)
        .with_context(|| {
            format!(
                "failed to create protected installer copy: {}",
                protected_installer_path.display()
            )
        })?;
    installer.seek(SeekFrom::Start(0))?;
    std::io::copy(&mut installer, &mut protected_installer)
        .context("failed to copy verified installer into Program Files")?;
    protected_installer
        .sync_all()
        .context("failed to flush protected installer copy")?;
    protected_installer.seek(SeekFrom::Start(0))?;
    let protected_hash = sha256_from_reader(&mut protected_installer)?;
    if !hashes_match(expected_sha256, &protected_hash) {
        return Err(anyhow!(
            "protected installer copy hash mismatch: expected {}, actual {}",
            expected_sha256,
            protected_hash
        ));
    }

    // The destination is now an independently verified file under the
    // protected Program Files ACL. Close the write handle before CreateProcess:
    // keeping it open with FILE_SHARE_READ only prevents the Windows loader
    // from reopening the executable and can deadlock ShellExecuteEx.
    drop(protected_installer);
    drop(installer);

    // The protected helper was already started with `runas`. Using `runas`
    // again here can leave a second UAC prompt waiting in a non-interactive
    // session. `open` inherits the helper's elevated token; the installer's
    // own requestedExecutionLevel still prompts if the helper was invoked
    // directly without elevation.
    let verb: Vec<u16> = std::ffi::OsStr::new("open")
        .encode_wide()
        .chain(Some(0))
        .collect();
    let executable: Vec<u16> = protected_installer_path
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let parameters = if silent {
        format!(
            "/SP- /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /RESTARTEXITCODE=3010 /LOG=\"{}\"",
            protected_install_log_path.display()
        )
    } else {
        format!(
            "/RESTARTEXITCODE=3010 /LOG=\"{}\"",
            protected_install_log_path.display()
        )
    };
    let parameters: Vec<u16> = std::ffi::OsStr::new(&parameters)
        .encode_wide()
        .chain(Some(0))
        .collect();
    let working_dir: Vec<u16> = protected_staging_dir
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();

    let mut execute_info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(executable.as_ptr()),
        lpParameters: PCWSTR(parameters.as_ptr()),
        lpDirectory: PCWSTR(working_dir.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    let result = (|| -> Result<InstallerExecution> {
        unsafe { ShellExecuteExW(&mut execute_info) }
            .context("failed to create elevated installer process")?;
        if execute_info.hProcess == HANDLE::default() {
            return Err(anyhow!(
                "ShellExecuteEx returned no installer process handle"
            ));
        }
        let process = execute_info.hProcess;
        let wait = unsafe { WaitForSingleObject(process, INFINITE) };
        if wait != WAIT_OBJECT_0 {
            let _ = unsafe { CloseHandle(process) };
            return Err(anyhow!("failed while waiting for installer: {wait:?}"));
        }
        let mut exit_code = 0_u32;
        let exit_result = unsafe { GetExitCodeProcess(process, &mut exit_code) }
            .context("failed to read installer exit code");
        let _ = unsafe { CloseHandle(process) };
        exit_result?;
        Ok(InstallerExecution {
            exit_code: exit_code as i32,
            install_log_path: protected_install_log_path,
        })
    })();
    result
}

#[cfg(not(windows))]
fn execute_verified_installer(
    _installer_path: &Path,
    _expected_sha256: &str,
    _install_log_path: &Path,
    _silent: bool,
) -> Result<InstallerExecution> {
    Err(anyhow!("the ZeroConvert IME updater helper is Windows-only"))
}

fn helper_result(args: &InstallerHelperArgs) -> UpdateInstallResult {
    let execution = execute_verified_installer(
        &args.installer_path,
        &args.expected_sha256,
        &args.install_log_path,
        args.silent,
    );
    // The helper has copied and re-verified the installer under Program Files
    // before it returns from execution. Remove only the exact staging shape
    // created by this updater; direct helper invocations must not be able to
    // turn an arbitrary --installer-path into an elevated delete primitive.
    cleanup_owned_update_staging(&args.installer_path);
    match execution {
        Ok(InstallerExecution {
            exit_code: exit_code @ (0 | 3010),
            install_log_path,
        }) => {
            let parent = install_log_path.parent().map(Path::to_path_buf);
            let _ = fs::remove_file(&install_log_path);
            if let Some(parent) = parent {
                let _ = fs::remove_dir(parent);
            }
            UpdateInstallResult {
                status: "success".to_string(),
                exit_code: Some(exit_code),
                needs_restart: exit_code == 3010,
                message: if exit_code == 3010 {
                    "更新が完了しました。Windows の再起動が必要です。".to_string()
                } else {
                    "更新が完了しました。".to_string()
                },
                completed_at: completed_at_string(),
                installer_path: Some(args.installer_path.display().to_string()),
                install_log_path: None,
            }
        }
        Ok(InstallerExecution {
            exit_code,
            install_log_path,
        }) => UpdateInstallResult {
            status: "failed".to_string(),
            exit_code: Some(exit_code),
            needs_restart: false,
            message: format!("更新に失敗しました。終了コード: {exit_code}"),
            completed_at: completed_at_string(),
            installer_path: Some(args.installer_path.display().to_string()),
            install_log_path: Some(install_log_path.display().to_string()),
        },
        Err(error) => UpdateInstallResult {
            status: "failed".to_string(),
            exit_code: None,
            needs_restart: false,
            message: error.to_string(),
            completed_at: completed_at_string(),
            installer_path: Some(args.installer_path.display().to_string()),
            install_log_path: None,
        },
    }
}

pub fn run_installer_helper_cli(args: impl IntoIterator<Item = OsString>) -> Result<()> {
    shared::enable_redirection_guard().map_err(anyhow::Error::msg)?;
    let executable = env::current_exe().context("failed to resolve updater helper executable")?;
    let file_name = executable
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if !file_name.eq_ignore_ascii_case(UPDATE_HELPER_EXE_NAME) {
        return Err(anyhow!(
            "updater helper mode is only available from {UPDATE_HELPER_EXE_NAME}"
        ));
    }

    let args = parse_installer_helper_args(args)?;
    let result = helper_result(&args);
    write_update_result(&args.result_path, &result, &args.result_target)?;
    if result.status == "success" {
        Ok(())
    } else {
        Err(anyhow!(result.message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::OsString, sync::MutexGuard};

    fn env_lock() -> MutexGuard<'static, ()> {
        crate::test_env_lock()
    }

    struct EnvGuard {
        _guard: MutexGuard<'static, ()>,
        release_api_url: Option<OsString>,
        current_version: Option<OsString>,
        appdata: Option<OsString>,
    }

    impl EnvGuard {
        fn new() -> Self {
            let guard = env_lock();
            Self {
                _guard: guard,
                release_api_url: env::var_os(RELEASE_API_URL_ENV),
                current_version: env::var_os(CURRENT_VERSION_ENV),
                appdata: env::var_os("APPDATA"),
            }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            unsafe {
                match &self.release_api_url {
                    Some(value) => env::set_var(RELEASE_API_URL_ENV, value),
                    None => env::remove_var(RELEASE_API_URL_ENV),
                }
                match &self.current_version {
                    Some(value) => env::set_var(CURRENT_VERSION_ENV, value),
                    None => env::remove_var(CURRENT_VERSION_ENV),
                }
                match &self.appdata {
                    Some(value) => env::set_var("APPDATA", value),
                    None => env::remove_var("APPDATA"),
                }
            }
        }
    }

    fn release(tag_name: &str) -> GithubRelease {
        let installer_name = format!("ZeroConvert-IME-setup-{tag_name}.exe");
        GithubRelease {
            tag_name: tag_name.to_string(),
            name: format!("Release {tag_name}"),
            html_url: "https://example.test/release".to_string(),
            body: "Release notes".to_string(),
            draft: false,
            prerelease: false,
            assets: vec![
                ReleaseAsset {
                    name: installer_name.clone(),
                    browser_download_url: format!("https://example.test/{installer_name}"),
                    size: Some(65_000_000),
                },
                ReleaseAsset {
                    name: SHA256SUMS_ASSET_NAME.to_string(),
                    browser_download_url: "https://example.test/SHA256SUMS.txt".to_string(),
                    size: Some(316),
                },
            ],
        }
    }

    #[test]
    fn default_release_api_points_to_zeroconvert_ime() {
        assert_eq!(
            DEFAULT_RELEASE_API_URL,
            "https://api.github.com/repos/g0083/ZeroConvert-IME/releases/latest"
        );
    }

    #[test]
    fn compares_versions_with_v_prefix() {
        let _env = EnvGuard::new();
        unsafe {
            env::set_var(CURRENT_VERSION_ENV, "0.10.0");
        }

        let response = update_check_response(&release("v0.11.0")).unwrap();

        assert!(response.update_available);
        assert_eq!(response.latest_version, "0.11.0");
        assert_eq!(
            response.installer_asset_name.as_deref(),
            Some("ZeroConvert-IME-setup-v0.11.0.exe")
        );
    }

    #[test]
    fn reports_no_update_for_same_version() {
        let _env = EnvGuard::new();
        unsafe {
            env::set_var(CURRENT_VERSION_ENV, "0.10.0");
        }

        let response = update_check_response(&release("v0.10.0")).unwrap();

        assert!(!response.update_available);
    }

    #[test]
    fn compares_prerelease_suffixes_as_semver() {
        let _env = EnvGuard::new();
        unsafe {
            env::set_var(CURRENT_VERSION_ENV, "0.1.0-batao.2");
        }

        let response = update_check_response(&release("v0.1.0-batao.10")).unwrap();

        assert!(response.update_available);
    }

    #[test]
    fn validation_build_does_not_downgrade_to_its_base_release() {
        let _env = EnvGuard::new();
        unsafe {
            env::set_var(CURRENT_VERSION_ENV, "0.10.1-dev.1842.gd1525a6b");
        }

        let response = update_check_response(&release("v0.10.0")).unwrap();

        assert!(!response.update_available);
    }

    #[test]
    fn validation_build_updates_to_the_next_release() {
        let _env = EnvGuard::new();
        unsafe {
            env::set_var(CURRENT_VERSION_ENV, "0.10.1-dev.1842.gd1525a6b");
        }

        let response = update_check_response(&release("v0.10.1")).unwrap();

        assert!(response.update_available);
    }

    #[test]
    fn selects_zeroconvert_versioned_release_assets() {
        let assets = select_release_assets(&release("v0.10.0")).unwrap();

        assert_eq!(assets.installer_name, "ZeroConvert-IME-setup-v0.10.0.exe");
        assert_eq!(
            assets.installer_url,
            "https://example.test/ZeroConvert-IME-setup-v0.10.0.exe"
        );
        assert_eq!(assets.sha256sums_url, "https://example.test/SHA256SUMS.txt");
    }

    #[test]
    fn picks_best_windows_release_skipping_site_and_model_tags() {
        let site_release = GithubRelease {
            tag_name: "site-202612081709-2d1a1f5".to_string(),
            name: "Web demo".to_string(),
            html_url: "https://example.test/site".to_string(),
            body: String::new(),
            draft: false,
            prerelease: false,
            assets: vec![],
        };
        let model_release = GithubRelease {
            tag_name: "models-v4.5".to_string(),
            name: "Models".to_string(),
            html_url: "https://example.test/models".to_string(),
            body: String::new(),
            draft: false,
            prerelease: false,
            assets: vec![],
        };
        let app_v10 = release("v0.10.0");
        let app_v11 = release("v0.11.0");
        let draft_v12 = GithubRelease {
            draft: true,
            ..release("v0.12.0")
        };

        let best = pick_best_windows_release(&[
            site_release,
            model_release,
            app_v10,
            app_v11,
            draft_v12,
        ])
        .unwrap();

        assert_eq!(best.tag_name, "v0.11.0");
    }

    #[test]
    fn rejects_missing_release_asset() {
        let empty = GithubRelease {
            assets: vec![],
            ..release("v0.10.0")
        };
        let err = select_release_assets(&empty).unwrap_err();

        assert!(err.to_string().contains("ZeroConvert-IME-setup-v0.10.0.exe"));
    }

    #[test]
    fn rejects_missing_hash_asset() {
        let no_hash = GithubRelease {
            assets: vec![ReleaseAsset {
                name: "ZeroConvert-IME-setup-v0.10.0.exe".to_string(),
                browser_download_url: "https://example.test/ZeroConvert-IME-setup-v0.10.0.exe"
                    .to_string(),
                size: None,
            }],
            ..release("v0.10.0")
        };

        let err = select_release_assets(&no_hash).unwrap_err();

        assert!(err.to_string().contains(SHA256SUMS_ASSET_NAME));
    }

    #[test]
    fn rejects_unrelated_installer_asset_name() {
        let bad = GithubRelease {
            assets: vec![
                ReleaseAsset {
                    name: "other-setup-old.exe".to_string(),
                    browser_download_url: "https://example.test/other-setup-old.exe".to_string(),
                    size: None,
                },
                ReleaseAsset {
                    name: SHA256SUMS_ASSET_NAME.to_string(),
                    browser_download_url: "https://example.test/SHA256SUMS.txt".to_string(),
                    size: None,
                },
            ],
            ..release("v0.10.0")
        };

        let err = select_release_assets(&bad).unwrap_err();

        assert!(err.to_string().contains("ZeroConvert-IME-setup-v0.10.0.exe"));
    }

    #[test]
    fn parses_sha256sum_for_installer() {
        let hash = "fb648168d62a05c55ae0e9184947411e150a16f5ffeb6608ba932bd61303f409";
        let asset_name = "ZeroConvert-IME-setup-v0.10.0.exe";
        let contents = format!("{hash}  {asset_name}\n");

        let parsed = parse_sha256sum(&contents, asset_name).unwrap();

        assert_eq!(parsed, hash.to_ascii_lowercase());
    }

    #[test]
    fn rejects_hash_mismatch() {
        assert!(!hashes_match(
            "a".repeat(64).as_str(),
            "b".repeat(64).as_str()
        ));
    }

    #[test]
    fn partial_download_path_stays_out_of_final_installer_name() {
        let path = PathBuf::from(r"C:\Temp\ZeroConvert-IME-setup-v0.10.0.exe");

        let partial = partial_download_path(&path);

        assert_eq!(
            partial.file_name().and_then(|name| name.to_str()),
            Some("ZeroConvert-IME-setup-v0.10.0.exe.part")
        );
    }

    #[test]
    fn cleanup_removes_final_and_partial_downloads() {
        let temp = tempfile::tempdir().unwrap();
        let installer = temp.path().join("ZeroConvert-IME-setup-v0.10.0.exe");
        let partial = partial_download_path(&installer);
        fs::write(&installer, b"final").unwrap();
        fs::write(&partial, b"partial").unwrap();

        cleanup_download_paths(&installer);

        assert!(!installer.exists());
        assert!(!partial.exists());
    }

    #[test]
    fn cleanup_removes_only_the_owned_updater_staging_shape() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let staging = env::temp_dir().join(format!(
            "{UPDATE_DOWNLOAD_STAGING_PREFIX}{}{nonce}",
            std::process::id()
        ));
        fs::create_dir(&staging).unwrap();
        let installer = staging.join("ZeroConvert-IME-setup-v0.10.0.exe");
        fs::write(&installer, b"installer").unwrap();
        fs::write(partial_download_path(&installer), b"partial").unwrap();
        fs::write(staging.join("azookey-update-install.log"), b"log").unwrap();

        assert!(is_owned_update_staging_installer(&installer));
        cleanup_owned_update_staging(&installer);

        assert!(!staging.exists());
        assert!(!is_owned_update_staging_installer(
            &env::temp_dir()
                .join("unrelated")
                .join("ZeroConvert-IME-setup-v0.10.0.exe")
        ));
        assert!(!is_owned_update_staging_installer(
            &env::temp_dir()
                .join(format!("{UPDATE_DOWNLOAD_STAGING_PREFIX}123"))
                .join("unrelated.txt")
        ));
        assert!(!is_owned_update_staging_installer(
            &env::temp_dir()
                .join(format!("{UPDATE_DOWNLOAD_STAGING_PREFIX}not-a-nonce"))
                .join("ZeroConvert-IME-setup-v0.10.0.exe")
        ));
    }

    #[test]
    fn parses_protected_helper_arguments_without_losing_path_spaces() {
        let expected_hash = "a".repeat(64);
        let args = parse_installer_helper_args(
            [
                "--installer-path",
                r"C:\User Data\ZeroConvert-IME-setup-v0.10.0.exe",
                "--expected-sha256",
                &expected_hash,
                "--result-path",
                r"C:\User Data\update-result.json",
                "--install-log-path",
                r"C:\User Data\install.log",
                "--result-user-sid",
                "S-1-5-21-100-200-300-400",
                "--result-request-id",
                "abc123-def456",
            ]
            .into_iter()
            .map(OsString::from),
        )
        .unwrap();

        assert_eq!(
            args.installer_path,
            PathBuf::from(r"C:\User Data\ZeroConvert-IME-setup-v0.10.0.exe")
        );
        assert_eq!(args.expected_sha256, expected_hash);
        assert_eq!(args.result_target.user_sid, "S-1-5-21-100-200-300-400");
        assert_eq!(args.result_target.request_id, "abc123-def456");
        assert!(!args.silent);
        assert_eq!(
            args.result_path,
            PathBuf::from(r"C:\User Data\update-result.json")
        );
    }

    #[test]
    fn parses_silent_installer_helper_mode() {
        let expected_hash = "a".repeat(64);
        let args = parse_installer_helper_args(
            [
                "--installer-path",
                "installer.exe",
                "--expected-sha256",
                &expected_hash,
                "--result-path",
                "result.json",
                "--install-log-path",
                "install.log",
                "--result-user-sid",
                "S-1-12-1-100-200-300-400",
                "--result-request-id",
                "123abc-456def",
                "--silent",
            ]
            .into_iter()
            .map(OsString::from),
        )
        .unwrap();

        assert!(args.silent);
    }

    #[test]
    fn rejects_invalid_helper_hash() {
        let error = parse_installer_helper_args(
            [
                "--installer-path",
                "installer.exe",
                "--expected-sha256",
                "not-a-hash",
                "--result-path",
                "result.json",
                "--install-log-path",
                "install.log",
                "--result-user-sid",
                "S-1-5-21-100-200-300-400",
                "--result-request-id",
                "abc123-def456",
            ]
            .into_iter()
            .map(OsString::from),
        )
        .unwrap_err();

        assert!(error.to_string().contains("SHA-256"));
    }

    #[test]
    fn launching_user_result_path_accepts_only_user_sid_shapes() {
        assert_eq!(
            user_update_result_registry_path("S-1-5-21-100-200-300-400").unwrap(),
            r"S-1-5-21-100-200-300-400\Software\Azookey"
        );
        assert!(user_update_result_registry_path(r"S-1-5-21-100\..\Microsoft\Windows").is_err());
        assert!(user_update_result_registry_path("S-1-5-32-544").is_err());
    }

    #[test]
    fn protected_result_must_match_launching_user_request() {
        let result = UpdateInstallResult {
            status: "success".to_string(),
            exit_code: Some(3010),
            needs_restart: true,
            message: "updated".to_string(),
            completed_at: "unix:1".to_string(),
            installer_path: None,
            install_log_path: None,
        };
        let data = serde_json::to_string(&ProtectedUpdateResult {
            request_id: "current-request".to_string(),
            result: result.clone(),
        })
        .unwrap();

        let selected = select_protected_update_result(&data, "current-request")
            .unwrap()
            .unwrap();
        assert_eq!(
            serde_json::from_str::<UpdateInstallResult>(&selected).unwrap(),
            result
        );
        assert!(select_protected_update_result(&data, "stale-request")
            .unwrap()
            .is_none());
    }

    #[test]
    fn hashes_the_bytes_read_from_the_locked_installer_handle() {
        let mut bytes = &b"verified installer bytes"[..];
        assert_eq!(
            sha256_from_reader(&mut bytes).unwrap(),
            "f12fa6b847f35162dbbacc2fe6870f73824c25140f77218e49b047beb434cfef"
        );
    }

    #[test]
    fn installer_lock_allows_reads_but_denies_write_and_delete_sharing() {
        assert_eq!(INSTALLER_LOCK_SHARE_MODE, 0x0000_0001);
    }

    #[test]
    fn env_overrides_are_used() {
        let _env = EnvGuard::new();
        unsafe {
            env::set_var(RELEASE_API_URL_ENV, "http://127.0.0.1:7777/latest.json");
            env::set_var(CURRENT_VERSION_ENV, "0.0.1");
        }

        assert_eq!(release_api_url(), "http://127.0.0.1:7777/latest.json");
        assert_eq!(current_version_string().unwrap(), "0.0.1");
    }

    #[test]
    fn update_result_is_taken_once() {
        let _env = EnvGuard::new();
        let temp = tempfile::tempdir().unwrap();
        unsafe {
            env::set_var("APPDATA", temp.path());
        }
        let path = update_result_path().unwrap();
        fs::write(
            &path,
            r#"{
  "status": "success",
  "exit_code": 3010,
  "needs_restart": true,
  "message": "restart required",
  "completed_at": "2026-05-27T00:00:00Z",
  "installer_path": "installer.exe",
  "install_log_path": "install.log"
}"#,
        )
        .unwrap();

        let result = take_update_install_result().unwrap().unwrap();

        assert_eq!(result.exit_code, Some(3010));
        assert!(result.needs_restart);
        assert_eq!(
            result.message,
            "更新が完了しました。Windows の再起動が必要です。"
        );
        assert!(take_update_install_result().unwrap().is_none());
    }

    #[test]
    fn protected_update_result_takes_priority_over_malformed_legacy_file() {
        let temp = tempfile::tempdir().unwrap();
        let legacy_path = temp.path().join(UPDATE_RESULT_FILENAME);
        fs::write(&legacy_path, "not valid json").unwrap();
        let protected = r#"{
  "status": "success",
  "exit_code": 0,
  "needs_restart": false,
  "message": "updated",
  "completed_at": "2026-07-21T00:00:00Z",
  "installer_path": "protected-installer.exe",
  "install_log_path": null
}"#
        .to_string();

        let (selected, from_legacy) =
            select_update_result_data(Some(protected.clone()), &legacy_path)
                .unwrap()
                .unwrap();

        assert_eq!(selected, protected);
        assert!(!from_legacy);
    }

    #[test]
    fn update_result_recovers_legacy_failed_restart_exit_code() {
        let _env = EnvGuard::new();
        let temp = tempfile::tempdir().unwrap();
        unsafe {
            env::set_var("APPDATA", temp.path());
        }
        let path = update_result_path().unwrap();
        fs::write(
            &path,
            r#"{
  "status": "failed",
  "exit_code": 3010,
  "needs_restart": false,
  "message": "failed",
  "completed_at": "2026-05-27T00:00:00Z",
  "installer_path": "installer.exe",
  "install_log_path": "install.log"
}"#,
        )
        .unwrap();

        let result = take_update_install_result().unwrap().unwrap();

        assert_eq!(result.status, "success");
        assert_eq!(result.exit_code, Some(3010));
        assert!(result.needs_restart);
        assert_eq!(
            result.message,
            "更新が完了しました。Windows の再起動が必要です。"
        );
    }

    #[test]
    fn update_result_replaces_failed_exit_code_message() {
        let _env = EnvGuard::new();
        let temp = tempfile::tempdir().unwrap();
        unsafe {
            env::set_var("APPDATA", temp.path());
        }
        let path = update_result_path().unwrap();
        fs::write(
            &path,
            r#"{
  "status": "failed",
  "exit_code": 42,
  "needs_restart": false,
  "message": "failed",
  "completed_at": "2026-05-27T00:00:00Z",
  "installer_path": "installer.exe",
  "install_log_path": "install.log"
}"#,
        )
        .unwrap();

        let result = take_update_install_result().unwrap().unwrap();

        assert_eq!(result.status, "failed");
        assert_eq!(result.exit_code, Some(42));
        assert!(!result.needs_restart);
        assert_eq!(result.message, "更新に失敗しました。終了コード: 42");
    }

    #[test]
    fn update_result_preserves_success_exit_zero() {
        let result: UpdateInstallResult = serde_json::from_str(
            r#"{
  "status": "success",
  "exit_code": 0,
  "needs_restart": false,
  "message": "updated",
  "completed_at": "2026-05-27T00:00:00Z",
  "installer_path": "installer.exe",
  "install_log_path": null
}"#,
        )
        .unwrap();

        assert_eq!(result.status, "success");
        assert_eq!(result.exit_code, Some(0));
        assert!(!result.needs_restart);
    }

    #[test]
    fn update_result_preserves_failed_exit_code() {
        let result: UpdateInstallResult = serde_json::from_str(
            r#"{
  "status": "failed",
  "exit_code": 42,
  "needs_restart": false,
  "message": "failed",
  "completed_at": "2026-05-27T00:00:00Z",
  "installer_path": "installer.exe",
  "install_log_path": "install.log"
}"#,
        )
        .unwrap();

        assert_eq!(result.status, "failed");
        assert_eq!(result.exit_code, Some(42));
        assert!(!result.needs_restart);
    }

    #[test]
    fn split_byte_ranges_covers_entire_file_without_gaps() {
        assert_eq!(
            split_byte_ranges(10, 4),
            vec![(0, 2), (3, 5), (6, 7), (8, 9)]
        );
        assert_eq!(split_byte_ranges(2, 4), vec![(0, 0), (1, 1)]);
        assert!(split_byte_ranges(0, 4).is_empty());
        assert!(split_byte_ranges(100, 0).is_empty());
    }
}
