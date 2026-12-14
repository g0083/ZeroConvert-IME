use std::cell::RefCell;

use anyhow::{Context as _, Result};
use windows::{
    core::{w, AsImpl as _},
    Win32::{
        Foundation::{
            GetLastError, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::TextServices::ITfTextInputProcessor,
        UI::WindowsAndMessaging::{
            ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DestroyWindow,
            PostMessageW, RegisterClassW, HMENU, HWND_MESSAGE, MSGFLT_ALLOW, WINDOW_EX_STYLE,
            WINDOW_STYLE, WNDCLASSW,
        },
    },
};

use super::factory::TextServiceFactory;

/// The candidate UI posts this message to the engine message window when the
/// user clicks a candidate. wParam carries the zero-based candidate index.
pub(crate) const ENGINE_CANDIDATE_SELECT_MESSAGE: u32 = shared::ENGINE_CANDIDATE_SELECT_MESSAGE;

/// Internal message posted from the background append worker when an async
/// AppendText RPC completes so the TSF thread can immediately replace the
/// unconverted incremental display with the server's converted text.
pub(crate) const ENGINE_ASYNC_APPEND_COMPLETE_MESSAGE: u32 =
    shared::ENGINE_ASYNC_APPEND_COMPLETE_MESSAGE;

struct EngineMessageTarget {
    hwnd: HWND,
    instance: ITfTextInputProcessor,
}

thread_local! {
    static ENGINE_TARGET: RefCell<Option<EngineMessageTarget>> = const { RefCell::new(None) };
}

/// Creates (once per thread) a message-only window that adopts the candidate
/// selected by a click in the candidate UI. Returns the window handle to
/// advertise to the UI process.
pub(crate) fn ensure_engine_message_window(instance: ITfTextInputProcessor) -> Result<u64> {
    if let Some(hwnd) = current_thread_engine_hwnd() {
        return Ok(hwnd);
    }

    let hmodule = unsafe { GetModuleHandleW(None) }.context("Failed to get module handle")?;
    let hinstance = HINSTANCE(hmodule.0);
    let class_name = w!("AzookeyEngineCandidateSelect");
    let window_class = WNDCLASSW {
        lpfnWndProc: Some(engine_message_window_proc),
        hInstance: hinstance,
        lpszClassName: class_name,
        ..Default::default()
    };

    let hwnd = unsafe {
        let atom = RegisterClassW(&window_class);
        if atom == 0 {
            let error = GetLastError();
            if error != ERROR_CLASS_ALREADY_EXISTS {
                return Err(anyhow::anyhow!(
                    "Failed to register engine message window class: {error:?}"
                ));
            }
        }

        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class_name,
            w!(""),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            HMENU::default(),
            hinstance,
            None,
        )
        .context("Failed to create engine message window")?;

        // A non-elevated candidate UI may lose the UIAccess token at startup
        // (see prepare_uiaccess_token); widen the receiver filter so its click
        // requests still reach elevated application windows.
        let _ =
            ChangeWindowMessageFilterEx(hwnd, ENGINE_CANDIDATE_SELECT_MESSAGE, MSGFLT_ALLOW, None);
        let _ = ChangeWindowMessageFilterEx(
            hwnd,
            shared::ENGINE_CANDIDATE_FORGET_MESSAGE,
            MSGFLT_ALLOW,
            None,
        );
        let _ = ChangeWindowMessageFilterEx(
            hwnd,
            shared::ENGINE_TYPO_UNDO_MESSAGE,
            MSGFLT_ALLOW,
            None,
        );
        let _ = ChangeWindowMessageFilterEx(
            hwnd,
            shared::ENGINE_ASSIST_ADOPT_MESSAGE,
            MSGFLT_ALLOW,
            None,
        );

        hwnd
    };

    ENGINE_TARGET.with(|cell| {
        *cell.borrow_mut() = Some(EngineMessageTarget { hwnd, instance });
    });

    Ok(hwnd.0 as u64)
}

/// Destroys the thread's engine message window, if any.
pub(crate) fn dispose_engine_message_window() {
    if crate::globals::is_process_shutting_down() {
        return;
    }
    ENGINE_TARGET.with(|cell| {
        if let Some(target) = cell.borrow_mut().take() {
            unsafe {
                let _ = DestroyWindow(target.hwnd);
            }
        }
    });
}

/// The handle advertised to the UI process for the current thread, if the
/// window exists.
pub(crate) fn current_thread_engine_hwnd() -> Option<u64> {
    ENGINE_TARGET.with(|cell| cell.borrow().as_ref().map(|target| target.hwnd.0 as u64))
}

/// Wakes the TSF thread's engine message window when a background append RPC finishes.
pub(crate) fn post_async_append_complete(hwnd: u64) {
    if hwnd == 0 {
        return;
    }
    unsafe {
        let _ = PostMessageW(
            HWND(hwnd as *mut core::ffi::c_void),
            ENGINE_ASYNC_APPEND_COMPLETE_MESSAGE,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

fn dispatch_candidate_selection(index: i32) {
    ENGINE_TARGET.with(|cell| {
        let target = cell.borrow();
        let Some(target) = target.as_ref() else {
            return;
        };
        let factory: &TextServiceFactory = unsafe { target.instance.as_impl() };
        if let Err(error) = factory.handle_external_candidate_selection(index) {
            tracing::warn!(?error, index, "Candidate click adoption failed");
        }
    });
}

fn dispatch_candidate_learning_deletion(index: i32) {
    ENGINE_TARGET.with(|cell| {
        let target = cell.borrow();
        let Some(target) = target.as_ref() else {
            return;
        };
        let factory: &TextServiceFactory = unsafe { target.instance.as_impl() };
        match factory.forget_external_candidate_learning(index) {
            Ok(true) => {}
            Ok(false) => {
                tracing::info!(index, "Candidate has no deletable learning");
            }
            Err(error) => {
                tracing::warn!(?error, index, "Candidate learning deletion failed");
            }
        }
    });
}

fn dispatch_typo_undo() {
    ENGINE_TARGET.with(|cell| {
        let target = cell.borrow();
        let Some(target) = target.as_ref() else {
            return;
        };
        let factory: &TextServiceFactory = unsafe { target.instance.as_impl() };
        if let Err(error) = factory.handle_external_typo_undo() {
            tracing::warn!(?error, "Applied typo correction click undo failed");
        }
    });
}

fn dispatch_assist_adopt() {
    ENGINE_TARGET.with(|cell| {
        let target = cell.borrow();
        let Some(target) = target.as_ref() else {
            return;
        };
        let factory: &TextServiceFactory = unsafe { target.instance.as_impl() };
        if let Err(error) = factory.handle_external_assist_adopt() {
            tracing::warn!(?error, "Assist pill click adoption failed");
        }
    });
}

fn dispatch_async_append_complete() {
    let instance = ENGINE_TARGET.with(|cell| {
        cell.borrow()
            .as_ref()
            .map(|target| target.instance.clone())
    });
    let Some(instance) = instance else {
        return;
    };
    let factory: &TextServiceFactory = unsafe { instance.as_impl() };
    factory.poll_pending_append();
}

unsafe extern "system" fn engine_message_window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if crate::globals::is_process_shutting_down() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    if msg == ENGINE_CANDIDATE_SELECT_MESSAGE {
        let index = i32::try_from(wparam.0).unwrap_or(-1);
        if index >= 0 {
            dispatch_candidate_selection(index);
        }
        return LRESULT(0);
    }

    if msg == shared::ENGINE_CANDIDATE_FORGET_MESSAGE {
        let index = i32::try_from(wparam.0).unwrap_or(-1);
        if index >= 0 {
            dispatch_candidate_learning_deletion(index);
        }
        return LRESULT(0);
    }

    if msg == shared::ENGINE_TYPO_UNDO_MESSAGE {
        dispatch_typo_undo();
        return LRESULT(0);
    }

    if msg == shared::ENGINE_ASSIST_ADOPT_MESSAGE {
        dispatch_assist_adopt();
        return LRESULT(0);
    }

    if msg == ENGINE_ASYNC_APPEND_COMPLETE_MESSAGE {
        dispatch_async_append_complete();
        return LRESULT(0);
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::{ENGINE_ASYNC_APPEND_COMPLETE_MESSAGE, ENGINE_CANDIDATE_SELECT_MESSAGE};
    use std::collections::HashSet;

    #[test]
    fn engine_window_messages_are_distinct() {
        let messages = [
            ENGINE_CANDIDATE_SELECT_MESSAGE,
            shared::ENGINE_CANDIDATE_FORGET_MESSAGE,
            shared::ENGINE_TYPO_UNDO_MESSAGE,
            ENGINE_ASYNC_APPEND_COMPLETE_MESSAGE,
            shared::ENGINE_ASSIST_ADOPT_MESSAGE,
        ];
        let unique: HashSet<u32> = messages.into_iter().collect();
        assert_eq!(
            unique.len(),
            messages.len(),
            "Engine window message IDs must not collide: {messages:?}"
        );
    }
}
