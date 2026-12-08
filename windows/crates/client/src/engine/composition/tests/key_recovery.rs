use std::{
    cell::Cell,
    rc::Rc,
    sync::Mutex,
    time::{Duration, Instant},
};

use super::*;
use crate::{
    engine::{
        client_action::ClientAction,
        input_mode::InputMode,
        ipc_service::IPCService,
        state::{AppConfigSnapshot, IMEState},
    },
    tsf::factory::TextServiceFactory,
};
use windows::{
    core::{AsImpl, Interface},
    Win32::{
        UI::Input::KeyboardAndMouse::{GetKeyboardState, SetKeyboardState},
        UI::TextServices::{ITfKeyEventSink, ITfTextInputProcessor},
    },
};

#[path = "open_close_document.rs"]
mod open_close_document;

#[path = "key_recovery_context.rs"]
mod test_context;

static TEST_LOCK: Mutex<()> = Mutex::new(());

struct RestoreConfigSnapshot(Option<AppConfigSnapshot>);

impl RestoreConfigSnapshot {
    fn with_reconversion_key(key: shared::ReconversionKey) -> Self {
        let restore =
            Self(IMEState::swap_app_config_snapshot_for_test(None).expect("save config snapshot"));
        let configured = IMEState::app_config_snapshot()
            .expect("app config snapshot")
            .with_reconversion_key_for_test(key);
        IMEState::swap_app_config_snapshot_for_test(Some(configured)).expect("install test config");
        restore
    }

    fn with_toggle_key_behavior(behavior: shared::ToggleKeyBehavior) -> Self {
        let restore =
            Self(IMEState::swap_app_config_snapshot_for_test(None).expect("save config snapshot"));
        let configured = IMEState::app_config_snapshot()
            .expect("app config snapshot")
            .with_toggle_key_behavior_for_test(behavior);
        IMEState::swap_app_config_snapshot_for_test(Some(configured)).expect("install test config");
        restore
    }

    fn with_initial_ime_open(open: bool) -> Self {
        let restore =
            Self(IMEState::swap_app_config_snapshot_for_test(None).expect("save config snapshot"));
        let configured = IMEState::app_config_snapshot()
            .expect("app config snapshot")
            .with_initial_ime_open_for_test(open);
        IMEState::swap_app_config_snapshot_for_test(Some(configured)).expect("install test config");
        restore
    }
}

impl Drop for RestoreConfigSnapshot {
    fn drop(&mut self) {
        let _ = IMEState::swap_app_config_snapshot_for_test(self.0.take());
    }
}

struct RestoreGlobals {
    ipc_service: Option<IPCService>,
    input_mode: InputMode,
    keyboard_disabled: bool,
    keyboard_state: [u8; 256],
}

impl RestoreGlobals {
    fn new() -> Self {
        let state = IMEState::get().expect("IME state");
        let mut keyboard_state = [0; 256];
        unsafe { GetKeyboardState(&mut keyboard_state).expect("read keyboard state") };
        let restore = Self {
            ipc_service: state.ipc_service.clone(),
            input_mode: state.input_mode.clone(),
            keyboard_disabled: state.keyboard_disabled,
            keyboard_state,
        };
        drop(state);
        IMEState::set_ipc_service(IPCService::recovery_for_test(true)).expect("IPC fixture");
        IMEState::set_input_mode(InputMode::Kana).expect("Kana mode");
        unsafe { SetKeyboardState(&[0; 256]).expect("clear keyboard state") };
        restore
    }
}

impl Drop for RestoreGlobals {
    fn drop(&mut self) {
        if let Ok(mut state) = IMEState::get() {
            state.ipc_service = self.ipc_service.take();
            state.input_mode = self.input_mode.clone();
            state.keyboard_disabled = self.keyboard_disabled;
        }
        unsafe { SetKeyboardState(&self.keyboard_state).expect("restore keyboard state") };
    }
}

fn snapshot(factory: &TextServiceFactory) -> Composition {
    let service = factory.borrow().expect("text service");
    let composition = service.borrow_composition().expect("composition").clone();
    composition
}

fn assert_unchanged(factory: &TextServiceFactory, before: &Composition) {
    let after = snapshot(factory);
    assert_eq!(after.deferred_actions, before.deferred_actions);
    assert_eq!(after.deferred_inputs, before.deferred_inputs);
    assert_eq!(after.deferred_projection, before.deferred_projection);
    assert_eq!(after.raw_input, before.raw_input);
    assert_eq!(after.state, before.state);
    assert_eq!(after.temporary_latin, before.temporary_latin);
    assert_eq!(
        after.temporary_latin_shift_pending,
        before.temporary_latin_shift_pending
    );
}

fn seed_composition(factory: &TextServiceFactory, state: CompositionState, temporary_latin: bool) {
    let service = factory.borrow().expect("text service");
    let mut composition = service.borrow_mut_composition().expect("composition");
    *composition = Composition {
        state,
        temporary_latin,
        deferred_actions: vec![DeferredClientAction {
            action: ClientAction::StartComposition,
            transition: CompositionState::Composing,
        }],
        ..Composition::default()
    };
}

fn queued_actions(factory: &TextServiceFactory) -> Vec<Vec<ClientAction>> {
    snapshot(factory)
        .deferred_inputs
        .iter()
        .filter_map(|event| match event {
            DeferredInputEvent::Actions(actions) => {
                Some(actions.iter().map(|entry| entry.action.clone()).collect())
            }
            DeferredInputEvent::User { .. } | DeferredInputEvent::CloseIme => None,
        })
        .collect()
}

fn disabled_context_observed(factory: &TextServiceFactory) -> bool {
    factory
        .borrow()
        .expect("text service")
        .disabled_context_observed
}

fn fake_replay(
    factory: &TextServiceFactory,
    operations: &mut Vec<ClientAction>,
    raw_input: &mut String,
    committed: &mut Vec<String>,
) -> anyhow::Result<()> {
    let mut first_execute = true;
    factory.replay_deferred_user_actions(|actions, transition, _| {
        let composition = snapshot(factory);
        let mut transition = transition;
        if first_execute {
            first_execute = false;
            if let Some(last) = composition.deferred_actions.last() {
                transition = last.transition.clone();
            }
            operations.extend(
                composition
                    .deferred_actions
                    .iter()
                    .map(|entry| entry.action.clone()),
            );
            let service = factory.borrow()?;
            service.borrow_mut_composition()?.deferred_actions.clear();
        } else {
            operations.extend_from_slice(actions);
        }
        for action in actions {
            match action {
                ClientAction::AppendText(text) => raw_input.push_str(text),
                ClientAction::RemoveText => {
                    raw_input.pop();
                }
                ClientAction::EndComposition => {
                    committed.push(raw_input.clone());
                    raw_input.clear();
                }
                _ => {}
            }
        }
        let service = factory.borrow()?;
        let mut composition = service.borrow_mut_composition()?;
        composition.state = transition;
        composition.raw_input.clone_from(raw_input);
        Ok(())
    })
}

// An unfocused document provides a real, isolated TSF compartment. It does
// not change the desktop thread manager or the installed input method.
struct TestApartment;
impl Drop for TestApartment {
    fn drop(&mut self) {
        unsafe { windows::Win32::System::Com::CoUninitialize() }
    }
}
struct TestOpenClose {
    slot: windows::Win32::UI::TextServices::ITfCompartment,
    tid: u32,
    processor: ITfTextInputProcessor,
    _document: windows::Win32::UI::TextServices::ITfDocumentMgr,
    _manager: windows::Win32::UI::TextServices::ITfThreadMgr,
    _apartment: TestApartment,
}

impl TestOpenClose {
    fn attach(processor: &ITfTextInputProcessor, initial: Option<bool>) -> anyhow::Result<Self> {
        use windows::{
            core::VARIANT,
            Win32::{
                System::Com::{
                    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER,
                    COINIT_APARTMENTTHREADED,
                },
                UI::TextServices::{
                    CLSID_TF_ThreadMgr, ITfClientId, ITfCompartmentMgr, ITfThreadMgr,
                    GUID_COMPARTMENT_KEYBOARD_OPENCLOSE,
                },
            },
        };
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let apartment = TestApartment;
            let tm: ITfThreadMgr =
                CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER)?;
            let tid = tm
                .cast::<ITfClientId>()?
                .GetClientId(&crate::globals::GUID_TEXT_SERVICE)?;
            let doc = tm.CreateDocumentMgr()?;
            let slot = doc
                .cast::<ITfCompartmentMgr>()?
                .GetCompartment(&GUID_COMPARTMENT_KEYBOARD_OPENCLOSE)?;
            if let Some(open) = initial {
                slot.SetValue(tid, &VARIANT::from(i32::from(open)))?;
            }
            processor
                .as_impl()
                .subscribe_open_close(slot.clone(), tid, initial.unwrap_or(false))?;
            Ok(Self {
                slot,
                tid,
                processor: processor.clone(),
                _document: doc,
                _manager: tm,
                _apartment: apartment,
            })
        }
    }
}

impl Drop for TestOpenClose {
    fn drop(&mut self) {
        unsafe { self.processor.as_impl() }.open_close.unsubscribe();
    }
}

#[test]
fn pending_recovery_callbacks_replay_keys_once_and_preserve_shift_chords() {
    let _lock = TEST_LOCK.lock().unwrap();
    let _restore = RestoreGlobals::new();

    unsafe {
        let context = test_context::new(false);
        let processor =
            TextServiceFactory::create::<ITfTextInputProcessor>().expect("text service");
        let factory = processor.as_impl();
        let _keyboard = TestOpenClose::attach(&processor, Some(true)).expect("active TIP compartment");
        seed_composition(factory, CompositionState::None, false);
        let sink: ITfKeyEventSink = processor.cast().expect("key event sink");

        let start = Instant::now();
        for (index, (key, action)) in [
            (0x41, UserAction::Input('a')),
            (0x42, UserAction::Input('b')),
            (0x08, UserAction::Backspace),
            (0x0D, UserAction::Enter),
        ]
        .into_iter()
        .enumerate()
        {
            let before_test = snapshot(factory);
            let lparam = LPARAM(1 | (1 << 30));
            assert!(sink
                .OnTestKeyDown(Some(&context), WPARAM(key), lparam)
                .expect("test key")
                .as_bool());
            assert_unchanged(factory, &before_test);
            assert!(sink
                .OnKeyDown(Some(&context), WPARAM(key), lparam)
                .expect("handle key")
                .as_bool());
            let after = snapshot(factory);
            assert_eq!(after.deferred_actions.len(), 1);
            assert_eq!(after.deferred_inputs.len(), index + 1);
            let DeferredInputEvent::User { input, .. } = &after.deferred_inputs[index] else {
                panic!("expected user key event")
            };
            assert_eq!(input.action, action);
        }
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "callbacks blocked: {:?}",
            start.elapsed()
        );
        let ipc = IMEState::ipc_service().expect("IPC").expect("fixture");
        assert!(ipc.recovery_pending());
        assert!(!ipc.recovery_restart_ready());

        let (mut operations, mut raw_input, mut committed) =
            (Vec::new(), String::new(), Vec::new());
        fake_replay(factory, &mut operations, &mut raw_input, &mut committed).expect("fake replay");
        assert_eq!(
            operations,
            [
                ClientAction::StartComposition,
                ClientAction::AppendText("a".into()),
                ClientAction::AppendText("b".into()),
                ClientAction::RemoveText,
                ClientAction::CommitLearning {
                    scope: LearningCommitScope::Composition,
                    kind: LearningCommitKind::Normal,
                    was_temporary_latin: false,
                    explicit_selection: false,
                },
                ClientAction::EndComposition,
            ]
        );
        assert_eq!(committed, ["a"]);
        assert!(raw_input.is_empty());
        assert!(!factory.has_deferred_input().expect("drained queue"));
        let final_composition = snapshot(factory);
        assert_eq!(final_composition.state, CompositionState::None);
        assert!(final_composition.deferred_projection.is_none());
        let count = operations.len();
        fake_replay(factory, &mut operations, &mut raw_input, &mut committed)
            .expect("second replay");
        assert_eq!(operations.len(), count);

        // A ready restart must claim even an unowned key so replay can precede it.
        ipc.complete_restart_for_test();
        seed_composition(factory, CompositionState::None, false);
        let before_failed_replay_test = snapshot(factory);
        assert!(sink
            .OnTestKeyDown(Some(&context), WPARAM(0x41), LPARAM(0))
            .expect("test key before failed reconstruction")
            .as_bool());
        assert_unchanged(factory, &before_failed_replay_test);
        assert!(sink
            .OnKeyDown(Some(&context), WPARAM(0x41), LPARAM(0))
            .expect("preserve key after failed reconstruction")
            .as_bool());
        let preserved = snapshot(factory);
        assert_eq!(
            preserved.deferred_actions,
            before_failed_replay_test.deferred_actions
        );
        assert_eq!(preserved.deferred_inputs.len(), 1);
        let DeferredInputEvent::User { input, .. } = &preserved.deferred_inputs[0] else {
            panic!("the callback should preserve one physical key")
        };
        assert_eq!(input.action, UserAction::Input('a'));
        assert!(ipc.recovery_pending());
        assert!(ipc.recovery_restart_ready());

        seed_composition(factory, CompositionState::None, false);
        assert!(factory.deferred_input_ready().expect("ready queue"));
        let before_ready_test = snapshot(factory);
        assert!(sink
            .OnTestKeyDown(Some(&context), WPARAM(0x71), LPARAM(0))
            .expect("ready F2 test")
            .as_bool());
        assert_unchanged(factory, &before_ready_test);
        fake_replay(factory, &mut operations, &mut raw_input, &mut committed)
            .expect("ready fake replay");
        assert!(!factory.has_deferred_input().expect("ready queue drained"));
        assert!(!sink
            .OnTestKeyDown(Some(&context), WPARAM(0x71), LPARAM(0))
            .expect("unowned F2 test")
            .as_bool());
        assert!(!sink
            .OnKeyDown(Some(&context), WPARAM(0x71), LPARAM(0))
            .expect("unowned F2 key")
            .as_bool());

        // Generation zero is healthy, not a stalled restart. Exercise the real
        // Handle replay path with a local action that needs neither a host edit nor RPC.
        IMEState::set_ipc_service(IPCService::recovery_for_test(false))
            .expect("healthy IPC fixture");
        {
            let service = factory.borrow().expect("text service");
            let mut composition = service.borrow_mut_composition().expect("composition");
            *composition = Composition {
                temporary_latin: true,
                deferred_actions: vec![DeferredClientAction {
                    action: ClientAction::SetTemporaryLatin(false),
                    transition: CompositionState::None,
                }],
                ..Composition::default()
            };
        }
        assert!(factory
            .deferred_input_ready()
            .expect("healthy queue is ready"));
        assert!(sink
            .OnTestKeyDown(Some(&context), WPARAM(0x71), LPARAM(0))
            .expect("claim healthy replay")
            .as_bool());
        assert!(!sink
            .OnKeyDown(Some(&context), WPARAM(0x71), LPARAM(0))
            .expect("replay then pass F2 through")
            .as_bool());
        assert!(!factory
            .has_deferred_input()
            .expect("healthy replay drained"));
        assert!(!snapshot(factory).temporary_latin);

        {
            let _restore_config =
                RestoreConfigSnapshot::with_reconversion_key(shared::ReconversionKey::Convert);
            {
                let service = factory.borrow().expect("text service");
                let mut composition = service.borrow_mut_composition().expect("composition");
                *composition = Composition {
                    temporary_latin: true,
                    deferred_actions: vec![DeferredClientAction {
                        action: ClientAction::SetTemporaryLatin(false),
                        transition: CompositionState::None,
                    }],
                    ..Composition::default()
                };
            }
            let requests = Rc::new(Cell::new(0));
            let observer_processor = processor.clone();
            let observed_requests = requests.clone();
            let observer: Rc<dyn Fn()> = Rc::new(move || {
                let observed_factory = observer_processor.as_impl();
                assert!(!observed_factory.has_deferred_input().expect("queue state"));
                assert!(!snapshot(observed_factory).temporary_latin);
                observed_requests.set(observed_requests.get() + 1);
            });
            let probe_context = test_context::new_with_selection_probe(observer);
            let before_test = snapshot(factory);
            assert!(sink
                .OnTestKeyDown(Some(&probe_context), WPARAM(0x1C), LPARAM(0))
                .expect("test convert after queued work")
                .as_bool());
            assert_unchanged(factory, &before_test);
            assert_eq!(requests.get(), 0);

            assert!(!sink
                .OnKeyDown(Some(&probe_context), WPARAM(0x1C), LPARAM(0))
                .expect("drain then probe convert")
                .as_bool());
            assert_eq!(requests.get(), 1);
            assert!(!factory.has_deferred_input().expect("queue drained"));
            assert!(!snapshot(factory).temporary_latin);
            assert!(!IMEState::ipc_service()
                .expect("IPC state")
                .expect("healthy IPC")
                .recovery_pending());
        }

        // A disabled test is rejected, then the next enabled test claims cleanup.
        let mut state = IMEState::get().expect("IME state");
        state.ipc_service = None;
        state.keyboard_disabled = false;
        drop(state);
        let seed_mode_change = || {
            let service = factory.borrow().expect("text service");
            let mut composition = service.borrow_mut_composition().expect("composition");
            *composition = Composition {
                deferred_actions: vec![DeferredClientAction {
                    action: ClientAction::SetIMEMode(InputMode::Latin),
                    transition: CompositionState::None,
                }],
                ..Composition::default()
            };
        };
        let disabled_context = test_context::new(true);
        seed_mode_change();
        let before_disabled_test = snapshot(factory);
        assert!(!sink
            .OnTestKeyDown(Some(&disabled_context), WPARAM(0x41), LPARAM(0))
            .expect("disabled-host key test")
            .as_bool());
        assert_unchanged(factory, &before_disabled_test);
        assert!(disabled_context_observed(factory));
        let before_cleanup_test = snapshot(factory);
        assert!(sink
            .OnTestKeyDown(Some(&context), WPARAM(0x71), LPARAM(0))
            .expect("enabled F2 claims cleanup")
            .as_bool());
        assert_unchanged(factory, &before_cleanup_test);
        assert!(disabled_context_observed(factory));
        assert!(!sink
            .OnKeyDown(Some(&context), WPARAM(0x71), LPARAM(0))
            .expect("enabled F2 cleans stale composition")
            .as_bool());
        assert_eq!(IMEState::input_mode().expect("input mode"), InputMode::Kana);
        assert!(!factory
            .has_deferred_input()
            .expect("disabled work cancelled"));
        assert!(snapshot(factory).deferred_projection.is_none());
        assert!(!disabled_context_observed(factory));
        assert!(!sink
            .OnTestKeyDown(Some(&context), WPARAM(0x71), LPARAM(0))
            .expect("F2 after cleanup is unowned")
            .as_bool());

        // Disabled key-up also leaves cleanup for the next enabled TSF callback.
        seed_mode_change();
        let before_disabled_up = snapshot(factory);
        assert!(!sink
            .OnTestKeyUp(Some(&disabled_context), WPARAM(0x41), LPARAM(0))
            .expect("disabled key-up test")
            .as_bool());
        assert_unchanged(factory, &before_disabled_up);
        assert!(disabled_context_observed(factory));
        assert!(sink
            .OnTestKeyUp(Some(&context), WPARAM(0x41), LPARAM(0))
            .expect("enabled key-up claims cleanup")
            .as_bool());
        assert!(disabled_context_observed(factory));
        assert!(!sink
            .OnKeyUp(Some(&context), WPARAM(0x41), LPARAM(0))
            .expect("enabled key-up cleans stale composition")
            .as_bool());
        assert_eq!(IMEState::input_mode().expect("input mode"), InputMode::Kana);
        assert!(!factory
            .has_deferred_input()
            .expect("key-up cleanup drained"));
        assert!(snapshot(factory).deferred_projection.is_none());
        assert!(!disabled_context_observed(factory));

        // Direct Handle admission remains guarded independently of the rejected-Test path.
        seed_mode_change();
        // Avoid language-bar notification for this unactivated test service.
        IMEState::get().expect("IME state").keyboard_disabled = true;
        assert!(!sink
            .OnKeyDown(Some(&disabled_context), WPARAM(0x41), LPARAM(0))
            .expect("direct disabled-host handling")
            .as_bool());
        assert_eq!(IMEState::input_mode().expect("input mode"), InputMode::Kana);
        assert!(!factory
            .has_deferred_input()
            .expect("direct disabled work cancelled"));
        IMEState::get().expect("IME state").keyboard_disabled = false;

        IMEState::set_ipc_service(IPCService::recovery_for_test(true))
            .expect("pending IPC fixture");
        seed_composition(factory, CompositionState::Composing, true);
        let shift = WPARAM(0x10);
        let before_shift_test = snapshot(factory);
        assert!(sink
            .OnTestKeyDown(Some(&context), shift, LPARAM(0))
            .expect("test Shift")
            .as_bool());
        assert_unchanged(factory, &before_shift_test);
        assert!(sink
            .OnKeyDown(Some(&context), shift, LPARAM(0))
            .expect("handle Shift")
            .as_bool());
        assert_eq!(
            queued_actions(factory),
            [vec![ClientAction::SetTemporaryLatinShiftPending(true)]]
        );
        let before_chord_f2 = snapshot(factory);
        assert!(!sink
            .OnTestKeyDown(Some(&context), WPARAM(0x71), LPARAM(0))
            .expect("test F2 chord")
            .as_bool());
        assert_unchanged(factory, &before_chord_f2);
        let before_chord_up = snapshot(factory);
        assert!(sink
            .OnTestKeyUp(Some(&context), shift, LPARAM(0))
            .expect("test Shift-up")
            .as_bool());
        assert_unchanged(factory, &before_chord_up);
        assert!(sink
            .OnKeyUp(Some(&context), shift, LPARAM(0))
            .expect("handle chord Shift-up")
            .as_bool());
        assert_eq!(snapshot(factory).deferred_inputs.len(), 2);
        assert_eq!(
            queued_actions(factory).last().unwrap().as_slice(),
            &[ClientAction::SetTemporaryLatinShiftPending(false)]
        );

        seed_composition(factory, CompositionState::Composing, true);
        {
            let mut service = factory.borrow_mut().expect("text service");
            service.shift_key_down = false;
            service.shift_key_used_in_chord = false;
        }
        assert!(sink
            .OnTestKeyDown(Some(&context), shift, LPARAM(0))
            .expect("test Shift-only")
            .as_bool());
        assert!(sink
            .OnKeyDown(Some(&context), shift, LPARAM(0))
            .expect("handle Shift-only")
            .as_bool());
        assert_eq!(snapshot(factory).deferred_inputs.len(), 1);
        let before_shift_only_up = snapshot(factory);
        assert!(sink
            .OnTestKeyUp(Some(&context), shift, LPARAM(0))
            .expect("test Shift-only up")
            .as_bool());
        assert_unchanged(factory, &before_shift_only_up);
        assert!(sink
            .OnKeyUp(Some(&context), shift, LPARAM(0))
            .expect("handle Shift-only up")
            .as_bool());
        assert_eq!(snapshot(factory).deferred_inputs.len(), 2);
        assert_eq!(
            queued_actions(factory).last().unwrap().as_slice(),
            &[
                ClientAction::SetTemporaryLatin(false),
                ClientAction::SetTemporaryLatinShiftPending(false),
            ]
        );
    }
}

use windows::Win32::UI::TextServices::{
    ITfLangBarItemSink, ITfLangBarItemSink_Impl, ITfSource, TF_LBI_ICON,
};

#[windows::core::implement(ITfLangBarItemSink)]
struct IconObserver(Rc<Cell<u32>>);
impl ITfLangBarItemSink_Impl for IconObserver_Impl {
    fn OnUpdate(&self, flags: u32) -> windows::core::Result<()> {
        if flags & TF_LBI_ICON != 0 {
            self.0.set(self.0.get() + 1);
        }
        Ok(())
    }
}

#[test]
fn sweet_open_close_routes_share_the_live_compartment() -> anyhow::Result<()> {
    use windows::core::{GUID, VARIANT};
    let _lock = TEST_LOCK.lock().unwrap();
    let _restore = RestoreGlobals::new();
    let ctx = test_context::new(false);
    let processor = TextServiceFactory::create::<ITfTextInputProcessor>()?;
    let fixture = TestOpenClose::attach(&processor, Some(false))?;
    let factory = unsafe { processor.as_impl() };
    let keys: ITfKeyEventSink = processor.cast()?;
    let read =
        || -> anyhow::Result<i32> { Ok(i32::try_from(&unsafe { fixture.slot.GetValue()? })?) };
    assert_eq!(read()?, 0); // Activation preserves an explicitly closed slot.
    let preserved =
        |vk: usize| GUID::from_u128(0x5444154b_be39_42b0_bda3_30e6d4bc8700 | vk as u128);
    unsafe {
        for (on, off) in [(0x1C, 0x1D), (0x16, 0x1A)] {
            assert!(!keys.OnTestKeyDown(&ctx, WPARAM(0x41), LPARAM(0))?.as_bool());
            assert!(!keys.OnKeyDown(&ctx, WPARAM(0x41), LPARAM(0))?.as_bool());
            assert!(!keys.OnTestKeyUp(&ctx, WPARAM(on), LPARAM(0))?.as_bool());
            assert!(!keys.OnKeyUp(&ctx, WPARAM(on), LPARAM(0))?.as_bool());
            assert!(keys.OnTestKeyDown(&ctx, WPARAM(off), LPARAM(0))?.as_bool());
            assert!(keys.OnKeyDown(&ctx, WPARAM(off), LPARAM(0))?.as_bool());
            assert_eq!(read()?, 0);
            IMEState::set_input_mode(InputMode::Latin)?;
            factory.borrow()?.borrow_mut_composition()?.temporary_latin = true;
            assert!(keys.OnTestKeyDown(&ctx, WPARAM(on), LPARAM(0))?.as_bool());
            assert_eq!(read()?, 0);
            assert!(keys.OnPreservedKey(&ctx, &preserved(on))?.as_bool());
            assert_eq!(read()?, 1);
            assert_eq!(IMEState::input_mode()?, InputMode::Kana);
            assert!(!factory.borrow()?.borrow_composition()?.temporary_latin);
            assert!(keys.OnKeyDown(&ctx, WPARAM(off), LPARAM(0))?.as_bool());
            assert_eq!(read()?, 0);
            assert!(keys.OnKeyDown(&ctx, WPARAM(on), LPARAM(0))?.as_bool());
            assert_eq!(read()?, 1);
            assert!(keys.OnPreservedKey(&ctx, &preserved(off))?.as_bool());
            assert_eq!(read()?, 0);
        }
        let notifications = Rc::new(Cell::new(0));
        let observer: ITfLangBarItemSink = IconObserver(notifications.clone()).into();
        let source: ITfSource = processor.cast()?;
        let cookie = source.AdviseSink(&ITfLangBarItemSink::IID, &observer)?;
        fixture.slot.SetValue(fixture.tid, &VARIANT::from(1_i32))?;
        assert_eq!(notifications.get(), 1);
        assert!(factory.open_close.is_open());
        fixture.slot.SetValue(fixture.tid, &VARIANT::from(0_i32))?;
        assert!(!factory.open_close.is_open());
        assert_eq!(notifications.get(), 2);
        factory.open_close.unsubscribe();
        fixture.slot.SetValue(fixture.tid, &VARIANT::from(1_i32))?;
        assert_eq!(notifications.get(), 2);
        source.UnadviseSink(cookie)?;
    }
    Ok(())
}

#[test]
fn host_switches_with_no_editable_context_use_the_thread_compartment() -> anyhow::Result<()> {
    let _lock = TEST_LOCK.lock().unwrap();
    let _restore = RestoreGlobals::new();
    let processor = TextServiceFactory::create::<ITfTextInputProcessor>()?;
    let fixture = TestOpenClose::attach(&processor, Some(false))?;
    let keys: ITfKeyEventSink = processor.cast()?;
    let disabled = test_context::new(true);
    for context in [None, Some(&disabled)] {
        unsafe {
            assert!(keys
                .OnTestKeyDown(context, WPARAM(0x1C), LPARAM(0))?
                .as_bool());
            assert_eq!(i32::try_from(&fixture.slot.GetValue()?)?, 0);
            assert!(keys.OnKeyDown(context, WPARAM(0x1C), LPARAM(0))?.as_bool());
            assert_eq!(i32::try_from(&fixture.slot.GetValue()?)?, 1);
            assert!(!keys
                .OnTestKeyDown(context, WPARAM(0x41), LPARAM(0))?
                .as_bool());
            let off = windows::core::GUID::from_u128(0x5444154b_be39_42b0_bda3_30e6d4bc871d);
            assert!(keys.OnPreservedKey(context, &off)?.as_bool());
            assert_eq!(i32::try_from(&fixture.slot.GetValue()?)?, 0);
        }
    }
    Ok(())
}

#[test]
fn compartment_without_notifications_still_supports_host_switches() -> anyhow::Result<()> {
    use windows::core::{implement, VARIANT};
    use windows::Win32::UI::TextServices::{ITfCompartment, ITfCompartment_Impl};

    #[implement(ITfCompartment)]
    struct WritableSlot(Cell<i32>);
    impl ITfCompartment_Impl for WritableSlot_Impl {
        fn GetValue(&self) -> windows::core::Result<VARIANT> {
            Ok(VARIANT::from(self.0.get()))
        }

        fn SetValue(&self, _: u32, value: *const VARIANT) -> windows::core::Result<()> {
            self.0.set(i32::try_from(unsafe { &*value })?);
            Ok(())
        }
    }

    let _lock = TEST_LOCK.lock().unwrap();
    let _restore = RestoreGlobals::new();
    let processor = TextServiceFactory::create::<ITfTextInputProcessor>()?;
    let factory = unsafe { processor.as_impl() };
    let notifications = Rc::new(Cell::new(0));
    let observer: ITfLangBarItemSink = IconObserver(notifications.clone()).into();
    let source: ITfSource = processor.cast()?;
    let cookie = unsafe { source.AdviseSink(&ITfLangBarItemSink::IID, &observer)? };
    let slot: ITfCompartment = WritableSlot(Cell::new(0)).into();
    factory.subscribe_open_close(slot.clone(), 1, false)?;
    let keys: ITfKeyEventSink = processor.cast()?;
    unsafe {
        assert!(keys.OnKeyDown(None, WPARAM(0x16), LPARAM(0))?.as_bool());
        assert_eq!(i32::try_from(&slot.GetValue()?)?, 1);
        assert_eq!(notifications.get(), 1);
        slot.SetValue(1, &VARIANT::from(0_i32))?;
        assert!(!factory.open_close.is_open());
        source.UnadviseSink(cookie)?;
    }
    factory.open_close.unsubscribe();
    Ok(())
}

#[test]
fn sweet_convert_prefers_composition_and_off_remains_available() -> anyhow::Result<()> {
    let processor = TextServiceFactory::create::<ITfTextInputProcessor>()?;
    let fixture = TestOpenClose::attach(&processor, None)?;
    let factory = unsafe { processor.as_impl() };
    assert_eq!(i32::try_from(&unsafe { fixture.slot.GetValue()? })?, 0);
    assert_eq!(factory.switch_target(0x1C)?, Some(true));
    for state in [CompositionState::Composing, CompositionState::Previewing] {
        factory.borrow()?.borrow_mut_composition()?.state = state;
        assert_eq!(factory.switch_target(0x1C)?, None);
        assert_eq!(factory.switch_target(0x1D)?, Some(false));
        assert_eq!(factory.switch_target(0x1A)?, Some(false));
        assert_eq!(factory.switch_target(0x16)?, Some(true));
    }
    Ok(())
}

#[test]
fn sweet_off_commits_visible_text_before_closing_with_a_deferred_lock() -> anyhow::Result<()> {
    use open_close_document::{Document, DocumentRange};
    let _lock = TEST_LOCK.lock().unwrap();
    let _restore = RestoreGlobals::new();
    let processor = TextServiceFactory::create::<ITfTextInputProcessor>()?;
    let fixture = TestOpenClose::attach(&processor, Some(true))?;
    let factory = unsafe { processor.as_impl() };
    let keys: ITfKeyEventSink = processor.cast()?;
    let document = Rc::new(Document {
        slot: Some(fixture.slot.clone()),
        ..Default::default()
    });
    let ctx = test_context::writable_document(document.clone());
    let displayed: Vec<u16> = "変換中の文字列".encode_utf16().collect();
    *document.text.borrow_mut() = displayed.clone();
    for replace_with_on in [true, false] {
        {
            let mut service = factory.borrow_mut()?;
            service.context = Some(ctx.clone());
            let mut c = service.borrow_mut_composition()?;
            c.tip_composition = Some(DocumentRange::new(&document).into());
            c.state = CompositionState::Previewing;
        }
        unsafe {
            assert!(keys.OnTestKeyDown(&ctx, WPARAM(0x1D), LPARAM(0))?.as_bool());
            assert!(document.pending.borrow().is_none());
            assert!(keys.OnKeyDown(&ctx, WPARAM(0x1D), LPARAM(0))?.as_bool());
            assert!(factory.open_close.is_open());
            assert!(document.open_at_commit.get().is_none());
            let write = document.pending.take().expect("pending TSF write lock");
            if replace_with_on {
                assert!(keys.OnKeyDown(&ctx, WPARAM(0x16), LPARAM(0))?.as_bool());
            }
            write.DoEditSession(1)?;
        }
        assert_eq!(
            document.open_at_commit.get(),
            if replace_with_on { None } else { Some(true) }
        );
        assert_eq!(*document.text.borrow(), displayed);
        assert_eq!(factory.open_close.is_open(), replace_with_on);
    }
    assert!(factory
        .borrow()?
        .borrow_composition()?
        .tip_composition
        .is_none());
    Ok(())
}

#[test]
fn sweet_preserved_keys_register_all_and_release_only_owned_keys() -> anyhow::Result<()> {
    use open_close_document::{KeyManager, Registrations};
    let calls = Rc::new(Registrations::default());
    let keys = KeyManager(calls.clone()).into();
    let processor = TextServiceFactory::create::<ITfTextInputProcessor>()?;
    let factory = unsafe { processor.as_impl() };
    factory.open_close.register(&keys, 1);
    let added = calls.added.borrow();
    assert_eq!(
        added.iter().map(|(_, k)| k.uVKey).collect::<Vec<_>>(),
        [0x1D, 0x1A, 0x1C, 0x16, 0xF3, 0xF4]
    );
    assert!(added.iter().all(|(_, k)| k.uModifiers == 0));
    factory.open_close.disconnect(&keys);
    let owned: Vec<_> = added
        .iter()
        .filter(|(_, k)| k.uVKey != 0x1A)
        .copied()
        .collect();
    assert_eq!(*calls.removed.borrow(), owned);
    Ok(())
}

#[test]
fn hankaku_zenkaku_opens_first_then_delegates_to_input_mode_in_latin_mode_behavior(
) -> anyhow::Result<()> {
    let _lock = TEST_LOCK.lock().unwrap();
    let _restore = RestoreGlobals::new();
    let _config = RestoreConfigSnapshot::with_toggle_key_behavior(
        shared::ToggleKeyBehavior::LatinMode,
    );
    let processor = TextServiceFactory::create::<ITfTextInputProcessor>()?;
    let _fixture = TestOpenClose::attach(&processor, Some(false))?;
    let factory = unsafe { processor.as_impl() };

    for vk in [0xF3, 0xF4, 0x19] {
        assert!(!factory.open_close.is_open());
        assert_eq!(factory.switch_target(vk)?, Some(true));
        factory.switch_open_close(true)?;
        assert!(factory.open_close.is_open());
        // Subsequent presses fall through to UserAction::ToggleInputMode (Kana <-> Latin).
        assert_eq!(factory.switch_target(vk)?, None);
        // NonConvert (0x1D) still closes IME explicitly.
        assert_eq!(factory.switch_target(0x1D)?, Some(false));
        factory.switch_open_close(false)?;
        assert!(!factory.open_close.is_open());
    }
    Ok(())
}

#[test]
fn hankaku_zenkaku_toggles_open_close_state_in_ime_off_behavior() -> anyhow::Result<()> {
    let _lock = TEST_LOCK.lock().unwrap();
    let _restore = RestoreGlobals::new();
    let _config =
        RestoreConfigSnapshot::with_toggle_key_behavior(shared::ToggleKeyBehavior::ImeOff);
    let processor = TextServiceFactory::create::<ITfTextInputProcessor>()?;
    let _fixture = TestOpenClose::attach(&processor, Some(false))?;
    let factory = unsafe { processor.as_impl() };

    for vk in [0xF3, 0xF4, 0x19] {
        assert!(!factory.open_close.is_open());
        assert_eq!(factory.switch_target(vk)?, Some(true));
        factory.switch_open_close(true)?;
        assert!(factory.open_close.is_open());
        assert_eq!(factory.switch_target(vk)?, Some(false));
        factory.switch_open_close(false)?;
        assert!(!factory.open_close.is_open());
    }
    Ok(())
}

#[test]
fn convert_key_only_opens_when_closed_so_reconversion_remains_available_when_open(
) -> anyhow::Result<()> {
    let _lock = TEST_LOCK.lock().unwrap();
    let _restore = RestoreGlobals::new();
    let processor = TextServiceFactory::create::<ITfTextInputProcessor>()?;
    let _fixture = TestOpenClose::attach(&processor, Some(false))?;
    let factory = unsafe { processor.as_impl() };

    assert_eq!(factory.switch_target(0x1C)?, Some(true));
    factory.switch_open_close(true)?;
    assert!(factory.open_close.is_open());
    assert_eq!(factory.switch_target(0x1C)?, None);
    Ok(())
}

#[test]
fn initial_ime_open_defaults_to_false_and_follows_config() -> anyhow::Result<()> {
    let _lock = TEST_LOCK.lock().unwrap();
    let _restore = RestoreGlobals::new();
    let processor = TextServiceFactory::create::<ITfTextInputProcessor>()?;
    let factory = unsafe { processor.as_impl() };

    {
        let _config = RestoreConfigSnapshot::with_initial_ime_open(false);
        assert!(!factory.default_initial_ime_open());
    }
    {
        let _config = RestoreConfigSnapshot::with_initial_ime_open(true);
        assert!(factory.default_initial_ime_open());
    }
    Ok(())
}

#[test]
fn flush_deferred_user_actions_preserves_queue_while_ipc_service_is_missing() -> anyhow::Result<()> {
    let _lock = TEST_LOCK.lock().unwrap();
    let _restore = RestoreGlobals::new();
    IMEState::get()?.ipc_service = None;

    let processor = TextServiceFactory::create::<ITfTextInputProcessor>()?;
    let factory = unsafe { processor.as_impl() };
    let config_snapshot = IMEState::app_config_snapshot()?;
    let composition = snapshot(factory);

    assert!(factory.enqueue_deferred_user_action(
        &composition,
        DeferredUserAction {
            action: UserAction::Input('k'),
            is_shift_pressed: false,
            is_shift_key: false,
            shift_alphabet_shortcut: false,
        },
        &config_snapshot,
        false,
    )?);

    factory.flush_deferred_user_actions()?;
    assert!(factory.has_deferred_input()?);
    assert_eq!(snapshot(factory).deferred_inputs.len(), 1);
    Ok(())
}

#[test]
fn redundant_same_document_on_set_focus_preserves_active_composition() -> anyhow::Result<()> {
    use windows::Win32::UI::TextServices::{
        IEnumTfContexts, ITfContext, ITfDocumentMgr, ITfDocumentMgr_Impl, ITfThreadMgrEventSink,
    };

    #[windows::core::implement(ITfDocumentMgr)]
    struct TestDocumentMgr(ITfContext);

    impl ITfDocumentMgr_Impl for TestDocumentMgr_Impl {
        fn CreateContext(
            &self,
            _: u32,
            _: u32,
            _: Option<&windows::core::IUnknown>,
            _: *mut Option<ITfContext>,
            _: *mut u32,
        ) -> windows::core::Result<()> {
            Err(windows::core::Error::from(
                windows::Win32::Foundation::E_NOTIMPL,
            ))
        }
        fn Push(&self, _: Option<&ITfContext>) -> windows::core::Result<()> {
            Err(windows::core::Error::from(
                windows::Win32::Foundation::E_NOTIMPL,
            ))
        }
        fn Pop(&self, _: u32) -> windows::core::Result<()> {
            Err(windows::core::Error::from(
                windows::Win32::Foundation::E_NOTIMPL,
            ))
        }
        fn GetTop(&self) -> windows::core::Result<ITfContext> {
            Ok(self.0.clone())
        }
        fn GetBase(&self) -> windows::core::Result<ITfContext> {
            Ok(self.0.clone())
        }
        fn EnumContexts(&self) -> windows::core::Result<IEnumTfContexts> {
            Err(windows::core::Error::from(
                windows::Win32::Foundation::E_NOTIMPL,
            ))
        }
    }

    let _lock = TEST_LOCK.lock().unwrap();
    let _restore = RestoreGlobals::new();
    let processor = TextServiceFactory::create::<ITfTextInputProcessor>()?;
    let factory = unsafe { processor.as_impl() };
    let sink: ITfThreadMgrEventSink = processor.cast()?;
    let context = test_context::new(false);
    let doc_mgr: ITfDocumentMgr = TestDocumentMgr(context.clone()).into();

    {
        let mut service = factory.borrow_mut()?;
        service.context = Some(context.clone());
        service.layout_sink_context = Some(context);
        let mut comp = service.borrow_mut_composition()?;
        comp.state = CompositionState::Composing;
        comp.raw_input = "k".into();
        comp.preview = "k".into();
    }

    unsafe { sink.OnSetFocus(Some(&doc_mgr), Some(&doc_mgr))? };

    let comp = snapshot(factory);
    assert_eq!(comp.state, CompositionState::Composing);
    assert_eq!(comp.raw_input, "k");

    // Different/null focus still ends the composition as usual.
    unsafe { sink.OnSetFocus(None, Some(&doc_mgr))? };
    assert_eq!(snapshot(factory).state, CompositionState::None);
    Ok(())
}
