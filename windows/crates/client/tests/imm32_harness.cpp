// Standalone x86/x64 console host. Invoke once per DLL and document condition.
// The activation manifest redirects the existing TIP CLSID in this process only.
#include <windows.h>
#include <msctf.h>
#include <ctfutb.h>
#include <imm.h>
#include <wrl/client.h>
#include <wrl/implements.h>
#include <cstdio>
#include <cwchar>

using Microsoft::WRL::ComPtr;

static GUID parse(const wchar_t* text) {
    GUID guid{};
    CLSIDFromString(text, &guid);
    return guid;
}

static HMODULE implementation_module(IUnknown* object) {
    HMODULE module = nullptr;
    if (object) {
        auto address = (*reinterpret_cast<void***>(object))[0];
        GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS |
                           GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                           reinterpret_cast<LPCWSTR>(address), &module);
    }
    return module;
}

#define REQUIRE(call) do { HRESULT hr_ = (call); if (FAILED(hr_)) { \
    printf("SETUP %s HRESULT=%08lX\n", #call, hr_); return 2; } } while (0)

template<class T> static bool exposes(IUnknown* object, const char* name) {
    ComPtr<T> iface;
    auto hr = object->QueryInterface(IID_PPV_ARGS(&iface));
    printf("QI %s %08lX ptr=%d\n", name, hr, !!iface);
    return hr == S_OK && iface;
}

static int open_value(ITfCompartment* slot) {
    VARIANT value{};
    HRESULT hr = slot->GetValue(&value);
    int result = hr == S_OK && value.vt == VT_I4 ? value.lVal : -1;
    VariantClear(&value);
    return result;
}

class Observer final : public Microsoft::WRL::RuntimeClass<
    Microsoft::WRL::RuntimeClassFlags<Microsoft::WRL::ClassicCom>, ITfCompartmentEventSink> {
public:
    ULONG changes = 0;
    HRESULT STDMETHODCALLTYPE OnChange(REFGUID guid) override {
        if (guid == GUID_COMPARTMENT_KEYBOARD_OPENCLOSE) ++changes;
        return S_OK;
    }
};

static bool seed(ITfCompartment* slot, TfClientId writer, LONG value) {
    VARIANT v{};
    v.vt = VT_I4;
    v.lVal = value;
    return SUCCEEDED(slot->SetValue(writer, &v)) && open_value(slot) == value;
}

static int reservation(ITfKeystrokeMgr* keys, GUID key, UINT vk) {
    TF_PRESERVEDKEY chord{vk, 0};
    BOOL yes = FALSE;
    HRESULT hr = keys->IsPreservedKey(key, &chord, &yes);
    printf("reservation %02X hr=%08lX registered=%d\n", vk, hr, yes);
    if (hr != S_OK && hr != S_FALSE) return -1;
    return yes ? 1 : 0;
}

static bool result(const char* label, bool passed) {
    printf("%s %s\n", passed ? "PASS" : "FAIL", label);
    return passed;
}

// One fresh apartment per initial condition. Block automatic TIP activation until
// the host's HWND, HIMC and TSF document state have been established.
static int initial_activation(ITfThreadMgrEx* tm, ITfTextInputProcessor* tip,
                              REFCLSID cls, const wchar_t* mode) {
    const bool unset = !wcscmp(mode, L"unset");
    const bool stale = !wcscmp(mode, L"stale");
    const bool document = !wcscmp(mode, L"document-open");
    const bool supplied = !unset && !stale;
    const bool open = !wcscmp(mode, L"himc-open") || document;
    TfClientId client = 0, tid = 0;
    REQUIRE(tm->ActivateEx(&client, TF_TMAE_NOACTIVATETIP | TF_TMAE_NOACTIVATEKEYBOARDLAYOUT));
    ComPtr<ITfClientId> ids;
    REQUIRE(tm->QueryInterface(IID_PPV_ARGS(&ids)));
    REQUIRE(ids->GetClientId(cls, &tid));
    ComPtr<ITfCompartmentMgr> cm;
    REQUIRE(tm->QueryInterface(IID_PPV_ARGS(&cm)));
    ComPtr<ITfCompartment> slot;
    REQUIRE(cm->GetCompartment(GUID_COMPARTMENT_KEYBOARD_OPENCLOSE, &slot));

    HWND endpoint = nullptr;
    HIMC himc = nullptr, previous = nullptr;
    if (supplied) {
        endpoint = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, L"STATIC", nullptr, WS_POPUP,
                                   0, 0, 0, 0, nullptr, nullptr, nullptr, nullptr);
        if (!endpoint || IsWindowVisible(endpoint)) return 2;
        himc = ImmCreateContext();
        if (!himc) return 2;
        previous = ImmAssociateContext(endpoint, himc);
        SetFocus(endpoint);
        if (!result("hidden host focus", GetFocus() == endpoint)) return 2;
    }
    ComPtr<ITfDocumentMgr> doc;
    ComPtr<ITfContext> ctx;
    if (document) {
        REQUIRE(tm->CreateDocumentMgr(&doc));
        TfEditCookie ec = 0;
        REQUIRE(doc->CreateContext(client, 0, nullptr, &ctx, &ec));
        REQUIRE(doc->Push(ctx.Get()));
    }
    REQUIRE(tm->SetFocus(doc.Get()));
    if (supplied && !ImmSetOpenStatus(himc, open)) return 2;
    if (stale && !seed(slot.Get(), client, 1)) return 2;
    ComPtr<ITfDocumentMgr> selected;
    REQUIRE(tm->GetFocus(&selected));
    ComPtr<ITfContext> top;
    if (selected) REQUIRE(selected->GetTop(&top));
    HWND focused = GetFocus();
    HIMC actual = focused ? ImmGetContext(focused) : nullptr;
    const int before = actual ? !!ImmGetOpenStatus(actual) : -1;
    if (actual) ImmReleaseContext(focused, actual);
    VARIANT v{};
    REQUIRE(slot->GetValue(&v));
    const bool empty = v.vt == VT_EMPTY;
    VariantClear(&v);
    printf("before TIP context=%d associated=%d HIMC=%d slot=%d empty=%d\n",
           !!top, actual != nullptr, before, open_value(slot.Get()), empty);
    if (!result("initial host condition", top.Get() == ctx.Get() && actual == himc &&
                (!supplied || (focused == endpoint && before == open)) &&
                (!unset || empty))) return 2;
    REQUIRE(tip->Activate(tm, tid));
    const int value = open_value(slot.Get());
    const int after = himc ? !!ImmGetOpenStatus(himc) : -1;
    printf("after TIP slot=%d HIMC=%d\n", value, after);
    bool ok = result("initial compartment", value == (open && !document));
    if (supplied && !document) ok &= result("host HIMC preserved", before == after);
    REQUIRE(tip->Deactivate());
    puts("PASS initial TIP deactivated");
    if (document) {
        REQUIRE(tm->SetFocus(nullptr));
        REQUIRE(doc->Pop(TF_POPF_ALL));
    }
    if (endpoint) {
        SetFocus(nullptr);
        ImmAssociateContext(endpoint, previous);
        ImmDestroyContext(himc);
        DestroyWindow(endpoint);
    }
    REQUIRE(tm->Deactivate());
    puts("PASS initial thread manager deactivated");
    return ok ? 0 : 8;
}

int wmain(int argc, wchar_t** argv) {
    setvbuf(stdout, nullptr, _IONBF, 0);
    if (argc != 4) return 1;
    bool initial_case = !wcscmp(argv[3], L"unset") || !wcscmp(argv[3], L"stale") ||
                   !wcscmp(argv[3], L"himc-closed") || !wcscmp(argv[3], L"himc-open") ||
                   !wcscmp(argv[3], L"document-open");
    if (!initial_case && wcscmp(argv[3], L"absent") && wcscmp(argv[3], L"present")) return 1;
    bool with_document = !wcscmp(argv[3], L"present");
    ACTCTXW act{};
    act.cbSize = sizeof(act);
    act.lpSource = argv[1];
    HANDLE activation = CreateActCtxW(&act);
    ULONG_PTR token = 0;
    if (activation == INVALID_HANDLE_VALUE || !ActivateActCtx(activation, &token)) return 2;
    REQUIRE(CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED));
    GUID cls = parse(L"{FFDEFE79-2FC2-11EF-B16B-94E70B2C378C}");

    // Verify both COM class lookup and the identity of the TSF-activated service.
    ComPtr<ITfTextInputProcessor> probe;
    REQUIRE(CoCreateInstance(cls, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&probe)));
    HMODULE target = implementation_module(probe.Get());
    wchar_t path[32768]{};
    if (!target || !GetModuleFileNameW(target, path, _countof(path)) || _wcsicmp(path, argv[2])) return 2;
    printf("COM target=%ls\n", path);

    ComPtr<ITfThreadMgrEx> tm;
    REQUIRE(CoCreateInstance(CLSID_TF_ThreadMgr, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&tm)));
    if (initial_case) {
        int status = initial_activation(tm.Get(), probe.Get(), cls, argv[3]);
        probe.Reset();
        tm.Reset();
        CoUninitialize();
        puts("initial apartment closed");
        DeactivateActCtx(0, token);
        ReleaseActCtx(activation);
        return status;
    }
    probe.Reset();
    TfClientId client = 0;
    REQUIRE(tm->ActivateEx(&client, 0));
    bool ok = exposes<ITfSource>(tm.Get(), "thread.Source");
    ok &= exposes<ITfSourceSingle>(tm.Get(), "thread.SourceSingle");
    ok &= exposes<ITfLangBarItemMgr>(tm.Get(), "thread.LangBarItemMgr");
    ok &= !exposes<ITfContext>(tm.Get(), "thread.Context");
    ok &= !exposes<ITextStoreACP>(tm.Get(), "thread.TextStoreACP");
    ComPtr<ITfFunctionProvider> provider;
    REQUIRE(tm->GetFunctionProvider(cls, &provider));
    ComPtr<ITfKeyEventSink> sink;
    REQUIRE(provider.As(&sink));
    ComPtr<ITfKeystrokeMgr> keys;
    REQUIRE(tm.As(&keys));
    GUID fg{};
    HRESULT f = keys->GetForeground(&fg);
    if (!result("activated private TIP", f == S_OK && fg == cls &&
                implementation_module(provider.Get()) == target && implementation_module(sink.Get()) == target &&
                !GetModuleHandleW(L"azookey.dll") && !GetModuleHandleW(L"azookey32.dll"))) return 2;

    // This HIMC belongs only to the harness. Do not synthesize mirroring to the TSF slot.
    // A non-visible, non-activating HWND gives IMM an ordinary window association.
    HWND endpoint = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, L"STATIC", nullptr,
                                    WS_POPUP, 0, 0, 0, 0, nullptr, nullptr, nullptr, nullptr);
    if (!endpoint) return 2;
    HIMC himc = ImmCreateContext();
    if (!himc) return 2;
    HIMC previous = ImmAssociateContext(endpoint, himc);
    HIMC associated = ImmGetContext(endpoint);
    printf("IMM hidden endpoint associated=%d layout=%p imeWindow=%d\n", associated==himc,
           GetKeyboardLayout(0), !!ImmGetDefaultIMEWnd(endpoint));
    if (associated) ImmReleaseContext(endpoint, associated);
    if (associated!=himc) return 2;

    ComPtr<ITfDocumentMgr> doc;
    ComPtr<ITfContext> ctx;
    if (with_document) {
        REQUIRE(tm->CreateDocumentMgr(&doc));
        TfEditCookie ec = 0;
        REQUIRE(doc->CreateContext(client, 0, nullptr, &ctx, &ec));
        REQUIRE(doc->Push(ctx.Get()));
        REQUIRE(tm->SetFocus(doc.Get())); // TSF document focus, no HWND or GUI interaction.
    }
    ComPtr<ITfDocumentMgr> selected;
    HRESULT focus = tm->GetFocus(&selected);
    ComPtr<ITfContext> top;
    if (selected) REQUIRE(selected->GetTop(&top));
    printf("GetFocus=%08lX document=%d context=%d\n", focus, !!selected, !!top);
    if (with_document ? (focus != S_OK || !ctx || top.Get() != ctx.Get()) :
                        (focus != S_FALSE || selected || top)) return 2;

    ComPtr<ITfCompartmentMgr> cm;
    REQUIRE(tm.As(&cm));
    ComPtr<ITfCompartment> slot;
    REQUIRE(cm->GetCompartment(GUID_COMPARTMENT_KEYBOARD_OPENCLOSE, &slot));
    printf("slot after activation=%d\n", open_value(slot.Get()));
    ComPtr<ITfSource> source;
    REQUIRE(slot.As(&source));
    auto watcher = Microsoft::WRL::Make<Observer>();
    if (!watcher) return 2;
    DWORD cookie = TF_INVALID_COOKIE;
    REQUIRE(source->AdviseSink(__uuidof(ITfCompartmentEventSink), watcher.Get(), &cookie));

    GUID on = parse(L"{5444154B-BE39-42B0-BDA3-30E6D4BC8716}");
    const UINT switches[] = {VK_NONCONVERT, VK_CONVERT, VK_IME_OFF, VK_IME_ON};
    for (auto vk : switches) {
        GUID key = on;
        key.Data4[7] = static_cast<BYTE>(vk);
        if (reservation(keys.Get(), key, vk) < 0) return 2;
    }

    // Separate seeds avoid crediting a no-op and allow the remaining cases to run on an old DLL.
    if (!seed(slot.Get(), client, 1)) return 2;
    ULONG count = watcher->changes;
    BOOL test = FALSE, taken = FALSE;
    HRESULT test_hr = sink->OnTestKeyDown(top.Get(), VK_NONCONVERT, 0, &test);
    bool unchanged = open_value(slot.Get()) == 1 && watcher->changes == count;
    HRESULT down = test ? sink->OnKeyDown(top.Get(), VK_NONCONVERT, 0, &taken) : S_FALSE;
    printf("ordinary off test=%08lX:%d dispatched=%d handle=%08lX:%d slot=%d notices=%lu\n",
           test_hr, test, !!test, down, taken, open_value(slot.Get()), watcher->changes-count);
    ok &= result("ordinary OFF", test_hr==S_OK && unchanged && test && down==S_OK && taken &&
                 open_value(slot.Get())==0 && !ImmGetOpenStatus(himc) && watcher->changes>count);

    printf("ordinary OFF observed HIMC=%d\n",!!ImmGetOpenStatus(himc));
    if (!seed(slot.Get(), client, 0)) return 2;
    count = watcher->changes;
    BOOL letter = TRUE;
    HRESULT a = sink->OnTestKeyDown(top.Get(), 'A', 0, &letter);
    printf("closed A test=%08lX:%d slot=%d notices=%lu\n", a, letter, open_value(slot.Get()), watcher->changes-count);
    ok &= result("closed A passed through", a==S_OK && !letter && open_value(slot.Get())==0 && watcher->changes==count);

    int on_registered = reservation(keys.Get(), on, VK_IME_ON);
    if (on_registered < 0) return 2;
    count = watcher->changes;
    taken = FALSE;
    HRESULT ph = on_registered ? sink->OnPreservedKey(top.Get(), on, &taken) : S_FALSE;
    if (on_registered) printf("preserved on callback=%08lX:%d slot=%d notices=%lu\n",ph,taken,open_value(slot.Get()),watcher->changes-count);
    else puts("preserved ON not dispatched: unregistered");
    ok &= result("preserved ON",ph==S_OK && taken && open_value(slot.Get())==1 && ImmGetOpenStatus(himc) && watcher->changes>count);
    printf("preserved ON observed HIMC=%d\n",!!ImmGetOpenStatus(himc));
    // Test the reverse directions independently, even when the previous command was rejected.
    if (!seed(slot.Get(), client, 0)) return 2;
    test = taken = FALSE;
    count = watcher->changes;
    test_hr = sink->OnTestKeyDown(top.Get(), VK_CONVERT, 0, &test);
    unchanged = open_value(slot.Get())==0 && watcher->changes==count;
    down = test ? sink->OnKeyDown(top.Get(), VK_CONVERT, 0, &taken) : S_FALSE;
    ok &= result("ordinary ON", test_hr==S_OK && unchanged && test && down==S_OK && taken &&
                 open_value(slot.Get())==1 && ImmGetOpenStatus(himc) && watcher->changes>count);
    GUID off = on;
    off.Data4[7] = VK_IME_OFF;
    int off_registered = reservation(keys.Get(), off, VK_IME_OFF);
    if (off_registered < 0 || !seed(slot.Get(), client, 1)) return 2;
    taken = FALSE;
    count = watcher->changes;
    ph = off_registered ? sink->OnPreservedKey(top.Get(), off, &taken) : S_FALSE;
    if (!off_registered) puts("preserved OFF not dispatched: unregistered");
    ok &= result("preserved OFF", ph==S_OK && taken && open_value(slot.Get())==0 && !ImmGetOpenStatus(himc) && watcher->changes>count);
    if (with_document) {
        if (!seed(slot.Get(), client, 0)) return 2;
        taken = FALSE;
        HRESULT sim = keys->SimulatePreservedKey(top.Get(), on, &taken);
        printf("OS SimulatePreservedKey=%08lX:%d slot=%d\n",sim,taken,open_value(slot.Get()));
        ok &= result("OS preserved ON",sim==S_OK && taken && open_value(slot.Get())==1);
        if (!seed(slot.Get(), client, 1)) return 2;
        taken = FALSE;
        sim = keys->SimulatePreservedKey(top.Get(), off, &taken);
        ok &= result("OS preserved OFF",sim==S_OK && taken && open_value(slot.Get())==0);
    }

    BOOL initial = ImmGetOpenStatus(himc);
    BOOL change = ImmSetOpenStatus(himc, !initial);
    BOOL next = ImmGetOpenStatus(himc);
    int slot_at_set = open_value(slot.Get());
    BOOL restored = ImmSetOpenStatus(himc, initial);
    printf("private HIMC initial=%d set=%d read=%d slotAtSet=%d restored=%d slotAfterRestore=%d\n",
           !!initial,!!change,!!next,slot_at_set,!!restored,open_value(slot.Get()));
    ok &= result("private HIMC round trip",change && next!=initial && slot_at_set==!!next && restored &&
                 !!ImmGetOpenStatus(himc)==!!initial && open_value(slot.Get())==!!initial);
    REQUIRE(source->UnadviseSink(cookie));
    ImmAssociateContext(endpoint, previous);
    ImmDestroyContext(himc);
    DestroyWindow(endpoint);


    if (with_document) {
        REQUIRE(tm->SetFocus(nullptr));
        REQUIRE(doc->Pop(TF_POPF_ALL));
    }
    top.Reset(); selected.Reset(); ctx.Reset(); doc.Reset();
    ComPtr<ITfTextInputProcessor> tip;
    REQUIRE(provider.As(&tip));
    HRESULT end = tip->Deactivate(); // The HRESULT of the TIP itself.
    sink.Reset(); provider.Reset(); tip.Reset();
    GUID after{};
    HRESULT after_hr = keys->GetForeground(&after);
    printf("Deactivate=%08lX foregroundAfter=%08lX stillTarget=%d\n",end,after_hr,after==cls);
    bool keys_gone = true;
    for (auto vk : switches) {
        GUID key = on; key.Data4[7] = static_cast<BYTE>(vk);
        keys_gone &= reservation(keys.Get(), key, vk)==0;
    }
    ok &= result("deactivated and unregistered",end==S_OK && (after_hr==S_FALSE || (after_hr==S_OK && after!=cls)) && keys_gone);
    HRESULT manager_end = tm->Deactivate();
    ok &= result("thread manager deactivated", SUCCEEDED(manager_end));
    keys.Reset(); source.Reset(); slot.Reset(); cm.Reset(); tm.Reset();
    CoUninitialize();
    DeactivateActCtx(0, token);
    ReleaseActCtx(activation);
    return ok ? 0 : 8;
}
