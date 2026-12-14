use crate::{
    engine::{composition::CapsLockKeyboardLayout, state::IMEState},
    globals::{DllModule, GUID_DISPLAY_ATTRIBUTE, GUID_PRESERVED_KEY_EISU_CAPSLOCK_ANY_MODIFIER},
    trace,
};

use super::factory::{TextServiceFactory, TextServiceFactory_Impl};
use windows::{
    core::{ComObjectInterface, Interface as _},
    Win32::{
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
        UI::TextServices::{
            CLSID_TF_CategoryMgr, ITfCategoryMgr, ITfFunctionProvider, ITfKeyEventSink,
            ITfKeystrokeMgr, ITfLangBarItemButton, ITfLangBarItemMgr, ITfSource, ITfSourceSingle,
            ITfTextInputProcessor, ITfTextInputProcessorEx_Impl, ITfTextInputProcessor_Impl,
            ITfThreadFocusSink, ITfThreadMgr, ITfThreadMgrEventSink, TF_MOD_SHIFT, TF_PRESERVEDKEY,
        },
    },
};

use anyhow::{Context, Result};

impl ITfTextInputProcessor_Impl for TextServiceFactory_Impl {
    #[macros::anyhow]
    fn Activate(&self, ptim: Option<&ITfThreadMgr>, tid: u32) -> Result<()> {
        if crate::globals::is_process_shutting_down() {
            return Ok(());
        }
        // Logger setup may allocate and touch the file system, so it must run
        // after DllMain has returned. Initialization failure is intentionally
        // contained and must not prevent the text service from activating.
        trace::initialize_logger();
        tracing::debug!("Activated with tid: {tid}");

        let thread_mgr = ptim.context("Thread manager is null")?;
        let tip = ComObjectInterface::<ITfTextInputProcessor>::as_interface_ref(self).to_owned();
        {
            let mut state = self.borrow_mut()?;
            anyhow::ensure!(state.thread_mgr.is_none(), "TIP is already active");
            DllModule::get()?.add_ref();
            state.this = Some(tip.clone());
            state.thread_mgr = Some(thread_mgr.clone());
            state.tid = tid;
        }
        if let Err(error) = self.activate_sinks(thread_mgr, tid, &tip) {
            self.Deactivate()?;
            return Err(error);
        }
        IMEState::prewarm_ipc_service_in_background();
        tracing::debug!("Activate success");
        Ok(())
    }

    #[macros::anyhow]
    fn Deactivate(&self) -> Result<()> {
        if crate::globals::is_process_shutting_down() {
            return Ok(());
        }
        tracing::debug!("Deactivated");
        let Some(manager) = self.borrow()?.thread_mgr.clone() else {
            return Ok(());
        };
        self.clear_tracked_modifier_key_state();
        self.end_composition_for_tsf_event();

        // Release the state borrow before calling managers that can call back into the TIP.
        let (tid, key_sink, eisu_key, function_sink, lang_bar, item, cookies) = {
            let mut state = self.borrow_mut()?;
            (
                state.tid,
                std::mem::take(&mut state.key_sink_advised),
                state.eisu_key.take(),
                std::mem::take(&mut state.function_sink_advised),
                std::mem::take(&mut state.lang_bar_added),
                state.this::<ITfLangBarItemButton>()?,
                [ITfThreadMgrEventSink::IID, ITfThreadFocusSink::IID]
                    .map(|iid| state.sink_cookies.remove(&iid)),
            )
        };
        unsafe {
            if let Ok(keys) = manager.cast::<ITfKeystrokeMgr>() {
                self.open_close.disconnect(&keys);
                if let Some(key) = eisu_key {
                    let _ =
                        keys.UnpreserveKey(&GUID_PRESERVED_KEY_EISU_CAPSLOCK_ANY_MODIFIER, &key);
                }
                if key_sink {
                    let _ = keys.UnadviseKeyEventSink(tid);
                }
            }
            if function_sink {
                if let Ok(source) = manager.cast::<ITfSourceSingle>() {
                    let _ = source.UnadviseSingleSink(tid, &ITfFunctionProvider::IID);
                }
            }
            if lang_bar {
                if let Ok(bar) = manager.cast::<ITfLangBarItemMgr>() {
                    let _ = bar.RemoveItem(&item);
                }
            }
            if let Ok(source) = manager.cast::<ITfSource>() {
                for cookie in cookies.into_iter().flatten() {
                    let _ = source.UnadviseSink(cookie);
                }
            }
        }
        self.lang_bar_sink.take();
        let mut state = self.borrow_mut()?;
        let _ = state.unadvise_text_layout_sink();
        state.display_attribute_atom.clear();
        state.context = None;
        state.thread_mgr = None;
        state.this = None;
        state.tid = 0;
        drop(state);
        super::engine_message_window::dispose_engine_message_window();
        DllModule::get()?.release();
        tracing::debug!("Deactivate success");
        Ok(())
    }
}

impl TextServiceFactory_Impl {
    fn activate_sinks(
        &self,
        manager: &ITfThreadMgr,
        tid: u32,
        tip: &ITfTextInputProcessor,
    ) -> Result<()> {
        let keys = manager.cast::<ITfKeystrokeMgr>()?;
        let source = manager.cast::<ITfSource>()?;
        unsafe {
            let advised = keys
                .AdviseKeyEventSink(tid, &tip.cast::<ITfKeyEventSink>()?, true)
                .is_ok();
            self.borrow_mut()?.key_sink_advised = advised;
            let cookie =
                source.AdviseSink(&ITfThreadFocusSink::IID, &tip.cast::<ITfThreadFocusSink>()?)?;
            self.borrow_mut()?
                .sink_cookies
                .insert(ITfThreadFocusSink::IID, cookie);
            let categories: ITfCategoryMgr =
                CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)?;
            let atom = categories.RegisterGUID(&GUID_DISPLAY_ATTRIBUTE)?;
            self.borrow_mut()?
                .display_attribute_atom
                .insert(GUID_DISPLAY_ATTRIBUTE, atom);
        }
        self.connect_open_close(manager, tid, &keys)?;
        let eisu_key = preserve_eisu_keys(&keys, tid);
        self.borrow_mut()?.eisu_key = eisu_key;

        // Reconversion, document notifications and the language bar are optional host services.
        unsafe {
            let registered = manager
                .cast::<ITfSourceSingle>()
                .and_then(|single| {
                    single.AdviseSingleSink(
                        tid,
                        &ITfFunctionProvider::IID,
                        &tip.cast::<ITfFunctionProvider>()?,
                    )
                })
                .is_ok();
            self.borrow_mut()?.function_sink_advised = registered;

            if let Ok(cookie) = source.AdviseSink(
                &ITfThreadMgrEventSink::IID,
                &tip.cast::<ITfThreadMgrEventSink>()?,
            ) {
                self.borrow_mut()?
                    .sink_cookies
                    .insert(ITfThreadMgrEventSink::IID, cookie);
            }

            let added = manager
                .cast::<ITfLangBarItemMgr>()
                .and_then(|bar| bar.AddItem(&tip.cast::<ITfLangBarItemButton>()?))
                .is_ok();
            self.borrow_mut()?.lang_bar_added = added;
        }

        let doc_mgr = unsafe { manager.GetFocus().ok() };
        if let Some(doc_mgr) = &doc_mgr {
            let _ = self.borrow_mut()?.advise_text_layout_sink(doc_mgr.clone());
        }
        let _ = super::engine_message_window::ensure_engine_message_window(tip.clone());
        self.set_keyboard_disabled_for_document_mgr(doc_mgr.as_ref())?;
        Ok(())
    }
}

fn eisu_capslock_preserved_key_for_layout(
    keyboard_layout: CapsLockKeyboardLayout,
) -> TF_PRESERVEDKEY {
    TF_PRESERVEDKEY {
        uVKey: 0x14,
        uModifiers: match keyboard_layout {
            CapsLockKeyboardLayout::Japanese => 0,
            CapsLockKeyboardLayout::English => TF_MOD_SHIFT,
        },
    }
}

fn preserve_eisu_keys(keystroke_mgr: &ITfKeystrokeMgr, tid: u32) -> Option<TF_PRESERVEDKEY> {
    let description = "azooKey input mode toggle"
        .encode_utf16()
        .collect::<Vec<_>>();
    let keyboard_layout = TextServiceFactory::current_caps_lock_keyboard_layout();
    let preserved_key = eisu_capslock_preserved_key_for_layout(keyboard_layout);
    let result = unsafe {
        keystroke_mgr.PreserveKey(
            tid,
            &GUID_PRESERVED_KEY_EISU_CAPSLOCK_ANY_MODIFIER,
            &preserved_key,
            &description,
        )
    };

    if let Err(error) = result {
        tracing::warn!(
            ?error,
            ?keyboard_layout,
            "Failed to preserve CapsLock eisu shortcut"
        );
        return None;
    }
    Some(preserved_key)
}

impl ITfTextInputProcessorEx_Impl for TextServiceFactory_Impl {
    #[macros::anyhow]
    fn ActivateEx(&self, ptim: Option<&ITfThreadMgr>, tid: u32, _dwflags: u32) -> Result<()> {
        if crate::globals::is_process_shutting_down() {
            return Ok(());
        }
        // called when the text service is activated
        // if this function is implemented, the Activate() function won't be called
        // so we need to call the Activate function manually
        tracing::debug!("Activated(Ex) with tid: {tid}");
        self.Activate(ptim, tid)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use windows::core::Interface as _;
    use windows::Win32::Foundation::FALSE;
    use windows::Win32::UI::TextServices::{
        ITfKeyEventSink, ITfTextInputProcessor, ITfThreadFocusSink, ITfThreadMgrEventSink,
    };

    use crate::globals::with_simulated_process_shutdown;
    use crate::tsf::factory::TextServiceFactory;

    #[test]
    fn tsf_lifecycle_and_focus_callbacks_are_noops_during_process_shutdown() {
        let tip: ITfTextInputProcessor =
            TextServiceFactory::create().expect("test TextServiceFactory should initialize");
        let focus_sink: ITfThreadFocusSink = tip
            .cast()
            .expect("TextServiceFactory should implement ITfThreadFocusSink");
        let key_sink: ITfKeyEventSink = tip
            .cast()
            .expect("TextServiceFactory should implement ITfKeyEventSink");
        let thread_mgr_sink: ITfThreadMgrEventSink = tip
            .cast()
            .expect("TextServiceFactory should implement ITfThreadMgrEventSink");

        with_simulated_process_shutdown(|| unsafe {
            tip.Activate(None, 0)
                .expect("Activate must return S_OK immediately during process shutdown");
            tip.Deactivate()
                .expect("Deactivate must return S_OK immediately during process shutdown");
            focus_sink
                .OnKillThreadFocus()
                .expect("OnKillThreadFocus must return S_OK immediately during process shutdown");
            key_sink
                .OnSetFocus(FALSE)
                .expect("ITfKeyEventSink::OnSetFocus must return S_OK during process shutdown");
            thread_mgr_sink.OnSetFocus(None, None).expect(
                "ITfThreadMgrEventSink::OnSetFocus must return S_OK during process shutdown",
            );
        });
    }
}
