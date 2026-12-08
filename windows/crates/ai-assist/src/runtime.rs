//! Host boundaries only. Conversion policy stays in the original modules.
use serde_json::Value;
use std::{cell::RefCell, path::PathBuf, sync::OnceLock};

pub const PREDICTION_SERVER_PORT: u16 = 18091;

pub struct Paths {
    pub settings: PathBuf,
    pub reverse_dictionary: PathBuf,
}

static PATHS: OnceLock<Paths> = OnceLock::new();
static SETTINGS_RESOLVER: OnceLock<fn() -> Option<PathBuf>> = OnceLock::new();

/// Desktop host supplies its existing configuration resolver at startup.
pub fn configure_settings_resolver(resolver: fn() -> Option<PathBuf>) {
    let _ = SETTINGS_RESOLVER.set(resolver);
}

/// Configure once, before loading dictionaries/learning or starting requests.
pub fn configure_paths(paths: Paths) -> Result<(), Paths> {
    PATHS.set(paths)
}

pub fn settings_path() -> Option<PathBuf> {
    if let Some(paths) = PATHS.get() {
        return Some(paths.settings.clone());
    }
    SETTINGS_RESOLVER.get().and_then(|resolver| resolver())
}

pub fn reverse_dictionary_path() -> Option<PathBuf> {
    if let Some(paths) = PATHS.get() {
        return Some(paths.reverse_dictionary.clone());
    }
    // 日本語辞書は配布物に同梱せず、初回起動時に設定画面が
    // `%LOCALAPPDATA%\ZeroConIME\dictionary` へ展開する。補正ワーカーも
    // 変換サーバーと同じ解決順（インストール先→取得済みキャッシュ）を使う。
    let install = std::env::current_exe().ok()?.parent()?.to_path_buf();
    Some(shared::runtime_assets::dictionary_dir(&install).join("Reverse/reverse-v2.bin"))
}

pub fn english_dictionary_path() -> PathBuf {
    if let Some(paths) = PATHS.get() {
        if let Some(root) = paths.settings.parent() {
            let direct = shared::english_dictionary::cache_path(root);
            if direct.is_file() {
                return direct;
            }
            let nested = shared::english_dictionary::cache_path(&root.join("english"));
            if nested.is_file() {
                return nested;
            }
            return direct;
        }
    }
    shared::english_dictionary::cache_path(&shared::english_dictionary::windows_dictionary_root())
}

pub trait CompletionBackend {
    fn revision(&self) -> u64 {
        0
    }
    fn read_learning(&self) -> bool {
        true
    }
    fn cache_results(&self) -> bool {
        true
    }
    fn allow_native_worker(&self) -> bool {
        false
    }
    fn wait_for_native_worker(&self) -> bool {
        false
    }
    fn complete(&self, port: u16, path: &str, body: &Value, timeout_ms: u64) -> Option<Value>;
    /// In-process keyboard repair (Android). `None` means this backend has no
    /// such channel and the Windows worker process must be used instead;
    /// `Some(None)` means the channel exists but produced no answer.
    fn keyboard_repair(
        &self,
        _raw: &str,
        _input: &str,
        _context: &str,
        _timeout_ms: u64,
    ) -> Option<Option<Value>> {
        None
    }
    /// In-process keyboard repair with optional per-position touch hints and input mode (Android).
    fn keyboard_repair_with_hints(
        &self,
        raw: &str,
        input: &str,
        context: &str,
        _touch_hints: &str,
        _input_mode: &str,
        timeout_ms: u64,
    ) -> Option<Option<Value>> {
        self.keyboard_repair(raw, input, context, timeout_ms)
    }
}

pub(super) fn keyboard_repair_override_with_hints(
    raw: &str,
    input: &str,
    context: &str,
    touch_hints: &str,
    input_mode: &str,
    timeout_ms: u64,
) -> Option<Option<Value>> {
    BACKEND.with(|slot| {
        slot.borrow().as_ref().and_then(|backend| {
            backend.keyboard_repair_with_hints(
                raw,
                input,
                context,
                touch_hints,
                input_mode,
                timeout_ms,
            )
        })
    })
}

static READ_LEARNING_ALLOWED: OnceLock<fn() -> bool> = OnceLock::new();

pub fn configure_read_learning_resolver(resolver: fn() -> bool) {
    let _ = READ_LEARNING_ALLOWED.set(resolver);
}

pub(super) fn read_learning() -> bool {
    if READ_LEARNING_ALLOWED
        .get()
        .is_some_and(|allowed| !allowed())
    {
        return false;
    }
    BACKEND.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_none_or(|backend| backend.read_learning())
    })
}

pub(super) fn allow_native_worker() -> bool {
    BACKEND.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_none_or(|backend| backend.allow_native_worker())
    })
}

pub(super) fn wait_for_native_worker() -> bool {
    BACKEND.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|backend| backend.wait_for_native_worker())
    })
}

pub(super) fn backend_revision() -> u64 {
    BACKEND.with(|slot| {
        slot.borrow()
            .as_ref()
            .map_or(0, |backend| backend.revision())
    })
}

pub(super) fn cache_results() -> bool {
    BACKEND.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_none_or(|backend| backend.cache_results())
    })
}

thread_local! {
    static BACKEND: RefCell<Option<Box<dyn CompletionBackend>>> = RefCell::new(None);
}

/// Each worker owns its inference session; a panic also restores the previous one.
pub fn with_backend<T>(backend: Box<dyn CompletionBackend>, operation: impl FnOnce() -> T) -> T {
    struct Restore(Option<Box<dyn CompletionBackend>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            BACKEND.with(|slot| {
                slot.replace(self.0.take());
            });
        }
    }
    let _restore = Restore(BACKEND.with(|slot| slot.replace(Some(backend))));
    operation()
}

pub(super) fn complete_override(
    port: u16,
    path: &str,
    body: &Value,
    timeout_ms: u64,
) -> Option<Option<Value>> {
    BACKEND.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(|backend| backend.complete(port, path, body, timeout_ms))
    })
}
