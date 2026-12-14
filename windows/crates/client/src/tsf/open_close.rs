// Adapted from sweet-ime's Windows TSF service.rs and keymap.rs.
// Copyright (c) 2026 Sweet IME contributors
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use anyhow::{Context, Result};
use windows::{
    core::{AsImpl, Interface, GUID, VARIANT},
    Win32::UI::Input::{
        Ime::{ImmGetContext, ImmGetOpenStatus, ImmReleaseContext},
        KeyboardAndMouse::GetFocus,
    },
    Win32::UI::TextServices::{
        ITfCompartment, ITfCompartmentEventSink, ITfCompartmentEventSink_Impl, ITfCompartmentMgr,
        ITfKeystrokeMgr, ITfSource, ITfTextInputProcessor, ITfThreadMgr,
        GUID_COMPARTMENT_KEYBOARD_OPENCLOSE, TF_PRESERVEDKEY,
    },
};

use super::edit_session::{close_composition_callback, request_write_edit_session};
use super::factory::{TextServiceFactory, TextServiceFactory_Impl};
use crate::engine::{composition::CompositionState, input_mode::InputMode, state::IMEState};

// Stable command identities are private to this TIP. Both delivery paths use the VK.
const KEYS: [(u32, GUID); 6] = [
    (
        0x1D,
        GUID::from_u128(0x5444154b_be39_42b0_bda3_30e6d4bc871d),
    ),
    (
        0x1A,
        GUID::from_u128(0x5444154b_be39_42b0_bda3_30e6d4bc871a),
    ),
    (
        0x1C,
        GUID::from_u128(0x5444154b_be39_42b0_bda3_30e6d4bc871c),
    ),
    (
        0x16,
        GUID::from_u128(0x5444154b_be39_42b0_bda3_30e6d4bc8716),
    ),
    (
        0xF3,
        GUID::from_u128(0x5444154b_be39_42b0_bda3_30e6d4bc87f3),
    ),
    (
        0xF4,
        GUID::from_u128(0x5444154b_be39_42b0_bda3_30e6d4bc87f4),
    ),
];

pub(super) fn preserved_vk(guid: &GUID) -> Option<usize> {
    KEYS.iter()
        .find(|(_, id)| id == guid)
        .map(|(vk, _)| *vk as usize)
}

#[derive(Default)]
pub(crate) struct OpenClose {
    // Cache the COM subscription, never the compartment value.
    subscription: RefCell<Option<(ITfCompartment, Option<u32>, u32)>>,
    registered: Cell<u8>,
}

impl OpenClose {
    pub(crate) fn is_connected(&self) -> bool {
        self.subscription.borrow().is_some()
    }

    pub(crate) fn is_open(&self) -> bool {
        let slot = self.subscription.borrow().as_ref().map(|s| s.0.clone());
        slot.and_then(|slot| unsafe { slot.GetValue().ok() })
            .and_then(|value| i32::try_from(&value).ok())
            .is_some_and(|value| value != 0)
    }

    pub(crate) fn register(&self, keys: &ITfKeystrokeMgr, tid: u32) {
        let description: Vec<u16> = "ZeroConvert IME 開閉".encode_utf16().collect();
        for (i, (vk, id)) in KEYS.iter().enumerate() {
            let key = TF_PRESERVEDKEY {
                uVKey: *vk,
                uModifiers: 0,
            };
            if unsafe { keys.PreserveKey(tid, id, &key, &description) }.is_ok() {
                self.registered.set(self.registered.get() | (1 << i));
            }
        }
    }

    pub(crate) fn disconnect(&self, keys: &ITfKeystrokeMgr) {
        let registered = self.registered.replace(0);
        for (i, (vk, id)) in KEYS.iter().enumerate() {
            if registered & (1 << i) != 0 {
                let key = TF_PRESERVEDKEY {
                    uVKey: *vk,
                    uModifiers: 0,
                };
                let _ = unsafe { keys.UnpreserveKey(id, &key) };
            }
        }
        self.unsubscribe();
    }

    pub(crate) fn unsubscribe(&self) {
        let subscription = self.subscription.take();
        if let Some((slot, Some(cookie), _)) = subscription {
            if let Ok(source) = slot.cast::<ITfSource>() {
                let _ = unsafe { source.UnadviseSink(cookie) };
            }
        }
    }
}

// A focused legacy host can supply its own input state before the TIP is active.
fn initial_open(manager: &ITfThreadMgr, default_open: bool) -> bool {
    if default_open {
        return true;
    }
    unsafe {
        if manager.GetFocus().and_then(|doc| doc.GetTop()).is_ok() {
            return false;
        }
        let hwnd = GetFocus();
        if hwnd.0.is_null() {
            return false;
        }
        let himc = ImmGetContext(hwnd);
        if himc.0.is_null() {
            return false;
        }
        let open = ImmGetOpenStatus(himc).as_bool();
        let _ = ImmReleaseContext(hwnd, himc);
        open
    }
}

impl TextServiceFactory {
    fn set_open_compartment(&self, open: bool) -> Result<()> {
        let (slot, cookie, tid) = self
            .open_close
            .subscription
            .borrow()
            .clone()
            .context("TIP is not active")?;
        if self.open_close.is_open() != open {
            // SetValue may call OnChange synchronously. Notify locally only if the host
            // provides a writable compartment without a change subscription.
            unsafe { slot.SetValue(tid, &VARIANT::from(i32::from(open)))? };
            if cookie.is_none() {
                self.notify_mode_icon();
            }
        }
        Ok(())
    }

    pub(super) fn connect_open_close(
        &self,
        manager: &ITfThreadMgr,
        tid: u32,
        keys: &ITfKeystrokeMgr,
    ) -> Result<()> {
        let slot = unsafe {
            manager
                .cast::<ITfCompartmentMgr>()?
                .GetCompartment(&GUID_COMPARTMENT_KEYBOARD_OPENCLOSE)?
        };
        self.subscribe_open_close(slot, tid, initial_open(manager, self.default_initial_ime_open()))?;
        self.open_close.register(keys, tid);
        self.notify_mode_icon();
        Ok(())
    }

    pub(crate) fn subscribe_open_close(
        &self,
        slot: ITfCompartment,
        tid: u32,
        initial: bool,
    ) -> Result<()> {
        let current = unsafe { slot.GetValue()? };
        let initial = i32::from(initial);
        if current.is_empty() || i32::try_from(&current).ok() != Some(initial) {
            unsafe { slot.SetValue(tid, &VARIANT::from(initial))? };
        }
        let sink = self.borrow()?.this::<ITfCompartmentEventSink>()?;
        let cookie = slot
            .cast::<ITfSource>()
            .and_then(|source| unsafe { source.AdviseSink(&ITfCompartmentEventSink::IID, &sink) })
            .ok();
        self.open_close
            .subscription
            .replace(Some((slot, cookie, tid)));
        Ok(())
    }

    pub(crate) fn switch_target(&self, vk: usize) -> Result<Option<bool>> {
        Ok(match vk {
            0x1D | 0x1A => Some(false),
            0x16 => Some(true),
            0xF3 | 0xF4 | 0x19 => {
                if !self.open_close.is_open() {
                    Some(true)
                } else if self.toggle_key_closes_ime()? {
                    Some(false)
                } else {
                    None
                }
            }
            0x1C => {
                if self.open_close.is_open() {
                    None
                } else {
                    let service = self.borrow()?;
                    let composition = service.borrow_composition()?;
                    (composition.state == CompositionState::None
                        && composition.tip_composition.is_none()
                        && !self.has_deferred_input()?)
                    .then_some(true)
                }
            }
            _ => None,
        })
    }

    pub(crate) fn switch_target_for_key(
        &self,
        wparam: windows::Win32::Foundation::WPARAM,
        lparam: windows::Win32::Foundation::LPARAM,
    ) -> Result<Option<bool>> {
        if let Some(target) = self.switch_target(wparam.0)? {
            return Ok(Some(target));
        }
        if self.is_configured_open_close_toggle_key(wparam, lparam)? {
            if !self.open_close.is_open() {
                return Ok(Some(true));
            }
            if self.toggle_key_closes_ime()? {
                return Ok(Some(false));
            }
        }
        Ok(None)
    }

    pub(crate) fn switch_open_close(&self, open: bool) -> Result<()> {
        self.borrow_mut()?.invalidate_mode_switch_requests();
        if open {
            self.cancel_deferred_ime_close()?;
            {
                let service = self.borrow()?;
                let mut composition = service.borrow_mut_composition()?;
                composition.temporary_latin = false;
                composition.temporary_latin_shift_pending = false;
            }
            let mode_changed = IMEState::input_mode()? != InputMode::Kana;
            IMEState::set_input_mode(InputMode::Kana)?;
            let already_open = self.open_close.is_open();
            self.set_open_compartment(true)?;
            if mode_changed && already_open {
                self.notify_mode_icon();
            }
            return Ok(());
        }

        if self.has_deferred_input()? {
            self.queue_ime_close_after_input()?;
            return Ok(());
        }
        self.commit_and_close_ime()
    }

    pub(crate) fn commit_and_close_ime(&self) -> Result<()> {
        self.stop_translation_mode();
        let service = self.borrow()?;
        let current = service.borrow_composition()?;
        let Some(composition) = current.tip_composition.clone() else {
            drop(current);
            drop(service);
            return self.set_open_compartment(false);
        };
        let context = service.context::<windows::Win32::UI::TextServices::ITfContext>()?;
        let preview = current.preview.clone();
        let suffix = current.suffix.clone();
        let raw_input = current.raw_input.clone();
        let generation = service.mode_switch_generation;
        let tid = service.tid;
        let this = service.this::<ITfTextInputProcessor>()?;
        drop(current);
        drop(service);
        let commit = close_composition_callback(composition.clone(), context.clone(), false);
        let destination = context.clone();
        request_write_edit_session(
            tid,
            context,
            Rc::new(move |cookie| {
                let factory = unsafe { this.as_impl() };
                if !factory.is_current_mode_switch_request(generation, &destination, &composition) {
                    return Ok(());
                }
                {
                    let service = factory.borrow()?;
                    let current = service.borrow_composition()?;
                    if current.preview != preview
                        || current.suffix != suffix
                        || current.raw_input != raw_input
                    {
                        return Ok(());
                    }
                }
                commit(cookie)?;
                factory.handle_external_composition_terminated(Some(&composition));
                if factory.borrow()?.mode_switch_generation == generation {
                    factory.set_open_compartment(false)?;
                }
                Ok(())
            }),
        )
    }
}

impl ITfCompartmentEventSink_Impl for TextServiceFactory_Impl {
    #[macros::anyhow]
    fn OnChange(&self, guid: *const GUID) -> Result<()> {
        if crate::globals::is_process_shutting_down() {
            return Ok(());
        }
        if unsafe { guid.as_ref() } == Some(&GUID_COMPARTMENT_KEYBOARD_OPENCLOSE) {
            if let Ok(mut service) = self.borrow_mut() {
                service.invalidate_mode_switch_requests();
            }
            self.clear_tracked_modifier_key_state();
            self.notify_mode_icon();
        }
        Ok(())
    }
}
