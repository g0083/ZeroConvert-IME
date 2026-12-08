use serde::{Deserialize, Serialize};
pub mod assist_policy;
pub mod composing_buffer;
pub mod conversion_policy;
pub mod cpu_tuning;
pub mod cpu_tuning_policy;
pub mod english_dictionary;
pub mod english_learning;
pub mod learning_policy;
pub mod session_policy;
use std::{
    collections::HashMap,
    env, error, fmt, fs, io,
    path::{Path, PathBuf},
    sync::OnceLock,
};

// Generated Tonic APIs prescribe tonic::Status as their error type.
#[allow(clippy::result_large_err)]
pub mod proto {
    include!(concat!(env!("OUT_DIR"), "/azookey.rs"));
    include!(concat!(env!("OUT_DIR"), "/window.rs"));
    pub const FILE_DESCRIPTOR_SET: &[u8] =
        tonic::include_file_descriptor_set!("azookey_service_descriptor");
}

/// Candidate identifiers reserved for the experimental AI assist layer.
///
/// These candidates are produced by the server's AI assist pipeline and are
/// never known to the conversion engine's learning cache, so the server must
/// intercept them instead of forwarding them to the engine.
pub mod ai_candidate {
    /// 💡 もしかして (誤字補正) candidate.
    pub const TYPO_CORRECTION: u64 = crate::assist_policy::TYPO_CORRECTION;
    /// 🔮 ZeroCon先読み candidate.
    pub const PREDICTIVE: u64 = crate::assist_policy::PREDICTIVE;
    /// ⚡ 動的マクロ (日付・時刻・インライン計算) candidate.
    pub const DYNAMIC_MACRO: u64 = 999_903;
    /// Experimental Japanese-to-English translation (never a learning candidate).
    pub const TRANSLATION: u64 = crate::assist_policy::TRANSLATION;
    /// Learned English-mode word / completion candidate.
    pub const ENGLISH_LEARNING: u64 = 999_905;
    /// English word promoted to the top conversion candidate when typed in Japanese mode.
    pub const ENGLISH_FALLBACK: u64 = 999_906;
    /// Secondary English fallback / completion candidates inserted at rank 2+ (Tier 1) or rank 3+ (Tier 2).
    pub const ENGLISH_FALLBACK_SECONDARY: u64 = 999_907;

    /// Lowest id of the reserved AI assist range.
    const AI_ASSIST_RANGE_START: u64 = TYPO_CORRECTION;
    /// Exclusive upper bound of the reserved AI assist range.
    const AI_ASSIST_RANGE_END: u64 = 1_000_000;

    /// Returns true when the candidate id belongs to the reserved AI assist
    /// range and therefore must not reach the conversion engine.
    pub fn is_ai_assist_candidate(candidate_id: u64) -> bool {
        (AI_ASSIST_RANGE_START..AI_ASSIST_RANGE_END).contains(&candidate_id)
    }
}

// Keep runtime prediction/assist separate from the settings application's benchmark process (8090).
pub const PREDICTION_SERVER_PORT: u16 = 18091;
pub const TRANSLATION_SERVER_PORT: u16 = 18092;
pub mod runtime_assets;

/// WM_APP range message the candidate UI posts to the engine message window
/// when the user clicks a candidate. wParam carries the zero-based index.
pub const ENGINE_CANDIDATE_SELECT_MESSAGE: u32 = 0x8000 + 0x4B1;

/// WM_APP range message the candidate UI posts to the engine message window
/// when the user asks to delete a candidate's learning. wParam carries the
/// zero-based index, which the client resolves to the engine's candidate id.
pub const ENGINE_CANDIDATE_FORGET_MESSAGE: u32 = 0x8000 + 0x4B2;

/// WM_APP range message the candidate UI posts to the engine message window
/// when the user clicks an applied typo-correction pill to revert it.
pub const ENGINE_TYPO_UNDO_MESSAGE: u32 = 0x8000 + 0x4B3;

/// WM_APP range internal message the client's background append worker posts
/// to the engine message window when an async AppendText RPC completes.
/// Defined here alongside the UI-posted messages so all engine window message
/// IDs stay in one place and cannot collide.
pub const ENGINE_ASYNC_APPEND_COMPLETE_MESSAGE: u32 = 0x8000 + 0x4B4;

/// WM_APP range message the candidate UI posts to the engine message window
/// when the user clicks an AI assist pill (typo proposal, prediction, or
/// translation) in the ruby overlay to adopt it with Tab-equivalent behavior.
pub const ENGINE_ASSIST_ADOPT_MESSAGE: u32 = 0x8000 + 0x4B5;

#[cfg(windows)]
pub mod model_update;
pub mod translation_http;
pub mod translation_session;

// Desktop LOCAL pipe names are global in NPFS, so every leaf includes the
// Terminal Services session ID. AppContainer clients resolve LOCAL inside their
// package namespace; the server publishes the same suffixed leaf there too.
static PIPE_PATHS: OnceLock<Result<[String; 3], String>> = OnceLock::new();

#[cfg(any(windows, test))]
fn pipe_paths_for_session(session_id: u32) -> [String; 3] {
    ["azookey_server", "azookey_ui", "azookey_launcher"]
        .map(|leaf| format!(r"\\.\pipe\LOCAL\{leaf}_s{session_id}"))
}

fn session_pipe_path(index: usize) -> io::Result<&'static str> {
    PIPE_PATHS
        .get_or_init(|| {
            #[cfg(windows)]
            {
                use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;

                let mut session_id = 0;
                unsafe { ProcessIdToSessionId(std::process::id(), &mut session_id) }
                    .map_err(|error| format!("Failed to get IPC process session: {error}"))?;
                Ok(pipe_paths_for_session(session_id))
            }
            #[cfg(not(windows))]
            {
                Err("Session-specific named pipes require Windows".to_owned())
            }
        })
        .as_ref()
        .map(|paths| paths[index].as_str())
        .map_err(|message| io::Error::other(message.clone()))
}

pub fn server_pipe_path() -> io::Result<&'static str> {
    session_pipe_path(0)
}

pub fn ui_pipe_path() -> io::Result<&'static str> {
    session_pipe_path(1)
}

pub fn launcher_pipe_path() -> io::Result<&'static str> {
    session_pipe_path(2)
}

// Bounds the suffix-bearing candidate payload and snapshot cloning performed
// when clause navigation starts. Longer compositions continue lazily.
pub const MAX_PREPARED_CLAUSE_ADVANCES: usize = 16;

#[cfg(windows)]
pub fn open_named_pipe_client_handle(
    pipe_path: &str,
) -> io::Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::HANDLE,
            Storage::FileSystem::{
                CreateFileW, FILE_FLAG_OVERLAPPED, FILE_READ_ATTRIBUTES, FILE_READ_DATA,
                FILE_SHARE_MODE, FILE_WRITE_DATA, OPEN_EXISTING, SECURITY_IDENTIFICATION,
                SECURITY_SQOS_PRESENT, SYNCHRONIZE,
            },
        },
    };

    let pipe_path_wide = pipe_path.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
    let desired_access = (FILE_READ_DATA | FILE_WRITE_DATA | FILE_READ_ATTRIBUTES | SYNCHRONIZE).0;
    let flags = FILE_FLAG_OVERLAPPED | SECURITY_IDENTIFICATION | SECURITY_SQOS_PRESENT;
    let handle = unsafe {
        CreateFileW(
            PCWSTR(pipe_path_wide.as_ptr()),
            desired_access,
            FILE_SHARE_MODE(0),
            None,
            OPEN_EXISTING,
            flags,
            HANDLE::default(),
        )
    }
    .map_err(|_| io::Error::last_os_error())?;

    Ok(unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

#[cfg(test)]
mod pipe_path_tests {
    use super::pipe_paths_for_session;

    #[test]
    fn ipc_pipe_paths_share_the_explicit_session_suffix() {
        assert_eq!(
            pipe_paths_for_session(7),
            [
                r"\\.\pipe\LOCAL\azookey_server_s7",
                r"\\.\pipe\LOCAL\azookey_ui_s7",
                r"\\.\pipe\LOCAL\azookey_launcher_s7",
            ]
        );
    }

    #[test]
    fn every_pipe_name_is_distinct_within_and_between_sessions() {
        let sessions = [0, 1, 7, 8, u32::MAX];
        let paths = sessions.map(pipe_paths_for_session);
        for (index, session_paths) in paths.iter().enumerate() {
            for (pipe_index, path) in session_paths.iter().enumerate() {
                assert!(!session_paths[..pipe_index].contains(path));
                for other_session_paths in &paths[..index] {
                    assert!(!other_session_paths.contains(path));
                }
            }
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn unsupported_session_lookup_fails_without_a_fixed_path_fallback() {
        assert!(super::server_pipe_path().is_err());
        assert!(super::ui_pipe_path().is_err());
        assert!(super::launcher_pipe_path().is_err());
    }
}

/// Enables RedirectionGuard before a privileged process reads or writes data
/// below user-writable directories. The policy blocks traversal through
/// junctions and symbolic links created by non-administrators.
#[cfg(windows)]
pub fn enable_redirection_guard() -> Result<(), String> {
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetProcessMitigationPolicy, ProcessRedirectionTrustPolicy,
        SetProcessMitigationPolicy,
    };

    const ENFORCE_REDIRECTION_TRUST: u32 = 1;
    let requested = ENFORCE_REDIRECTION_TRUST;
    unsafe {
        SetProcessMitigationPolicy(
            ProcessRedirectionTrustPolicy,
            (&requested as *const u32).cast(),
            std::mem::size_of::<u32>(),
        )
        .map_err(|error| format!("failed to enable RedirectionGuard: {error}"))?;
    }

    let mut actual = 0_u32;
    unsafe {
        GetProcessMitigationPolicy(
            GetCurrentProcess(),
            ProcessRedirectionTrustPolicy,
            (&mut actual as *mut u32).cast(),
            std::mem::size_of::<u32>(),
        )
        .map_err(|error| format!("failed to verify RedirectionGuard: {error}"))?;
    }
    if actual & ENFORCE_REDIRECTION_TRUST == 0 {
        return Err("RedirectionGuard is not enforced for this process".to_string());
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn enable_redirection_guard() -> Result<(), String> {
    Ok(())
}

fn get_config_root() -> Result<PathBuf, ConfigError> {
    let appdata = env::var_os("APPDATA").ok_or(ConfigError::MissingAppData)?;
    Ok(PathBuf::from(appdata).join("Azookey"))
}

const SETTINGS_FILENAME: &str = "settings.json";
const CONFIG_VERSION: &str = "0.1.3";
const LEGACY_MIGRATION_TARGET_VERSION: &str = "0.1.2";
pub const LIVE_CONVERSION_READING_VERTICAL_ADJUSTMENT_MIN: i32 = -12;
pub const LIVE_CONVERSION_READING_VERTICAL_ADJUSTMENT_MAX: i32 = 12;
pub const LIVE_CONVERSION_READING_VERTICAL_ADJUSTMENT_DEFAULT: i32 = 4;

/// Exit code used by the UI process when it re-launches itself with a UIAccess enabled
/// token. The launcher treats it as "the UI now runs as a separate process" and does not
/// start yet another UI, which would otherwise turn the hand-off into an endless
/// respawn loop.
pub const UIACCESS_HANDOFF_EXIT_CODE: i32 = 0x5A;

fn default_copy_translation_popup() -> bool {
    true
}

fn default_selection_popup_auto_dismiss_secs() -> u32 {
    4
}

#[cfg(windows)]
pub mod jev_credentials;

#[derive(Debug)]
pub enum ConfigError {
    MissingAppData,
    CreateDir {
        path: PathBuf,
        source: io::Error,
    },
    Read {
        path: PathBuf,
        source: io::Error,
    },
    Parse {
        path: PathBuf,
        source: serde_json::Error,
    },
    InvalidVersion {
        path: PathBuf,
        version: String,
        source: semver::Error,
    },
    FutureVersion {
        path: PathBuf,
        stored: String,
        current: String,
    },
    Lock {
        message: String,
    },
    Backup {
        from: PathBuf,
        to: PathBuf,
        source: io::Error,
    },
    Serialize {
        source: serde_json::Error,
    },
    WriteTemp {
        path: PathBuf,
        source: io::Error,
    },
    Persist {
        from: PathBuf,
        to: PathBuf,
        source: io::Error,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::MissingAppData => write!(f, "APPDATA is not set"),
            ConfigError::CreateDir { path, source } => {
                write!(
                    f,
                    "failed to create config directory {}: {}",
                    path.display(),
                    source
                )
            }
            ConfigError::Read { path, source } => {
                write!(f, "failed to read config {}: {}", path.display(), source)
            }
            ConfigError::Parse { path, source } => {
                write!(f, "failed to parse config {}: {}", path.display(), source)
            }
            ConfigError::InvalidVersion {
                path,
                version,
                source,
            } => write!(
                f,
                "invalid settings version {version:?} in {}: {source}",
                path.display()
            ),
            ConfigError::FutureVersion {
                path,
                stored,
                current,
            } => write!(
                f,
                "settings version {stored} in {} is newer than supported version {current}; refusing to rewrite it",
                path.display()
            ),
            ConfigError::Lock { message } => {
                write!(f, "failed to acquire config write lock: {message}")
            }
            ConfigError::Backup { from, to, source } => write!(
                f,
                "failed to back up corrupted config {} to {}: {}",
                from.display(),
                to.display(),
                source
            ),
            ConfigError::Serialize { source } => {
                write!(f, "failed to serialize config: {}", source)
            }
            ConfigError::WriteTemp { path, source } => {
                write!(
                    f,
                    "failed to write temporary config {}: {}",
                    path.display(),
                    source
                )
            }
            ConfigError::Persist { from, to, source } => write!(
                f,
                "failed to replace config {} with {}: {}",
                to.display(),
                from.display(),
                source
            ),
        }
    }
}

impl error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            ConfigError::MissingAppData
            | ConfigError::FutureVersion { .. }
            | ConfigError::Lock { .. } => None,
            ConfigError::CreateDir { source, .. }
            | ConfigError::Read { source, .. }
            | ConfigError::Backup { source, .. }
            | ConfigError::WriteTemp { source, .. }
            | ConfigError::Persist { source, .. } => Some(source),
            ConfigError::Parse { source, .. } | ConfigError::Serialize { source } => Some(source),
            ConfigError::InvalidVersion { source, .. } => Some(source),
        }
    }
}

impl ConfigError {
    pub fn is_user_dictionary_error(&self) -> bool {
        match self {
            Self::Read { path, .. } | Self::Parse { path, .. } => path
                .file_name()
                .is_some_and(|name| name == USER_DICTIONARY_FILENAME),
            _ => false,
        }
    }

    pub fn is_version_compatibility_error(&self) -> bool {
        matches!(
            self,
            ConfigError::InvalidVersion { .. } | ConfigError::FutureVersion { .. }
        )
    }
}

/// Serializes settings read-modify-write operations across azooKey processes.
///
/// `AppConfig::write` acquires this guard before checking the on-disk version,
/// so a future-version process cannot replace the file between that check and
/// the atomic file replacement. Callers that read before writing can acquire
/// the same guard around the whole transaction; Windows mutexes are reentrant
/// for their owning thread.
pub struct ConfigWriteGuard {
    #[cfg(windows)]
    handle: windows::Win32::Foundation::HANDLE,
}

impl ConfigWriteGuard {
    #[cfg(windows)]
    pub fn acquire() -> Result<Self, ConfigError> {
        use windows::{
            core::w,
            Win32::{
                Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0},
                System::Threading::{CreateMutexW, WaitForSingleObject, INFINITE},
            },
        };

        let handle = unsafe { CreateMutexW(None, false, w!("Local\\AzookeyWindowsConfigUpdate")) }
            .map_err(|error| ConfigError::Lock {
                message: format!("failed to create mutex: {error}"),
            })?;
        let wait = unsafe { WaitForSingleObject(handle, INFINITE) };
        if wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED {
            Ok(Self { handle })
        } else {
            let _ = unsafe { CloseHandle(handle) };
            Err(ConfigError::Lock {
                message: format!("unexpected wait result: {}", wait.0),
            })
        }
    }

    #[cfg(not(windows))]
    pub fn acquire() -> Result<Self, ConfigError> {
        Ok(Self {})
    }
}

impl Drop for ConfigWriteGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            use windows::Win32::{Foundation::CloseHandle, System::Threading::ReleaseMutex};

            let _ = unsafe { ReleaseMutex(self.handle) };
            let _ = unsafe { CloseHandle(self.handle) };
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfigRecovery {
    pub original_path: PathBuf,
    pub backup_path: PathBuf,
}

#[derive(Debug)]
pub struct AppConfigLoadResult {
    pub config: AppConfig,
    pub recovery: Option<ConfigRecovery>,
    pub rewrite_error: Option<ConfigError>,
}

pub use conversion_policy::CHARACTER_WIDTH_SYMBOL_DEFAULTS;

pub fn default_symbol_fullwidth_map() -> HashMap<String, bool> {
    CHARACTER_WIDTH_SYMBOL_DEFAULTS
        .into_iter()
        .map(|(symbol, is_fullwidth)| (symbol.to_string(), is_fullwidth))
        .collect()
}

#[derive(Debug, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WidthMode {
    Half,
    Full,
}

#[derive(Debug, Default, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PunctuationStyle {
    #[default]
    ToutenKuten,
    FullwidthCommaFullwidthPeriod,
    ToutenFullwidthPeriod,
    FullwidthCommaKuten,
}

#[derive(Debug, Default, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SymbolStyle {
    #[default]
    CornerBracketMiddleDot,
    SquareBracketBackslash,
    CornerBracketBackslash,
    SquareBracketMiddleDot,
}

#[derive(Debug, Default, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SpaceInputMode {
    #[default]
    AlwaysHalf,
    #[serde(alias = "always_full")]
    FollowInputMode,
}

#[derive(Debug, Default, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NumpadInputMode {
    #[default]
    DirectInput,
    AlwaysHalf,
    FollowInputMode,
}

#[derive(Debug, Default, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LearningMode {
    #[default]
    Enabled,
    ReadOnly,
    Disabled,
}

impl LearningMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Enabled => "enabled",
            Self::ReadOnly => "read_only",
            Self::Disabled => "disabled",
        }
    }

    pub fn capability(self) -> learning_policy::LearningCapability {
        learning_policy::capability(self.as_str())
    }
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
pub struct CharacterWidthGroups {
    pub alphabet: WidthMode,
    pub number: WidthMode,
    pub bracket: WidthMode,
    pub comma_period: WidthMode,
    pub middle_dot_corner_bracket: WidthMode,
    pub quote: WidthMode,
    pub colon_semicolon: WidthMode,
    pub hash_group: WidthMode,
    pub tilde: WidthMode,
    pub math_symbol: WidthMode,
    pub question_exclamation: WidthMode,
}

impl Default for CharacterWidthGroups {
    fn default() -> Self {
        Self {
            alphabet: WidthMode::Half,
            number: WidthMode::Half,
            bracket: WidthMode::Full,
            comma_period: WidthMode::Full,
            middle_dot_corner_bracket: WidthMode::Full,
            quote: WidthMode::Full,
            colon_semicolon: WidthMode::Full,
            hash_group: WidthMode::Half,
            tilde: WidthMode::Full,
            math_symbol: WidthMode::Full,
            question_exclamation: WidthMode::Full,
        }
    }
}

fn group_mode_from_legacy(
    symbol_fullwidth: &HashMap<String, bool>,
    keys: &[&str],
    fallback: WidthMode,
) -> WidthMode {
    let mut full = 0;
    let mut half = 0;

    for key in keys {
        if let Some(value) = symbol_fullwidth.get(*key) {
            if *value {
                full += 1;
            } else {
                half += 1;
            }
        }
    }

    if full == 0 && half == 0 {
        fallback
    } else if full >= half {
        WidthMode::Full
    } else {
        WidthMode::Half
    }
}

fn legacy_groups_from_symbol_fullwidth(
    symbol_fullwidth: &HashMap<String, bool>,
) -> CharacterWidthGroups {
    let defaults = CharacterWidthGroups::default();
    CharacterWidthGroups {
        alphabet: defaults.alphabet,
        number: group_mode_from_legacy(
            symbol_fullwidth,
            &["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"],
            defaults.number,
        ),
        bracket: group_mode_from_legacy(
            symbol_fullwidth,
            &["(", ")", "{", "}", "[", "]"],
            defaults.bracket,
        ),
        comma_period: group_mode_from_legacy(symbol_fullwidth, &[",", "."], defaults.comma_period),
        middle_dot_corner_bracket: group_mode_from_legacy(
            symbol_fullwidth,
            &["/", "[", "]"],
            defaults.middle_dot_corner_bracket,
        ),
        quote: group_mode_from_legacy(symbol_fullwidth, &["\"", "'"], defaults.quote),
        colon_semicolon: group_mode_from_legacy(
            symbol_fullwidth,
            &[":", ";"],
            defaults.colon_semicolon,
        ),
        hash_group: group_mode_from_legacy(
            symbol_fullwidth,
            &["#", "%", "&", "@", "$", "^", "_", "|", "`", "\\"],
            defaults.hash_group,
        ),
        tilde: group_mode_from_legacy(symbol_fullwidth, &["~"], defaults.tilde),
        math_symbol: group_mode_from_legacy(
            symbol_fullwidth,
            &["<", ">", "=", "+", "-", "/", "*"],
            defaults.math_symbol,
        ),
        question_exclamation: group_mode_from_legacy(
            symbol_fullwidth,
            &["?", "!"],
            defaults.question_exclamation,
        ),
    }
}

#[derive(Debug, Default, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ShiftAlphabetBehavior {
    #[default]
    DirectUppercase,
    TemporaryLatin,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
pub struct GeneralConfig {
    #[serde(default)]
    pub jev_conversion: bool,
    #[serde(default)]
    pub punctuation_style: PunctuationStyle,
    #[serde(default)]
    pub symbol_style: SymbolStyle,
    #[serde(default)]
    pub space_input: SpaceInputMode,
    #[serde(default)]
    pub numpad_input: NumpadInputMode,
    #[serde(default)]
    pub punctuation_commit: bool,
    #[serde(default = "default_punctuation_commit_target_enabled")]
    pub punctuation_commit_punctuation: bool,
    #[serde(default = "default_punctuation_commit_target_enabled")]
    pub punctuation_commit_exclamation: bool,
    #[serde(default = "default_punctuation_commit_target_enabled")]
    pub punctuation_commit_question: bool,
    #[serde(default)]
    pub show_candidate_window_after_space: bool,
    #[serde(default = "default_live_conversion_reading_enabled")]
    pub show_live_conversion_reading: bool,
    #[serde(default = "default_live_conversion_reading_vertical_adjustment")]
    pub live_conversion_reading_vertical_adjustment: i32,
    /// Controls normal-conversion correction and the model fallback together.
    #[serde(default = "default_keyboard_typo_correction_enabled")]
    pub experimental_typo_correction: bool,
    /// Suggests and completes mistyped English words / mixed JP+EN spans in Japanese mode.
    #[serde(default = "default_english_fallback_correction_enabled")]
    pub english_fallback_correction: bool,
    /// Strength preset for automatic typo correction before commit.
    #[serde(default, deserialize_with = "deserialize_auto_typo_correction")]
    pub auto_typo_correction: assist_policy::AutoTypoCorrectionStrength,
    #[serde(default)]
    pub predictive_conversion: bool,
    /// Sentence prediction. Keep the persisted legacy key for existing settings.
    #[serde(default = "default_ai_assist_enabled")]
    pub experimental_ai_assist: bool,
    #[serde(default)]
    pub experimental_translation: bool,
    #[serde(default = "default_translation_model")]
    pub translation_model: String,
    /// Fixed direction for input-mode translations: "auto", "en" (to English)
    /// or "ja" (to Japanese). Auto keeps the hiragana-source heuristic.
    #[serde(default = "default_translation_target")]
    pub translation_target: String,
    /// Keep the translation server/model loaded while translation is enabled.
    #[serde(default)]
    pub translation_keep_alive: bool,
    #[serde(default = "default_ai_engine")]
    pub experimental_ai_engine: String,
    #[serde(default = "default_ai_engine_port")]
    pub experimental_ai_engine_port: u16,
    #[serde(default, deserialize_with = "deserialize_auto_commit_live_conversion")]
    pub auto_commit_live_conversion: conversion_policy::AutoCommitLiveConversionMode,
    #[serde(default)]
    pub auto_commit_rewind_on_backspace: bool,
    #[serde(default = "default_theme_color")]
    pub theme_color: String,
    /// Follow the focused field's InputScope when input starts.
    #[serde(default)]
    pub follow_input_scope_mode: bool,
    /// Behavior when pressing Shift + A..Z while in kana mode.
    #[serde(default)]
    pub shift_alphabet_behavior: ShiftAlphabetBehavior,
    #[serde(default = "default_copy_translation_popup")]
    pub copy_translation_popup: bool,
    #[serde(default = "default_selection_popup_auto_dismiss_secs")]
    pub selection_popup_auto_dismiss_secs: u32,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            jev_conversion: false,
            punctuation_style: PunctuationStyle::ToutenKuten,
            symbol_style: SymbolStyle::CornerBracketMiddleDot,
            space_input: SpaceInputMode::AlwaysHalf,
            numpad_input: NumpadInputMode::DirectInput,
            punctuation_commit: false,
            punctuation_commit_punctuation: true,
            punctuation_commit_exclamation: true,
            punctuation_commit_question: true,
            show_candidate_window_after_space: false,
            show_live_conversion_reading: true,
            live_conversion_reading_vertical_adjustment:
                LIVE_CONVERSION_READING_VERTICAL_ADJUSTMENT_DEFAULT,
            experimental_typo_correction: true,
            english_fallback_correction: true,
            auto_typo_correction: assist_policy::AutoTypoCorrectionStrength::Standard,
            predictive_conversion: false,
            experimental_ai_assist: true,
            experimental_translation: false,
            translation_model: default_translation_model(),
            translation_target: default_translation_target(),
            translation_keep_alive: false,
            experimental_ai_engine: default_ai_engine(),
            experimental_ai_engine_port: default_ai_engine_port(),
            auto_commit_live_conversion: conversion_policy::AutoCommitLiveConversionMode::Standard,
            auto_commit_rewind_on_backspace: false,
            theme_color: default_theme_color(),
            follow_input_scope_mode: false,
            shift_alphabet_behavior: ShiftAlphabetBehavior::default(),
            copy_translation_popup: default_copy_translation_popup(),
            selection_popup_auto_dismiss_secs: default_selection_popup_auto_dismiss_secs(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
pub struct RomajiRule {
    pub input: String,
    pub output: String,
    #[serde(default)]
    pub next_input: String,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
struct LegacyCharacterWidthConfig {
    #[serde(default = "default_symbol_fullwidth_map")]
    symbol_fullwidth: HashMap<String, bool>,
}

fn is_legacy_removed_default_row(row: &RomajiRule) -> bool {
    matches!(
        (
            row.input.as_str(),
            row.output.as_str(),
            row.next_input.as_str()
        ),
        ("~", "〜", "") | (".", "。", "") | (",", "、", "") | ("[", "「", "") | ("]", "」", "")
    )
}

fn default_romaji_rows() -> Vec<RomajiRule> {
    include_str!("default_romaji_table.txt")
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                return None;
            }

            let mut parts = trimmed.split('\t');
            let input = parts.next()?.trim();
            let output = parts.next()?.trim();
            if input.is_empty() || output.is_empty() {
                return None;
            }
            let next_input = parts.next().unwrap_or_default().trim();

            Some(RomajiRule {
                input: input.to_string(),
                output: output.to_string(),
                next_input: next_input.to_string(),
            })
        })
        .collect()
}

pub fn get_default_romaji_rows() -> Vec<RomajiRule> {
    default_romaji_rows()
}

pub fn zenzai_cpu_backend_supported() -> bool {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        std::is_x86_feature_detected!("avx")
    }

    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn gpu_layer_setting_preserves_legacy_behavior_and_respects_cpu() {
        let mut legacy = serde_json::to_value(super::AppConfig::default()).unwrap();
        legacy["zenzai"]
            .as_object_mut()
            .unwrap()
            .remove("gpu_layers");
        let mut config: super::AppConfig = serde_json::from_value(legacy).unwrap();
        assert_eq!(config.zenzai.effective_gpu_layers(), 99);
        config.zenzai.gpu_layers = 4;
        let saved = serde_json::to_string(&config).unwrap();
        let mut restored: super::AppConfig = serde_json::from_str(&saved).unwrap();
        assert_eq!(restored.zenzai.effective_gpu_layers(), 4);
        restored.zenzai.gpu_layers = u32::MAX;
        assert_eq!(restored.zenzai.effective_gpu_layers(), 99);
        restored.zenzai.backend = "cpu".into();
        assert_eq!(restored.zenzai.effective_gpu_layers(), 0);
        assert_eq!(restored.zenzai.cpu_runtime_tuning, None);

        restored.zenzai.cpu_runtime_tuning = Some(super::cpu_tuning::CpuRuntimeTuningConfig {
            tuning_version: super::cpu_tuning::CURRENT_TUNING_VERSION,
            decode_threads: 4,
            batch_threads: Some(6),
            typo_decode_threads: Some(4),
            typo_batch_threads: Some(6),
            direct_model_first: true,
            model_id: "nano_v4_5_iq4_emb8".into(),
            topology_signature: "win32_processor_info:16:8:0=8".into(),
        });
        let with_tuning = serde_json::to_string(&restored).unwrap();
        let reparsed: super::AppConfig = serde_json::from_str(&with_tuning).unwrap();
        assert_eq!(
            reparsed.zenzai.cpu_runtime_tuning,
            restored.zenzai.cpu_runtime_tuning
        );
    }

    #[test]
    fn retired_cuda_backend_migrates_to_vulkan_on_read() {
        let mut legacy = serde_json::to_value(super::AppConfig::default()).unwrap();
        legacy["zenzai"]["backend"] = serde_json::json!("cuda");
        let json = serde_json::to_string(&legacy).unwrap();
        let config = super::parse_config(Path::new("settings.json"), &json).unwrap();
        assert_eq!(config.zenzai.backend, "vulkan");
    }

    #[test]
    fn retired_predictive_model_setting_is_ignored_and_not_saved() {
        let mut legacy = serde_json::to_value(super::AppConfig::default()).unwrap();
        legacy["general"]["experimental_predictive_model"] = serde_json::json!("350m_q4km");
        let config: super::AppConfig = serde_json::from_value(legacy).unwrap();
        assert_eq!(config.zenzai.backend, "vulkan");
        assert!(serde_json::to_value(config).unwrap()["general"]
            .get("experimental_predictive_model")
            .is_none());
    }

    #[test]
    fn clipboard_config_defaults_and_round_trips() {
        let default_config = super::AppConfig::default();
        assert_eq!(default_config.clipboard.trigger_key, "ctrl_b");
        assert_eq!(default_config.clipboard.retention_hours, 1);

        let deserialized: super::ClipboardConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(deserialized.trigger_key, "ctrl_b");
        assert_eq!(deserialized.retention_hours, 1);

        let custom: super::ClipboardConfig =
            serde_json::from_str(r#"{"trigger_key":"ctrl_shift_v","retention_hours":24}"#).unwrap();
        assert_eq!(custom.trigger_key, "ctrl_shift_v");
        assert_eq!(custom.retention_hours, 24);

        let json = serde_json::to_string(&default_config).unwrap();
        let restored: super::AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.clipboard, default_config.clipboard);
    }

    #[test]
    fn jev_conversion_is_opt_in_and_round_trips() {
        let mut general: super::GeneralConfig = serde_json::from_str("{}").unwrap();
        assert!(!general.jev_conversion);
        general.jev_conversion = true;
        let saved = serde_json::to_string(&general).unwrap();
        assert!(
            serde_json::from_str::<super::GeneralConfig>(&saved)
                .unwrap()
                .jev_conversion
        );
    }

    #[test]
    fn translation_is_opt_in_and_survives_config_roundtrip() {
        let mut general: super::GeneralConfig = serde_json::from_str("{}").unwrap();
        assert!(!general.experimental_translation);
        assert!(!super::GeneralConfig::default().experimental_translation);
        assert!(!general.translation_keep_alive);
        assert!(!super::GeneralConfig::default().translation_keep_alive);
        assert_eq!(general.translation_target, "auto");
        assert_eq!(super::GeneralConfig::default().translation_target, "auto");
        general.translation_keep_alive = true;
        general.experimental_translation = true;
        general.translation_target = "en".to_string();
        let saved = serde_json::to_string(&general).unwrap();
        assert!(
            serde_json::from_str::<super::GeneralConfig>(&saved)
                .unwrap()
                .experimental_translation
        );
        assert!(
            serde_json::from_str::<super::GeneralConfig>(&saved)
                .unwrap()
                .translation_keep_alive
        );
        assert_eq!(
            serde_json::from_str::<super::GeneralConfig>(&saved)
                .unwrap()
                .translation_target,
            "en"
        );
    }

    #[cfg(windows)]
    use super::ConfigWriteGuard;
    use super::{
        AppConfig, AppConfigCache, ConfigError, ConfigFileStamp, DebugConfig, GeneralConfig,
        LearningConfig, LearningMode, NumpadInputMode, ReconversionKey, ShiftAlphabetBehavior,
        ShortcutConfig, ToggleKeyBehavior, WidthMode, CONFIG_VERSION,
        LIVE_CONVERSION_READING_VERTICAL_ADJUSTMENT_DEFAULT, SETTINGS_FILENAME,
    };
    use std::{
        env,
        ffi::OsString,
        fs, io,
        path::{Path, PathBuf},
        sync::{Mutex, MutexGuard, OnceLock},
    };

    const OLD_SETTINGS_FIXTURE: &str = include_str!("../tests/fixtures/settings-version/old.json");
    const CURRENT_SETTINGS_FIXTURE: &str =
        include_str!("../tests/fixtures/settings-version/current.json");
    const FUTURE_SETTINGS_FIXTURE: &str =
        include_str!("../tests/fixtures/settings-version/future.json");
    const MALFORMED_SETTINGS_FIXTURE: &str =
        include_str!("../tests/fixtures/settings-version/malformed.json");

    fn write_settings_fixture(config_root: &Path, fixture: &str) -> PathBuf {
        fs::create_dir_all(config_root).unwrap();
        let config_path = config_root.join(SETTINGS_FILENAME);
        fs::write(&config_path, fixture).unwrap();
        config_path
    }

    #[test]
    fn learning_config_strength_defaults_to_model_first_for_legacy_json() {
        use super::LearningStrength;
        let legacy: LearningConfig = serde_json::from_str(r#"{"mode":"read_only"}"#).unwrap();
        assert_eq!(legacy.mode, LearningMode::ReadOnly);
        assert_eq!(legacy.strength, LearningStrength::ModelFirst);
        assert_eq!(
            serde_json::to_value(legacy).unwrap()["strength"],
            "model_first"
        );
    }

    #[test]
    fn user_dictionary_pos_defaults_to_proper_noun_for_legacy_json() {
        use super::{UserDictionaryEntry, UserDictionaryPos};
        let legacy: UserDictionaryEntry =
            serde_json::from_str(r#"{"reading":"ぜろ","word":"Zero"}"#).unwrap();
        assert_eq!(legacy.pos, UserDictionaryPos::ProperNoun);
        assert_eq!(serde_json::to_value(legacy).unwrap()["pos"], "proper_noun");
    }

    #[test]
    fn user_dictionary_migrates_from_settings_json_to_user_dictionary_json() {
        use super::USER_DICTIONARY_FILENAME;
        let temp = tempfile::tempdir().unwrap();
        let _env = AppDataGuard::set(temp.path());
        let config = AppConfig::default();
        let mut legacy = serde_json::to_value(config).unwrap();
        legacy["user_dictionary"]["entries"] =
            serde_json::json!([{"reading":"ぜろ","word":"Zero"}]);
        let settings_path = AppConfig::settings_path().unwrap();
        let root = settings_path.parent().unwrap();
        write_settings_fixture(root, &legacy.to_string());

        let migrated = AppConfig::read().unwrap();
        assert_eq!(migrated.user_dictionary.entries.len(), 1);
        assert_eq!(migrated.user_dictionary.entries[0].word, "Zero");
        assert!(root.join(USER_DICTIONARY_FILENAME).is_file());
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&fs::read_to_string(&settings_path).unwrap())
                .unwrap(),
            legacy
        );
        // An explicitly empty file wins over a populated stale settings object.
        AppConfig::write_user_dictionary(&[]).unwrap();
        assert!(AppConfig::read()
            .unwrap()
            .user_dictionary
            .entries
            .is_empty());
        migrated.write().unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&fs::read(settings_path).unwrap()).unwrap();
        assert_eq!(saved["user_dictionary"]["entries"], serde_json::json!([]));
        assert!(AppConfig::read()
            .unwrap()
            .user_dictionary
            .entries
            .is_empty());
    }

    #[test]
    fn user_dictionary_accepts_up_to_10000_entries_and_clamps_beyond() {
        use super::{UserDictionaryEntry, UserDictionaryPos, MAX_USER_DICTIONARY_ENTRIES};
        assert_eq!(MAX_USER_DICTIONARY_ENTRIES, 10_000);
        let temp = tempfile::tempdir().unwrap();
        let _env = AppDataGuard::set(temp.path());
        let entries: Vec<_> = (0..=MAX_USER_DICTIONARY_ENTRIES)
            .map(|index| UserDictionaryEntry {
                reading: format!("じしょ{index}"),
                word: format!("登録{index}"),
                pos: UserDictionaryPos::CommonNoun,
            })
            .collect();
        AppConfig::write_user_dictionary(&entries).unwrap();
        let hydrated = AppConfig::read().unwrap();
        assert_eq!(
            hydrated.user_dictionary.entries,
            entries[..MAX_USER_DICTIONARY_ENTRIES]
        );
        hydrated.write().unwrap();
        let settings: serde_json::Value =
            serde_json::from_slice(&fs::read(AppConfig::settings_path().unwrap()).unwrap())
                .unwrap();
        let baseline = serde_json::to_value(AppConfig::default()).unwrap();
        assert_eq!(
            settings, baseline,
            "dictionary entries belong only in the dedicated file"
        );
    }

    fn env_lock() -> MutexGuard<'static, ()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(())).lock().unwrap()
    }

    struct AppDataGuard {
        _guard: MutexGuard<'static, ()>,
        previous: Option<OsString>,
    }

    impl AppDataGuard {
        fn set(path: &Path) -> Self {
            let guard = env_lock();
            let previous = env::var_os("APPDATA");
            unsafe {
                env::set_var("APPDATA", path);
            }
            Self {
                _guard: guard,
                previous,
            }
        }

        fn unset() -> Self {
            let guard = env_lock();
            let previous = env::var_os("APPDATA");
            unsafe {
                env::remove_var("APPDATA");
            }
            Self {
                _guard: guard,
                previous,
            }
        }
    }

    impl Drop for AppDataGuard {
        fn drop(&mut self) {
            unsafe {
                match &self.previous {
                    Some(value) => env::set_var("APPDATA", value),
                    None => env::remove_var("APPDATA"),
                }
            }
        }
    }

    #[test]
    fn appearance_legacy_defaults_and_palette_roundtrip() {
        use crate::{AppearanceConfig, ColorTheme};
        let mut legacy = serde_json::to_value(AppConfig::default()).unwrap();
        legacy.as_object_mut().unwrap().remove("appearance");
        let config: AppConfig = serde_json::from_value(legacy).unwrap();
        assert_eq!(config.appearance, AppearanceConfig::default());
        let partial: AppearanceConfig = serde_json::from_str(r#"{"ime_theme":"forest"}"#).unwrap();
        assert_eq!(partial.frontend_theme, ColorTheme::DarkBlue);
        assert_eq!(partial.ime_theme, ColorTheme::Forest);
        let palettes: serde_json::Value =
            serde_json::from_str(include_str!("../themes.json")).unwrap();
        assert_eq!(palettes.as_array().unwrap().len(), 6);
        for palette in palettes.as_array().unwrap() {
            let theme: ColorTheme = serde_json::from_value(palette["id"].clone()).unwrap();
            let appearance = AppearanceConfig {
                frontend_theme: theme,
                ime_theme: ColorTheme::Paper,
            };
            let saved = serde_json::to_string(&appearance).unwrap();
            assert_eq!(
                serde_json::from_str::<AppearanceConfig>(&saved).unwrap(),
                appearance
            );
        }
    }

    #[test]
    fn candidate_window_delay_defaults_to_off() {
        let default_config = GeneralConfig::default();
        assert!(!default_config.show_candidate_window_after_space);

        let deserialized: GeneralConfig = serde_json::from_str("{}").unwrap();
        assert!(!deserialized.show_candidate_window_after_space);
    }

    #[test]
    fn live_conversion_reading_defaults_to_on() {
        let default_config = GeneralConfig::default();
        assert!(default_config.show_live_conversion_reading);

        let deserialized: GeneralConfig = serde_json::from_str("{}").unwrap();
        assert!(deserialized.show_live_conversion_reading);
    }

    #[test]
    fn live_conversion_reading_vertical_adjustment_defaults_to_slightly_higher_position() {
        let default_config = GeneralConfig::default();
        assert_eq!(
            default_config.live_conversion_reading_vertical_adjustment,
            LIVE_CONVERSION_READING_VERTICAL_ADJUSTMENT_DEFAULT
        );

        let deserialized: GeneralConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(
            deserialized.live_conversion_reading_vertical_adjustment,
            LIVE_CONVERSION_READING_VERTICAL_ADJUSTMENT_DEFAULT
        );
    }

    #[test]
    fn experimental_typo_correction_defaults_to_on_and_preserves_explicit_off() {
        let default_config = GeneralConfig::default();
        assert!(default_config.experimental_typo_correction);

        let deserialized: GeneralConfig = serde_json::from_str("{}").unwrap();
        assert!(deserialized.experimental_typo_correction);

        let disabled: GeneralConfig =
            serde_json::from_str(r#"{"experimental_typo_correction":false}"#).unwrap();
        assert!(!disabled.experimental_typo_correction);

        let enabled: GeneralConfig =
            serde_json::from_str(r#"{"experimental_typo_correction":true}"#).unwrap();
        assert!(enabled.experimental_typo_correction);
    }

    #[test]
    fn auto_typo_correction_defaults_to_standard_and_migrates_legacy_bool() {
        use crate::assist_policy::AutoTypoCorrectionStrength;

        let default_config = GeneralConfig::default();
        assert_eq!(
            default_config.auto_typo_correction,
            AutoTypoCorrectionStrength::Standard
        );

        let deserialized: GeneralConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(
            deserialized.auto_typo_correction,
            AutoTypoCorrectionStrength::Standard
        );

        let legacy_disabled: GeneralConfig =
            serde_json::from_str(r#"{"auto_typo_correction":false}"#).unwrap();
        assert_eq!(
            legacy_disabled.auto_typo_correction,
            AutoTypoCorrectionStrength::Off
        );

        let legacy_enabled: GeneralConfig =
            serde_json::from_str(r#"{"auto_typo_correction":true}"#).unwrap();
        assert_eq!(
            legacy_enabled.auto_typo_correction,
            AutoTypoCorrectionStrength::Standard
        );

        for (raw, expected) in [
            (
                r#"{"auto_typo_correction":"off"}"#,
                AutoTypoCorrectionStrength::Off,
            ),
            (
                r#"{"auto_typo_correction":"conservative"}"#,
                AutoTypoCorrectionStrength::Conservative,
            ),
            (
                r#"{"auto_typo_correction":"standard"}"#,
                AutoTypoCorrectionStrength::Standard,
            ),
            (
                r#"{"auto_typo_correction":"aggressive"}"#,
                AutoTypoCorrectionStrength::Aggressive,
            ),
        ] {
            let parsed: GeneralConfig = serde_json::from_str(raw).unwrap();
            assert_eq!(parsed.auto_typo_correction, expected);
        }
    }

    #[test]
    fn auto_commit_live_conversion_defaults_to_standard_and_migrates_legacy_bool() {
        use crate::conversion_policy::AutoCommitLiveConversionMode;

        let default_config = GeneralConfig::default();
        assert_eq!(
            default_config.auto_commit_live_conversion,
            AutoCommitLiveConversionMode::Standard
        );

        let deserialized: GeneralConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(
            deserialized.auto_commit_live_conversion,
            AutoCommitLiveConversionMode::Standard
        );

        let legacy_disabled: GeneralConfig =
            serde_json::from_str(r#"{"auto_commit_live_conversion":false}"#).unwrap();
        assert_eq!(
            legacy_disabled.auto_commit_live_conversion,
            AutoCommitLiveConversionMode::Off
        );

        let legacy_enabled: GeneralConfig =
            serde_json::from_str(r#"{"auto_commit_live_conversion":true}"#).unwrap();
        assert_eq!(
            legacy_enabled.auto_commit_live_conversion,
            AutoCommitLiveConversionMode::Standard
        );

        for (raw, expected) in [
            (
                r#"{"auto_commit_live_conversion":"off"}"#,
                AutoCommitLiveConversionMode::Off,
            ),
            (
                r#"{"auto_commit_live_conversion":"standard"}"#,
                AutoCommitLiveConversionMode::Standard,
            ),
            (
                r#"{"auto_commit_live_conversion":"fast"}"#,
                AutoCommitLiveConversionMode::Fast,
            ),
        ] {
            let parsed: GeneralConfig = serde_json::from_str(raw).unwrap();
            assert_eq!(parsed.auto_commit_live_conversion, expected);
        }
    }

    #[test]
    fn follow_input_scope_mode_defaults_to_off() {
        let default_config = GeneralConfig::default();
        assert!(!default_config.follow_input_scope_mode);

        let deserialized: GeneralConfig = serde_json::from_str("{}").unwrap();
        assert!(!deserialized.follow_input_scope_mode);

        let enabled: GeneralConfig =
            serde_json::from_str(r#"{"follow_input_scope_mode":true}"#).unwrap();
        assert!(enabled.follow_input_scope_mode);
    }

    #[test]
    fn shift_alphabet_behavior_defaults_to_direct_uppercase() {
        let default_config = GeneralConfig::default();
        assert_eq!(
            default_config.shift_alphabet_behavior,
            ShiftAlphabetBehavior::DirectUppercase
        );

        let deserialized: GeneralConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(
            deserialized.shift_alphabet_behavior,
            ShiftAlphabetBehavior::DirectUppercase
        );

        let temporary_latin: GeneralConfig =
            serde_json::from_str(r#"{"shift_alphabet_behavior":"temporary_latin"}"#).unwrap();
        assert_eq!(
            temporary_latin.shift_alphabet_behavior,
            ShiftAlphabetBehavior::TemporaryLatin
        );

        let direct_uppercase: GeneralConfig =
            serde_json::from_str(r#"{"shift_alphabet_behavior":"direct_uppercase"}"#).unwrap();
        assert_eq!(
            direct_uppercase.shift_alphabet_behavior,
            ShiftAlphabetBehavior::DirectUppercase
        );
    }

    #[test]
    fn settings_without_follow_input_scope_mode_still_load() {
        let legacy = r#"{
            "jev_conversion": true,
            "punctuation_style": "touten_kuten",
            "space_input": "always_half",
            "experimental_ai_assist": true
        }"#;
        let general: GeneralConfig = serde_json::from_str(legacy).unwrap();
        assert!(general.jev_conversion);
        assert!(!general.follow_input_scope_mode);
    }

    #[test]
    fn predictive_conversion_defaults_to_off() {
        let default_config = GeneralConfig::default();
        assert!(!default_config.predictive_conversion);

        let deserialized: GeneralConfig = serde_json::from_str("{}").unwrap();
        assert!(!deserialized.predictive_conversion);

        let enabled: GeneralConfig =
            serde_json::from_str(r#"{"predictive_conversion":true}"#).unwrap();
        assert!(enabled.predictive_conversion);
    }

    #[test]
    fn punctuation_commit_defaults_to_off() {
        let default_config = GeneralConfig::default();
        assert!(!default_config.punctuation_commit);
        assert!(default_config.punctuation_commit_punctuation);
        assert!(default_config.punctuation_commit_exclamation);
        assert!(default_config.punctuation_commit_question);

        let deserialized: GeneralConfig = serde_json::from_str("{}").unwrap();
        assert!(!deserialized.punctuation_commit);
        assert!(deserialized.punctuation_commit_punctuation);
        assert!(deserialized.punctuation_commit_exclamation);
        assert!(deserialized.punctuation_commit_question);
    }

    #[test]
    fn copy_selection_popup_defaults_and_roundtrip() {
        let default_config = GeneralConfig::default();
        assert!(default_config.copy_translation_popup);
        assert_eq!(default_config.selection_popup_auto_dismiss_secs, 4);

        let deserialized: GeneralConfig = serde_json::from_str("{}").unwrap();
        assert!(deserialized.copy_translation_popup);
        assert_eq!(deserialized.selection_popup_auto_dismiss_secs, 4);

        let custom: GeneralConfig = serde_json::from_str(
            r#"{"copy_translation_popup":false,"selection_popup_auto_dismiss_secs":8}"#,
        )
        .unwrap();
        assert!(!custom.copy_translation_popup);
        assert_eq!(custom.selection_popup_auto_dismiss_secs, 8);
    }

    #[test]
    fn debug_server_log_defaults_to_off() {
        let default_config = DebugConfig::default();
        assert!(!default_config.server_log_enabled);
        assert_eq!(default_config.server_log_level, "warn");
        assert!(default_config.server_crash_trace_enabled);

        let deserialized: DebugConfig = serde_json::from_str("{}").unwrap();
        assert!(!deserialized.server_log_enabled);
        assert_eq!(deserialized.server_log_level, "warn");
        assert!(deserialized.server_crash_trace_enabled);
    }

    #[test]
    fn shortcut_toggles_default_to_expected_values() {
        let default_config = ShortcutConfig::default();
        assert!(default_config.ctrl_space_toggle);
        assert!(default_config.alt_backquote_toggle);
        assert!(!default_config.eisu_toggle);
        assert_eq!(
            default_config.toggle_key_behavior,
            ToggleKeyBehavior::LatinMode
        );
        assert!(!default_config.initial_ime_open);
        assert_eq!(default_config.reconversion_key, ReconversionKey::WinSlash);

        let deserialized: ShortcutConfig = serde_json::from_str("{}").unwrap();
        assert!(deserialized.ctrl_space_toggle);
        assert!(deserialized.alt_backquote_toggle);
        assert!(!deserialized.eisu_toggle);
        assert_eq!(
            deserialized.toggle_key_behavior,
            ToggleKeyBehavior::LatinMode
        );
        assert!(!deserialized.initial_ime_open);
        assert_eq!(deserialized.reconversion_key, ReconversionKey::WinSlash);
    }

    #[test]
    fn reconversion_key_serializes_as_a_preset() {
        let config = ShortcutConfig {
            reconversion_key: ReconversionKey::WinSlash,
            ..ShortcutConfig::default()
        };

        let serialized = serde_json::to_value(config).unwrap();
        assert_eq!(serialized["reconversion_key"], "win_slash");

        let deserialized: ShortcutConfig = serde_json::from_value(serde_json::json!({
            "reconversion_key": "shift_convert"
        }))
        .unwrap();
        assert_eq!(deserialized.reconversion_key, ReconversionKey::ShiftConvert);
    }

    #[test]
    fn learning_defaults_to_enabled() {
        let default_config = LearningConfig::default();
        assert_eq!(default_config.mode, LearningMode::Enabled);

        let deserialized: LearningConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(deserialized.mode, LearningMode::Enabled);

        let app_config: AppConfig = serde_json::from_str(
            r#"{
                "version": "0.1.2",
                "zenzai": { "enable": false, "profile": "", "backend": "cpu" }
            }"#,
        )
        .unwrap();
        assert_eq!(app_config.learning.mode, LearningMode::Enabled);
    }

    #[test]
    fn new_creates_default_settings_when_file_is_missing() {
        let temp = tempfile::tempdir().unwrap();
        let _appdata = AppDataGuard::set(temp.path());

        let result = AppConfig::new_with_recovery().unwrap();
        let config_path = temp.path().join("Azookey").join(SETTINGS_FILENAME);

        assert!(result.recovery.is_none());
        assert_eq!(result.config.version, CONFIG_VERSION);
        assert!(config_path.exists());

        let saved: AppConfig = serde_json::from_str(&fs::read_to_string(config_path).unwrap())
            .expect("saved default config should be valid JSON");
        assert_eq!(saved.version, CONFIG_VERSION);
    }

    #[test]
    fn corrupted_settings_are_backed_up_and_default_settings_are_written() {
        let temp = tempfile::tempdir().unwrap();
        let _appdata = AppDataGuard::set(temp.path());
        let config_root = temp.path().join("Azookey");
        fs::create_dir_all(&config_root).unwrap();
        let config_path = config_root.join(SETTINGS_FILENAME);
        fs::write(&config_path, "{not valid json").unwrap();

        let result = AppConfig::new_with_recovery().unwrap();
        let recovery = result
            .recovery
            .expect("broken settings should produce recovery metadata");

        assert_eq!(recovery.original_path, config_path);
        assert!(recovery.backup_path.exists());
        assert!(recovery
            .backup_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("settings.json.broken-"));
        assert_eq!(
            fs::read_to_string(recovery.backup_path).unwrap(),
            "{not valid json"
        );

        let saved: AppConfig = serde_json::from_str(&fs::read_to_string(config_path).unwrap())
            .expect("recreated settings should be valid JSON");
        assert_eq!(saved.version, CONFIG_VERSION);
    }

    #[test]
    fn read_migrates_valid_legacy_config() {
        let temp = tempfile::tempdir().unwrap();
        let _appdata = AppDataGuard::set(temp.path());
        let config_root = temp.path().join("Azookey");
        fs::create_dir_all(&config_root).unwrap();
        let config_path = config_root.join(SETTINGS_FILENAME);
        let mut legacy = AppConfig {
            version: "0.1.1".to_string(),
            ..AppConfig::default()
        };
        legacy.general.numpad_input = NumpadInputMode::AlwaysHalf;
        fs::write(&config_path, serde_json::to_string_pretty(&legacy).unwrap()).unwrap();

        let migrated = AppConfig::read().unwrap();

        assert_eq!(migrated.version, CONFIG_VERSION);
        assert_eq!(migrated.general.numpad_input, NumpadInputMode::DirectInput);
    }

    #[test]
    fn old_version_fixture_keeps_legacy_migration_and_rewrites_current_version() {
        let temp = tempfile::tempdir().unwrap();
        let _appdata = AppDataGuard::set(temp.path());
        let config_root = temp.path().join("Azookey");
        let config_path = write_settings_fixture(&config_root, OLD_SETTINGS_FIXTURE);

        let result = AppConfig::new_with_recovery().unwrap();

        assert_eq!(result.config.version, CONFIG_VERSION);
        assert_eq!(
            result.config.general.numpad_input,
            NumpadInputMode::DirectInput
        );
        let saved: AppConfig = serde_json::from_str(&fs::read_to_string(config_path).unwrap())
            .expect("migrated settings should be valid JSON");
        assert_eq!(saved.version, CONFIG_VERSION);
        assert_eq!(saved.general.numpad_input, NumpadInputMode::DirectInput);
    }

    #[test]
    fn previous_release_fixture_updates_schema_without_reapplying_legacy_migrations() {
        let temp = tempfile::tempdir().unwrap();
        let _appdata = AppDataGuard::set(temp.path());
        let config_root = temp.path().join("Azookey");
        let config_path = write_settings_fixture(&config_root, CURRENT_SETTINGS_FIXTURE);

        let result = AppConfig::new_with_recovery().unwrap();

        assert_eq!(CONFIG_VERSION, "0.1.3");
        assert_eq!(result.config.version, CONFIG_VERSION);
        assert!(result.config.zenzai.enable);
        assert_eq!(result.config.zenzai.profile, "current-version-profile");
        assert_eq!(
            result.config.general.numpad_input,
            NumpadInputMode::AlwaysHalf
        );
        assert_eq!(result.config.character_width.groups.number, WidthMode::Full);
        assert!(result
            .config
            .romaji_table
            .rows
            .iter()
            .any(|row| row.input == "~" && row.output == "〜"));
        assert_eq!(
            result.config.shortcuts.reconversion_key,
            ReconversionKey::WinSlash
        );

        let saved_str = fs::read_to_string(config_path).unwrap();
        let saved: AppConfig =
            serde_json::from_str(&saved_str).expect("schema-updated settings should be valid JSON");
        assert_eq!(saved.version, CONFIG_VERSION);
        assert_eq!(saved.general.numpad_input, NumpadInputMode::AlwaysHalf);
        assert_eq!(saved.character_width.groups.number, WidthMode::Full);
        assert!(saved
            .romaji_table
            .rows
            .iter()
            .any(|row| row.input == "~" && row.output == "〜"));
        let saved_json: serde_json::Value = serde_json::from_str(&saved_str).unwrap();
        assert_eq!(saved_json["shortcuts"]["reconversion_key"], "win_slash");
    }

    #[test]
    fn future_version_fixture_is_rejected_without_modifying_the_file() {
        let temp = tempfile::tempdir().unwrap();
        let _appdata = AppDataGuard::set(temp.path());
        let config_root = temp.path().join("Azookey");
        let config_path = write_settings_fixture(&config_root, FUTURE_SETTINGS_FIXTURE);
        let original = fs::read(&config_path).unwrap();

        let error = AppConfig::new_with_recovery()
            .expect_err("future-version settings must not be loaded or rewritten");

        assert!(error.to_string().contains("newer than supported"));
        assert_eq!(fs::read(&config_path).unwrap(), original);
        assert_eq!(fs::read_dir(&config_root).unwrap().count(), 1);

        let write_error = AppConfig::default()
            .write()
            .expect_err("direct writes must not overwrite future-version settings");
        assert!(write_error.to_string().contains("newer than supported"));
        assert_eq!(fs::read(config_path).unwrap(), original);
    }

    #[test]
    fn malformed_version_fixture_is_backed_up_before_defaults_are_written() {
        let temp = tempfile::tempdir().unwrap();
        let _appdata = AppDataGuard::set(temp.path());
        let config_root = temp.path().join("Azookey");
        let config_path = write_settings_fixture(&config_root, MALFORMED_SETTINGS_FIXTURE);
        let original = fs::read(&config_path).unwrap();

        let result = AppConfig::new_with_recovery().unwrap();
        let recovery = result
            .recovery
            .expect("malformed settings versions should use corrupted-config recovery");

        assert_eq!(fs::read(recovery.backup_path).unwrap(), original);
        let saved: AppConfig = serde_json::from_str(&fs::read_to_string(config_path).unwrap())
            .expect("recreated settings should be valid JSON");
        assert_eq!(saved.version, CONFIG_VERSION);
    }

    #[test]
    fn new_with_recovery_repairs_mojibake_default_romaji_table() {
        let temp = tempfile::tempdir().unwrap();
        let _appdata = AppDataGuard::set(temp.path());
        let config_root = temp.path().join("Azookey");
        fs::create_dir_all(&config_root).unwrap();
        let config_path = config_root.join(SETTINGS_FILENAME);
        let mut config = AppConfig::default();
        for row in &mut config.romaji_table.rows {
            row.output = "繝ｼ".to_string();
        }
        fs::write(&config_path, serde_json::to_string_pretty(&config).unwrap()).unwrap();

        let result = AppConfig::new_with_recovery().unwrap();

        assert_eq!(
            result
                .config
                .romaji_table
                .rows
                .iter()
                .find(|row| row.input == "-")
                .unwrap()
                .output,
            "ー"
        );
        assert_eq!(
            result
                .config
                .romaji_table
                .rows
                .iter()
                .find(|row| row.input == "a")
                .unwrap()
                .output,
            "あ"
        );

        let saved: AppConfig = serde_json::from_str(&fs::read_to_string(config_path).unwrap())
            .expect("rewritten settings should be valid JSON");
        assert_eq!(
            saved
                .romaji_table
                .rows
                .iter()
                .find(|row| row.input == "a")
                .unwrap()
                .output,
            "あ"
        );
    }

    #[test]
    fn read_keeps_custom_romaji_table_output() {
        let temp = tempfile::tempdir().unwrap();
        let _appdata = AppDataGuard::set(temp.path());
        let config_root = temp.path().join("Azookey");
        fs::create_dir_all(&config_root).unwrap();
        let config_path = config_root.join(SETTINGS_FILENAME);
        let mut config = AppConfig::default();
        config.romaji_table.rows[0].output = "custom".to_string();
        fs::write(&config_path, serde_json::to_string_pretty(&config).unwrap()).unwrap();

        let loaded = AppConfig::read().unwrap();

        assert_eq!(loaded.romaji_table.rows[0].output, "custom");
    }

    #[test]
    fn new_with_recovery_keeps_loaded_config_when_rewrite_fails() {
        let temp = tempfile::tempdir().unwrap();
        let config_root = temp.path().join("Azookey");
        fs::create_dir_all(&config_root).unwrap();
        let config_path = config_root.join(SETTINGS_FILENAME);
        let mut config = AppConfig::default();
        config.zenzai.enable = true;
        fs::write(&config_path, serde_json::to_string_pretty(&config).unwrap()).unwrap();

        let result = AppConfig::new_with_recovery_from_root(&config_root, |_| {
            Err(ConfigError::WriteTemp {
                path: config_root.join("settings.json.tmp-test"),
                source: io::Error::new(io::ErrorKind::PermissionDenied, "test write failure"),
            })
        })
        .unwrap();

        assert!(result.config.zenzai.enable);
        assert!(result.recovery.is_none());
        assert!(matches!(
            result.rewrite_error,
            Some(ConfigError::WriteTemp { .. })
        ));
    }

    #[test]
    fn write_persists_valid_json_without_temp_file_leftover() {
        let temp = tempfile::tempdir().unwrap();
        let _appdata = AppDataGuard::set(temp.path());
        let mut config = AppConfig::default();
        config.zenzai.enable = true;

        config.write().unwrap();

        let config_root = temp.path().join("Azookey");
        let saved: AppConfig =
            serde_json::from_str(&fs::read_to_string(config_root.join(SETTINGS_FILENAME)).unwrap())
                .expect("written settings should be valid JSON");
        assert!(saved.zenzai.enable);
        let temp_files = fs::read_dir(config_root)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("settings.json.tmp-")
            })
            .count();
        assert_eq!(temp_files, 0);
    }

    #[cfg(windows)]
    #[test]
    fn write_reenters_the_cross_process_config_guard() {
        let temp = tempfile::tempdir().unwrap();
        let _appdata = AppDataGuard::set(temp.path());
        let _transaction_guard = ConfigWriteGuard::acquire().unwrap();

        AppConfig::default().write().unwrap();

        assert!(temp.path().join("Azookey").join(SETTINGS_FILENAME).exists());
    }

    #[test]
    fn missing_appdata_returns_config_error() {
        let _appdata = AppDataGuard::unset();

        let error = AppConfig::read().expect_err("APPDATA absence should not panic");

        assert!(matches!(error, ConfigError::MissingAppData));
    }

    #[test]
    fn config_cache_skips_reread_until_file_stamp_changes() {
        let temp = tempfile::tempdir().unwrap();
        let _appdata = AppDataGuard::set(temp.path());
        let mut initial = AppConfig::default();
        initial.zenzai.enable = true;
        initial.zenzai.profile = "profAAA".to_string();
        initial.write().unwrap();

        let mut cache = AppConfigCache::new();
        let first = cache.read().unwrap();
        assert!(first.zenzai.enable);
        assert_eq!(first.zenzai.profile, "profAAA");

        let config_path = temp.path().join("Azookey").join(SETTINGS_FILENAME);
        let original_modified = fs::metadata(&config_path).unwrap().modified().unwrap();
        let original_bytes = fs::read_to_string(&config_path).unwrap();
        let original_stamp = ConfigFileStamp::for_path(&config_path).unwrap();
        let modified_same_len = original_bytes.replacen("profAAA", "profBBB", 1);
        assert_eq!(modified_same_len.len(), original_bytes.len());

        // Overwrite with identical byte length and restore original mtime:
        // stamp matches, so cache hit must return the previous value without re-reading disk.
        fs::write(&config_path, modified_same_len.as_bytes()).unwrap();
        fs::File::options()
            .write(true)
            .open(&config_path)
            .unwrap()
            .set_modified(original_modified)
            .unwrap();
        assert_eq!(
            ConfigFileStamp::for_path(&config_path).unwrap(),
            original_stamp
        );
        assert_eq!(cache.read().unwrap().zenzai.profile, "profAAA");

        let mut updated = AppConfig::default();
        updated.zenzai.enable = false;
        updated.zenzai.profile = "profCCCC".to_string();
        updated.write().unwrap();

        let reread = cache.read().unwrap();
        assert!(!reread.zenzai.enable);
        assert_eq!(reread.zenzai.profile, "profCCCC");
        assert!(!AppConfig::read_cached().unwrap().zenzai.enable);
    }
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
pub struct RomajiTableConfig {
    #[serde(default = "default_romaji_rows")]
    pub rows: Vec<RomajiRule>,
}

impl Default for RomajiTableConfig {
    fn default() -> Self {
        Self {
            rows: default_romaji_rows(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
pub struct ZenzaiConfig {
    pub enable: bool,
    pub profile: String,
    pub backend: String,
    #[serde(default = "default_gpu_layers")]
    pub gpu_layers: u32,
    #[serde(default = "runtime_assets::default_model")]
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_runtime_tuning: Option<cpu_tuning::CpuRuntimeTuningConfig>,
}

fn default_gpu_layers() -> u32 {
    99
}

impl ZenzaiConfig {
    pub fn effective_gpu_layers(&self) -> u32 {
        if self.backend == "cpu" {
            0
        } else {
            self.gpu_layers.min(99)
        }
    }
}

#[derive(Debug, Default, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReconversionKey {
    Convert,
    ShiftConvert,
    Space,
    #[default]
    WinSlash,
    Disabled,
}

#[derive(Debug, Default, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ToggleKeyBehavior {
    #[default]
    LatinMode,
    ImeOff,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
pub struct ShortcutConfig {
    #[serde(default = "default_shortcut_enabled")]
    pub ctrl_space_toggle: bool,
    #[serde(default = "default_shortcut_enabled")]
    pub alt_backquote_toggle: bool,
    #[serde(default)]
    pub eisu_toggle: bool,
    #[serde(default)]
    pub toggle_key_behavior: ToggleKeyBehavior,
    #[serde(default)]
    pub initial_ime_open: bool,
    #[serde(default)]
    pub reconversion_key: ReconversionKey,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
pub struct ClipboardConfig {
    #[serde(default = "default_clipboard_trigger_key")]
    pub trigger_key: String,
    #[serde(default = "default_clipboard_retention_hours")]
    pub retention_hours: u32,
}

fn default_clipboard_trigger_key() -> String {
    "ctrl_b".to_string()
}

fn default_clipboard_retention_hours() -> u32 {
    1
}

impl Default for ClipboardConfig {
    fn default() -> Self {
        Self {
            trigger_key: default_clipboard_trigger_key(),
            retention_hours: default_clipboard_retention_hours(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
pub struct DebugConfig {
    #[serde(default)]
    pub server_log_enabled: bool,
    #[serde(default = "default_server_log_level")]
    pub server_log_level: String,
    #[serde(default = "default_server_crash_trace_enabled")]
    pub server_crash_trace_enabled: bool,
}

impl Default for DebugConfig {
    fn default() -> Self {
        Self {
            server_log_enabled: false,
            server_log_level: default_server_log_level(),
            server_crash_trace_enabled: default_server_crash_trace_enabled(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
pub struct CharacterWidthConfig {
    #[serde(default = "default_symbol_fullwidth_map")]
    pub symbol_fullwidth: HashMap<String, bool>,
    #[serde(default)]
    pub groups: CharacterWidthGroups,
}

pub use conversion_policy::MAX_USER_DICTIONARY_ENTRIES;
pub const USER_DICTIONARY_FILENAME: &str = "user-dictionary.json";

#[derive(Debug, Default, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UserDictionaryPos {
    #[default]
    ProperNoun,
    CommonNoun,
    PersonalName,
    FamilyName,
    GivenName,
    Organization,
    PlaceName,
    SahenNoun,
    Shortcut,
    Symbol,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
pub struct UserDictionaryEntry {
    pub reading: String,
    pub word: String,
    #[serde(default)]
    pub pos: UserDictionaryPos,
}

#[derive(Debug, Deserialize, Serialize, Clone, Default, PartialEq, Eq)]
pub struct UserDictionaryConfig {
    #[serde(default)]
    pub entries: Vec<UserDictionaryEntry>,
}

#[derive(Debug, Default, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LearningStrength {
    #[default]
    ModelFirst,
    Balanced,
    Strong,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
pub struct LearningConfig {
    #[serde(default)]
    pub mode: LearningMode,
    #[serde(default)]
    pub strength: LearningStrength,
}

impl Default for LearningConfig {
    fn default() -> Self {
        Self {
            mode: LearningMode::Enabled,
            strength: LearningStrength::ModelFirst,
        }
    }
}

impl Default for CharacterWidthConfig {
    fn default() -> Self {
        Self {
            symbol_fullwidth: default_symbol_fullwidth_map(),
            groups: CharacterWidthGroups::default(),
        }
    }
}

fn default_shortcut_enabled() -> bool {
    true
}

fn default_server_log_level() -> String {
    "warn".to_string()
}

fn default_server_crash_trace_enabled() -> bool {
    true
}

fn default_punctuation_commit_target_enabled() -> bool {
    true
}

fn default_keyboard_typo_correction_enabled() -> bool {
    true
}

fn default_english_fallback_correction_enabled() -> bool {
    true
}

fn deserialize_auto_typo_correction<'de, D>(
    deserializer: D,
) -> Result<assist_policy::AutoTypoCorrectionStrength, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Value {
        Bool(bool),
        Str(String),
    }

    match Option::<Value>::deserialize(deserializer)? {
        Some(Value::Bool(false)) => Ok(assist_policy::AutoTypoCorrectionStrength::Off),
        Some(Value::Bool(true)) | None => Ok(assist_policy::AutoTypoCorrectionStrength::Standard),
        Some(Value::Str(s)) => Ok(assist_policy::AutoTypoCorrectionStrength::from_str_lossy(
            &s,
        )),
    }
}

fn deserialize_auto_commit_live_conversion<'de, D>(
    deserializer: D,
) -> Result<conversion_policy::AutoCommitLiveConversionMode, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Value {
        Bool(bool),
        Str(String),
    }

    match Option::<Value>::deserialize(deserializer)? {
        Some(Value::Bool(false)) => Ok(conversion_policy::AutoCommitLiveConversionMode::Off),
        Some(Value::Bool(true)) | None => {
            Ok(conversion_policy::AutoCommitLiveConversionMode::Standard)
        }
        Some(Value::Str(s)) => {
            Ok(conversion_policy::AutoCommitLiveConversionMode::from_str_lossy(&s))
        }
    }
}

fn default_ai_assist_enabled() -> bool {
    true
}

fn default_ai_engine() -> String {
    "embedded".to_string()
}

fn default_translation_model() -> String {
    "0.8b".to_string()
}

fn default_translation_target() -> String {
    "auto".to_string()
}

fn default_ai_engine_port() -> u16 {
    18090
}
fn default_theme_color() -> String {
    "blue".to_string()
}

fn default_live_conversion_reading_enabled() -> bool {
    true
}

fn default_live_conversion_reading_vertical_adjustment() -> i32 {
    LIVE_CONVERSION_READING_VERTICAL_ADJUSTMENT_DEFAULT
}

impl Default for ShortcutConfig {
    fn default() -> Self {
        Self {
            ctrl_space_toggle: true,
            alt_backquote_toggle: true,
            eisu_toggle: false,
            toggle_key_behavior: ToggleKeyBehavior::default(),
            initial_ime_open: false,
            reconversion_key: ReconversionKey::default(),
        }
    }
}

#[derive(Debug, Default, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ColorTheme {
    #[default]
    DarkBlue,
    Graphite,
    Forest,
    Plum,
    Sakura,
    Paper,
}

#[derive(Debug, Default, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct AppearanceConfig {
    pub frontend_theme: ColorTheme,
    pub ime_theme: ColorTheme,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
pub struct AppConfig {
    pub version: String,
    #[serde(default)]
    pub appearance: AppearanceConfig,
    #[serde(default)]
    pub debug: DebugConfig,
    pub zenzai: ZenzaiConfig,
    #[serde(default)]
    pub shortcuts: ShortcutConfig,
    #[serde(default)]
    pub general: GeneralConfig,
    #[serde(default)]
    pub romaji_table: RomajiTableConfig,
    #[serde(default)]
    pub character_width: CharacterWidthConfig,
    #[serde(default)]
    pub user_dictionary: UserDictionaryConfig,
    #[serde(default)]
    pub learning: LearningConfig,
    #[serde(default)]
    pub clipboard: ClipboardConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        AppConfig {
            version: CONFIG_VERSION.to_string(),
            appearance: AppearanceConfig::default(),
            debug: DebugConfig::default(),
            zenzai: ZenzaiConfig {
                enable: true,
                profile: "".to_string(),
                backend: "vulkan".to_string(),
                gpu_layers: default_gpu_layers(),
                model: runtime_assets::default_model(),
                cpu_runtime_tuning: None,
            },
            shortcuts: ShortcutConfig::default(),
            general: GeneralConfig::default(),
            romaji_table: RomajiTableConfig::default(),
            character_width: CharacterWidthConfig::default(),
            user_dictionary: UserDictionaryConfig::default(),
            learning: LearningConfig::default(),
            clipboard: ClipboardConfig::default(),
        }
    }
}

#[derive(Deserialize, Serialize)]
struct UserDictionaryFile {
    version: u32,
    entries: Vec<UserDictionaryEntry>,
}

fn read_dictionary_file(root: &Path) -> Result<Option<Vec<UserDictionaryEntry>>, ConfigError> {
    let path = root.join(USER_DICTIONARY_FILENAME);
    let data = match fs::read(&path) {
        Ok(data) => data,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(ConfigError::Read { path, source }),
    };
    let mut file: UserDictionaryFile =
        serde_json::from_slice(&data).map_err(|source| ConfigError::Parse {
            path: path.clone(),
            source,
        })?;
    if file.version != 1 {
        return Err(ConfigError::Read {
            path,
            source: io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported user dictionary version",
            ),
        });
    }
    file.entries.truncate(MAX_USER_DICTIONARY_ENTRIES);
    Ok(Some(file.entries))
}

fn write_dictionary_file(root: &Path, entries: &[UserDictionaryEntry]) -> Result<(), ConfigError> {
    let path = root.join(USER_DICTIONARY_FILENAME);
    let temp = temporary_config_path(root);
    let file = UserDictionaryFile {
        version: 1,
        entries: entries
            .iter()
            .take(MAX_USER_DICTIONARY_ENTRIES)
            .cloned()
            .collect(),
    };
    let data = serde_json::to_vec(&file).map_err(|source| ConfigError::Serialize { source })?;
    write_temp_config(&temp, &data)?;
    replace_config_file(&temp, &path).map_err(|source| {
        let _ = fs::remove_file(&temp);
        ConfigError::Persist {
            from: temp,
            to: path,
            source,
        }
    })
}

fn resolve_user_dictionary(
    root: &Path,
    mut legacy: Vec<UserDictionaryEntry>,
) -> Result<Vec<UserDictionaryEntry>, ConfigError> {
    if let Some(entries) = read_dictionary_file(root)? {
        return Ok(entries);
    }
    if !legacy.is_empty() {
        let _guard = ConfigWriteGuard::acquire()?;
        if let Some(entries) = read_dictionary_file(root)? {
            return Ok(entries);
        }
        legacy.truncate(MAX_USER_DICTIONARY_ENTRIES);
        write_dictionary_file(root, &legacy)?;
    }
    Ok(legacy)
}

impl AppConfig {
    pub fn settings_path() -> Result<PathBuf, ConfigError> {
        Ok(get_config_root()?.join(SETTINGS_FILENAME))
    }

    pub fn write(&self) -> Result<(), ConfigError> {
        let _write_guard = ConfigWriteGuard::acquire()?;
        let config_root = get_config_root()?;
        ensure_config_dir(&config_root)?;
        let config_path = config_root.join(SETTINGS_FILENAME);
        ensure_existing_config_is_writable(&config_path)?;
        let temp_path = temporary_config_path(&config_root);
        if !config_root.join(USER_DICTIONARY_FILENAME).exists() {
            // The caller may hold an earlier settings-only snapshot. Read the
            // legacy entries from disk under the same lock before clearing them.
            let legacy = Self::read_settings()
                .ok()
                .map(|config| config.user_dictionary.entries)
                .filter(|entries| !entries.is_empty())
                .unwrap_or_else(|| self.user_dictionary.entries.clone());
            resolve_user_dictionary(&config_root, legacy)?;
        }
        let mut settings = self.clone();
        settings.user_dictionary.entries.clear();
        let config_str = serde_json::to_string_pretty(&settings)
            .map_err(|source| ConfigError::Serialize { source })?;
        compare_config_version(&config_path, &config_str)?;

        write_temp_config(&temp_path, config_str.as_bytes())?;
        replace_config_file(&temp_path, &config_path).map_err(|source| {
            let _ = fs::remove_file(&temp_path);
            ConfigError::Persist {
                from: temp_path.clone(),
                to: config_path,
                source,
            }
        })?;

        Ok(())
    }

    pub fn read() -> Result<Self, ConfigError> {
        let root = get_config_root()?;
        let mut config = Self::read_settings()?;
        config.user_dictionary.entries =
            resolve_user_dictionary(&root, std::mem::take(&mut config.user_dictionary.entries))?;
        Ok(config)
    }

    pub fn write_user_dictionary(entries: &[UserDictionaryEntry]) -> Result<(), ConfigError> {
        let _guard = ConfigWriteGuard::acquire()?;
        let root = get_config_root()?;
        ensure_config_dir(&root)?;
        ensure_existing_config_is_writable(&root.join(SETTINGS_FILENAME))?;
        // An unsupported or corrupt existing file must not be silently replaced.
        read_dictionary_file(&root)?;
        write_dictionary_file(&root, entries)
    }

    /// Read settings without opening or migrating user dictionary storage.
    pub fn read_settings() -> Result<Self, ConfigError> {
        let config_path = get_config_root()?.join(SETTINGS_FILENAME);
        if !config_path.exists() {
            return Ok(AppConfig::default());
        }
        let config_str = fs::read_to_string(&config_path).map_err(|source| ConfigError::Read {
            path: config_path.clone(),
            source,
        })?;
        let config = parse_config(&config_path, &config_str)?;

        Ok(config)
    }

    pub fn new() -> Result<Self, ConfigError> {
        Ok(Self::new_with_recovery()?.config)
    }

    pub fn new_with_recovery() -> Result<AppConfigLoadResult, ConfigError> {
        let config_root = get_config_root()?;
        Self::new_with_recovery_from_root(&config_root, |config| config.write())
    }

    fn new_with_recovery_from_root(
        config_root: &Path,
        rewrite_config: impl FnOnce(&AppConfig) -> Result<(), ConfigError>,
    ) -> Result<AppConfigLoadResult, ConfigError> {
        ensure_config_dir(config_root)?;
        let config_path = config_root.join(SETTINGS_FILENAME);

        let (config, recovery) = if !config_path.exists() {
            (AppConfig::default(), None)
        } else {
            let config_str =
                fs::read_to_string(&config_path).map_err(|source| ConfigError::Read {
                    path: config_path.clone(),
                    source,
                })?;

            match parse_config(&config_path, &config_str) {
                Ok(config) => (config, None),
                Err(ConfigError::Parse { .. } | ConfigError::InvalidVersion { .. }) => {
                    let backup_path = backup_corrupted_config(&config_path)?;
                    (
                        AppConfig::default(),
                        Some(ConfigRecovery {
                            original_path: config_path.clone(),
                            backup_path,
                        }),
                    )
                }
                Err(error) => return Err(error),
            }
        };

        let mut config = config;
        config.user_dictionary.entries = resolve_user_dictionary(
            config_root,
            std::mem::take(&mut config.user_dictionary.entries),
        )?;
        let rewrite_error = rewrite_config(&config).err();
        Ok(AppConfigLoadResult {
            config,
            recovery,
            rewrite_error,
        })
    }
}

#[derive(Deserialize)]
struct ConfigVersionHeader {
    version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ConfigFileStamp {
    exists: bool,
    len: u64,
    modified: Option<std::time::SystemTime>,
}

impl ConfigFileStamp {
    fn for_path(path: &Path) -> io::Result<Self> {
        match fs::metadata(path) {
            Ok(metadata) => Ok(Self {
                exists: true,
                len: metadata.len(),
                modified: metadata.modified().ok(),
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self {
                exists: false,
                len: 0,
                modified: None,
            }),
            Err(error) => Err(error),
        }
    }
}

/// Caches the most recently loaded [`AppConfig`] and only re-reads `settings.json`
/// when the resolved path, file existence, byte length, or modification timestamp changes.
#[derive(Debug, Default)]
pub struct AppConfigCache {
    cached: Option<(PathBuf, ConfigFileStamp, AppConfig)>,
}

impl AppConfigCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn read(&mut self) -> Result<&AppConfig, ConfigError> {
        let config_path = AppConfig::settings_path()?;
        let stamp =
            ConfigFileStamp::for_path(&config_path).map_err(|source| ConfigError::Read {
                path: config_path.clone(),
                source,
            })?;
        let unchanged = self
            .cached
            .as_ref()
            .is_some_and(|(path, prev, _)| path == &config_path && prev == &stamp);
        if !unchanged {
            let config = AppConfig::read_settings()?;
            let updated_stamp = ConfigFileStamp::for_path(&config_path).unwrap_or(stamp);
            self.cached = Some((config_path, updated_stamp, config));
        }
        Ok(&self.cached.as_ref().expect("config cache populated").2)
    }
}

impl AppConfig {
    /// Returns the latest [`AppConfig`] using a process-local metadata-stamped cache.
    pub fn read_cached() -> Result<Self, ConfigError> {
        static CACHE: std::sync::OnceLock<std::sync::Mutex<AppConfigCache>> =
            std::sync::OnceLock::new();
        let cache = CACHE.get_or_init(|| std::sync::Mutex::new(AppConfigCache::new()));
        let mut guard = cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.read().cloned()
    }
}

struct ConfigVersionComparison {
    stored: semver::Version,
    ordering: std::cmp::Ordering,
}

fn compare_config_version(
    config_path: &Path,
    config_str: &str,
) -> Result<ConfigVersionComparison, ConfigError> {
    let header: ConfigVersionHeader =
        serde_json::from_str(config_str).map_err(|source| ConfigError::Parse {
            path: config_path.to_path_buf(),
            source,
        })?;
    let stored =
        semver::Version::parse(&header.version).map_err(|source| ConfigError::InvalidVersion {
            path: config_path.to_path_buf(),
            version: header.version,
            source,
        })?;
    let current = semver::Version::parse(CONFIG_VERSION)
        .expect("CONFIG_VERSION must be a valid semantic version");

    match stored.cmp_precedence(&current) {
        std::cmp::Ordering::Greater => Err(ConfigError::FutureVersion {
            path: config_path.to_path_buf(),
            stored: stored.to_string(),
            current: current.to_string(),
        }),
        ordering => Ok(ConfigVersionComparison { stored, ordering }),
    }
}

fn ensure_existing_config_is_writable(config_path: &Path) -> Result<(), ConfigError> {
    let config_str = match fs::read_to_string(config_path) {
        Ok(config_str) => config_str,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(source) => {
            return Err(ConfigError::Read {
                path: config_path.to_path_buf(),
                source,
            });
        }
    };
    compare_config_version(config_path, &config_str)?;
    Ok(())
}

fn parse_config(config_path: &Path, config_str: &str) -> Result<AppConfig, ConfigError> {
    let version_comparison = compare_config_version(config_path, config_str)?;
    let mut config: AppConfig =
        serde_json::from_str(config_str).map_err(|source| ConfigError::Parse {
            path: config_path.to_path_buf(),
            source,
        })?;
    let legacy_migration_target = semver::Version::parse(LEGACY_MIGRATION_TARGET_VERSION)
        .expect("LEGACY_MIGRATION_TARGET_VERSION must be a valid semantic version");

    if version_comparison
        .stored
        .cmp_precedence(&legacy_migration_target)
        == std::cmp::Ordering::Less
    {
        config.general.numpad_input = match config.general.numpad_input {
            // 旧仕様との互換: always_half(直接入力) -> direct_input
            NumpadInputMode::AlwaysHalf => NumpadInputMode::DirectInput,
            // 旧仕様との互換: follow_input_mode(変換待ち半角) -> always_half
            NumpadInputMode::FollowInputMode => NumpadInputMode::AlwaysHalf,
            NumpadInputMode::DirectInput => NumpadInputMode::DirectInput,
        };

        if let Ok(value) = serde_json::from_str::<serde_json::Value>(config_str) {
            let legacy = value
                .get("character_width")
                .cloned()
                .and_then(|cw| serde_json::from_value::<LegacyCharacterWidthConfig>(cw).ok())
                .unwrap_or(LegacyCharacterWidthConfig {
                    symbol_fullwidth: config.character_width.symbol_fullwidth.clone(),
                });
            let legacy_groups = legacy_groups_from_symbol_fullwidth(&legacy.symbol_fullwidth);

            if config.character_width.groups == legacy_groups {
                config.character_width.groups = CharacterWidthGroups::default();
            }
        }

        config
            .romaji_table
            .rows
            .retain(|row| !is_legacy_removed_default_row(row));
    }

    if version_comparison.ordering == std::cmp::Ordering::Less {
        config.version = CONFIG_VERSION.to_string();
    }

    if config.zenzai.backend.eq_ignore_ascii_case("cuda") {
        config.zenzai.backend = "vulkan".to_string();
    }

    repair_mojibake_default_romaji_table(&mut config);

    Ok(config)
}

fn repair_mojibake_default_romaji_table(config: &mut AppConfig) {
    if romaji_table_looks_like_mojibake_default(&config.romaji_table.rows) {
        config.romaji_table.rows = default_romaji_rows();
    }
}

fn romaji_table_looks_like_mojibake_default(rows: &[RomajiRule]) -> bool {
    let default_rows = default_romaji_rows();
    if rows.len() != default_rows.len() {
        return false;
    }

    let matching_keys = rows
        .iter()
        .zip(default_rows.iter())
        .filter(|(row, default_row)| {
            row.input == default_row.input && row.next_input == default_row.next_input
        })
        .count();
    if matching_keys < default_rows.len().saturating_mul(9) / 10 {
        return false;
    }

    let differing_outputs = rows
        .iter()
        .zip(default_rows.iter())
        .filter(|(row, default_row)| row.output != default_row.output)
        .count();
    let mojibake_outputs = rows
        .iter()
        .filter(|row| contains_common_utf8_mojibake_marker(&row.output))
        .count();

    differing_outputs > default_rows.len() / 2 && mojibake_outputs > 10
}

fn contains_common_utf8_mojibake_marker(value: &str) -> bool {
    const MARKERS: [&str; 12] = [
        "繝", "縺", "繧", "窶", "竊", "縲", "荳", "譁", "ã", "Ã", "Â", "â",
    ];
    MARKERS.iter().any(|marker| value.contains(marker))
}

fn ensure_config_dir(config_root: &Path) -> Result<(), ConfigError> {
    fs::create_dir_all(config_root).map_err(|source| ConfigError::CreateDir {
        path: config_root.to_path_buf(),
        source,
    })
}

fn write_temp_config(temp_path: &Path, bytes: &[u8]) -> Result<(), ConfigError> {
    let mut file = fs::File::create(temp_path).map_err(|source| ConfigError::WriteTemp {
        path: temp_path.to_path_buf(),
        source,
    })?;
    use std::io::Write as _;
    file.write_all(bytes)
        .and_then(|_| file.sync_all())
        .map_err(|source| ConfigError::WriteTemp {
            path: temp_path.to_path_buf(),
            source,
        })
}

fn temporary_config_path(config_root: &Path) -> PathBuf {
    let timestamp = chrono::Local::now().format("%Y%m%d%H%M%S%f");
    config_root.join(format!(
        "{SETTINGS_FILENAME}.tmp-{}-{timestamp}",
        std::process::id()
    ))
}

fn backup_corrupted_config(config_path: &Path) -> Result<PathBuf, ConfigError> {
    let base_name = format!(
        "{SETTINGS_FILENAME}.broken-{}",
        chrono::Local::now().format("%Y%m%d%H%M%S")
    );
    let parent = config_path.parent().unwrap_or_else(|| Path::new("."));

    for index in 0..1000 {
        let candidate = if index == 0 {
            parent.join(&base_name)
        } else {
            parent.join(format!("{base_name}-{index}"))
        };

        if candidate.exists() {
            continue;
        }

        fs::rename(config_path, &candidate).map_err(|source| ConfigError::Backup {
            from: config_path.to_path_buf(),
            to: candidate.clone(),
            source,
        })?;
        return Ok(candidate);
    }

    let fallback = parent.join(format!("{base_name}-overflow"));
    fs::rename(config_path, &fallback).map_err(|source| ConfigError::Backup {
        from: config_path.to_path_buf(),
        to: fallback.clone(),
        source,
    })?;
    Ok(fallback)
}

#[cfg(not(windows))]
fn replace_config_file(temp_path: &Path, config_path: &Path) -> io::Result<()> {
    fs::rename(temp_path, config_path)
}

#[cfg(windows)]
fn replace_config_file(temp_path: &Path, config_path: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows::{
        core::PCWSTR,
        Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        },
    };

    let from: Vec<u16> = temp_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let to: Vec<u16> = config_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    }
    .map_err(|error| io::Error::other(error.to_string()))
}
