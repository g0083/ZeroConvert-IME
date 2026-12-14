// COM class-object lookup adapted from sweet-ime crates/tsf/src/lib.rs.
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

mod engine;
mod extension;
mod globals;
mod launcher_control;
mod macros;
mod register;
mod trace;
mod tracing_chrome;
mod tsf;

use std::ffi::c_void;

use globals::{DllModule, GUID_TEXT_SERVICE};
use register::{CLSIDMgr, CategoryMgr, ProfileMgr};
use tsf::factory::ClassFactory;
use windows::{
    core::{Interface as _, GUID, HRESULT},
    Win32::{
        Foundation::{CLASS_E_CLASSNOTAVAILABLE, E_POINTER, E_UNEXPECTED, HMODULE, S_FALSE},
        System::{
            Com::IClassFactory, LibraryLoader::DisableThreadLibraryCalls, Ole::SELFREG_E_CLASS,
            SystemServices::DLL_PROCESS_ATTACH,
        },
    },
};
// -- Dll Export Functions --
// The IME DLL needs to implement the following four functions to operate as a COM server.

#[no_mangle]
pub extern "system" fn DllMain(
    hinst: HMODULE,
    fdw_reason: u32,
    _lpv_reserved: *mut c_void,
) -> bool {
    if fdw_reason == DLL_PROCESS_ATTACH {
        DllModule::set_module_handle(hinst);
        // This may fail when static TLS is active. Thread notifications are
        // already no-ops, so failure does not affect correctness.
        let _ = unsafe { DisableThreadLibraryCalls(hinst) };
    }

    // Process detach is deliberately a no-op. Cleanup that can lock, allocate,
    // or panic must never run while the loader lock is held.

    true
}

#[no_mangle]
/// # Safety
/// This function uses raw pointers
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = std::ptr::null_mut();
    if globals::is_process_shutting_down() {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    tracing::debug!("DllGetClassObject");
    if rclsid.is_null() || riid.is_null() {
        return E_POINTER;
    }
    if *rclsid != GUID_TEXT_SERVICE {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    if DllModule::initialize().is_err() {
        return E_UNEXPECTED;
    }
    IClassFactory::from(ClassFactory).query(riid, ppv)
}

#[no_mangle]
pub extern "system" fn DllRegisterServer() -> HRESULT {
    // Register the CLSID of the TextService
    // Called when the DLL is registered using regsvr32
    tracing::debug!("DllRegisterServer");

    let result: anyhow::Result<()> = (|| {
        let dll_path = DllModule::get_path()?;

        ProfileMgr::register(&dll_path)?;
        CLSIDMgr::register(&dll_path)?;
        CategoryMgr::register()?;

        Ok(())
    })();

    // to show the error, SELFREG_E_CLASS is needed
    check_err!(result, SELFREG_E_CLASS)
}

#[no_mangle]
pub extern "system" fn DllUnregisterServer() -> HRESULT {
    // Unregister the CLSID of the TextService
    // Called when the DLL is unregistered using regsvr32
    tracing::debug!("DllUnregisterServer");

    let result: anyhow::Result<()> = (|| {
        ProfileMgr::unregister()?;
        CLSIDMgr::unregister()?;
        CategoryMgr::unregister()?;

        Ok(())
    })();

    check_err!(result, SELFREG_E_CLASS)
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    // let result: anyhow::Result<HRESULT> = (|| {
    //     let dll_instance = DllModule::get()?;
    //     if dll_instance.can_unload() {
    //         Ok(S_OK)
    //     } else {
    //         Ok(S_FALSE)
    //     }
    // })();

    // if let Ok(hr) = result {
    //     hr
    // } else {
    //     E_FAIL
    // }

    // For now, always return S_FALSE
    // This is a temporary solution until I implement the can_unload logic
    // I need to check if all the COM objects are released

    S_FALSE
}
