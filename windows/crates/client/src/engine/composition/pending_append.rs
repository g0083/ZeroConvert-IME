//! Asynchronous incremental AppendText pipeline for the Windows TSF client.
//!
//! Typing immediately renders unconverted incremental kana/text into the active
//! TSF composition so slow server conversions never stall keystrokes. Once the
//! background AppendText RPC finishes, the TSF thread replaces the displayed
//! composition with the server's converted result.

use super::*;
use crate::tsf::engine_message_window::{current_thread_engine_hwnd, post_async_append_complete};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    sync::{mpsc, OnceLock},
    time::Duration,
};
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{KillTimer, SetTimer},
};

const FALLBACK_POLL_INTERVAL_MS: u32 = 20;
const FLUSH_INFLIGHT_TIMEOUT: Duration = Duration::from_secs(3);
const CANCEL_DRAIN_TIMEOUT: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PendingAppendStyle {
    Roman2Kana,
    Direct,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PendingAppendChunk {
    pub(super) text: String,
    pub(super) style: PendingAppendStyle,
    pub(super) allow_auto_commit: bool,
}

#[derive(Clone, Debug)]
pub(super) struct PendingAppendBase {
    pub(super) preview: String,
    pub(super) suffix: String,
    pub(super) raw_input: String,
    pub(super) raw_hiragana: String,
    pub(super) fixed_prefix: String,
    pub(super) corresponding_count: i32,
    pub(super) cursor_position: Option<usize>,
    pub(super) selection_index: i32,
    pub(super) candidates: Candidates,
    pub(super) live_conversion_snapshots: Vec<LiveConversionPrefixSnapshot>,
    pub(super) live_conversion_history: VecDeque<String>,
}

struct AppendWorkerJob {
    ipc_service: IPCService,
    chunk: PendingAppendChunk,
    previous_candidates: Candidates,
    result_tx: mpsc::Sender<AppendWorkerOutcome>,
    notify_hwnd: Option<u64>,
}

struct AppendWorkerOutcome {
    ipc_service: IPCService,
    result: Result<Candidates>,
}

struct InFlightAppend {
    chunk: PendingAppendChunk,
    receiver: mpsc::Receiver<AppendWorkerOutcome>,
}

struct PendingAppendState {
    generation: u64,
    owner: ITfTextInputProcessor,
    context: ITfContext,
    tip_composition: ITfComposition,
    base: PendingAppendBase,
    in_flight: InFlightAppend,
    queued: Vec<PendingAppendChunk>,
    timer: usize,
    config_snapshot: AppConfigSnapshot,
    temporary_latin: bool,
}

thread_local! {
    static PENDING_APPEND: RefCell<Option<PendingAppendState>> = const { RefCell::new(None) };
    static PENDING_APPEND_GENERATION: Cell<u64> = const { Cell::new(0) };
}

fn next_generation() -> u64 {
    PENDING_APPEND_GENERATION.with(|gen| {
        let next = gen.get().wrapping_add(1);
        gen.set(next);
        next
    })
}

fn current_generation() -> u64 {
    PENDING_APPEND_GENERATION.with(Cell::get)
}

fn kill_timer(timer: usize) {
    if timer != 0 {
        unsafe {
            let _ = KillTimer(None, timer);
        }
    }
}

fn append_worker_sender() -> &'static mpsc::Sender<AppendWorkerJob> {
    static SENDER: OnceLock<mpsc::Sender<AppendWorkerJob>> = OnceLock::new();
    SENDER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<AppendWorkerJob>();
        let _ = std::thread::Builder::new()
            .name("azookey-append-worker".to_string())
            .spawn(move || {
                while let Ok(mut job) = rx.recv() {
                    let result = match job.chunk.style {
                        PendingAppendStyle::Roman2Kana => job
                            .ipc_service
                            .append_text_with_context(job.chunk.text, &job.previous_candidates),
                        PendingAppendStyle::Direct => job
                            .ipc_service
                            .append_text_direct_with_context(
                                job.chunk.text,
                                &job.previous_candidates,
                            ),
                    };
                    let _ = job.result_tx.send(AppendWorkerOutcome {
                        ipc_service: job.ipc_service,
                        result,
                    });
                    if let Some(hwnd) = job.notify_hwnd {
                        post_async_append_complete(hwnd);
                    }
                }
            });
        tx
    })
}

fn dispatch_worker_job(
    ipc_service: IPCService,
    chunk: PendingAppendChunk,
    previous_candidates: Candidates,
) -> Result<InFlightAppend> {
    let (result_tx, receiver) = mpsc::channel();
    let notify_hwnd = current_thread_engine_hwnd();
    let job = AppendWorkerJob {
        ipc_service,
        chunk: chunk.clone(),
        previous_candidates,
        result_tx,
        notify_hwnd,
    };
    append_worker_sender()
        .send(job)
        .map_err(|_| anyhow::anyhow!("Async append worker is unavailable"))?;
    Ok(InFlightAppend { chunk, receiver })
}

pub(super) fn push_coalesced_chunk(
    queued: &mut Vec<PendingAppendChunk>,
    chunk: PendingAppendChunk,
) {
    if let Some(last) = queued.last_mut() {
        if last.style == chunk.style {
            last.text.push_str(&chunk.text);
            last.allow_auto_commit = chunk.allow_auto_commit;
            return;
        }
    }
    queued.push(chunk);
}

/// Computes `(displayed_preview, projected_raw_hiragana)` by appending the
/// unconverted incremental chunks onto the last server-synchronized base.
pub(super) fn render_pending_incremental_text(
    base_preview: &str,
    base_raw_hiragana: &str,
    chunks: &[PendingAppendChunk],
    romaji_lookup: &RomajiLookup,
) -> (String, String) {
    if chunks.is_empty() {
        return (base_preview.to_string(), base_raw_hiragana.to_string());
    }

    let first_is_romaji = matches!(chunks.first(), Some(c) if c.style == PendingAppendStyle::Roman2Kana);
    let (preview_head, trailing_romaji) = if first_is_romaji {
        romaji_lookup.split_trailing_romaji_prefix(base_preview, base_raw_hiragana)
    } else {
        (base_preview, "")
    };
    let hiragana_head = if !trailing_romaji.is_empty() {
        base_raw_hiragana
            .strip_suffix(trailing_romaji)
            .unwrap_or(base_raw_hiragana)
    } else {
        base_raw_hiragana
    };

    let mut displayed_preview = String::with_capacity(preview_head.len() + 32);
    displayed_preview.push_str(preview_head);
    let mut projected_hiragana = String::with_capacity(hiragana_head.len() + 32);
    projected_hiragana.push_str(hiragana_head);

    let mut romaji_run = String::new();
    if !trailing_romaji.is_empty() {
        romaji_run.push_str(trailing_romaji);
    }

    for chunk in chunks {
        match chunk.style {
            PendingAppendStyle::Roman2Kana => {
                romaji_run.push_str(&chunk.text);
            }
            PendingAppendStyle::Direct => {
                if !romaji_run.is_empty() {
                    let converted = romaji_lookup.convert_incremental(&romaji_run);
                    displayed_preview.push_str(&converted);
                    projected_hiragana.push_str(&converted);
                    romaji_run.clear();
                }
                displayed_preview.push_str(&chunk.text);
                projected_hiragana.push_str(&chunk.text);
            }
        }
    }

    if !romaji_run.is_empty() {
        let converted = romaji_lookup.convert_incremental(&romaji_run);
        displayed_preview.push_str(&converted);
        projected_hiragana.push_str(&converted);
    }

    (displayed_preview, projected_hiragana)
}

fn projected_raw_input(base_raw_input: &str, chunks: &[PendingAppendChunk]) -> String {
    let extra_len: usize = chunks.iter().map(|chunk| chunk.text.len()).sum();
    let mut raw = String::with_capacity(base_raw_input.len() + extra_len);
    raw.push_str(base_raw_input);
    for chunk in chunks {
        raw.push_str(&chunk.text);
    }
    raw
}

fn collect_all_chunks(
    in_flight: &PendingAppendChunk,
    queued: &[PendingAppendChunk],
) -> Vec<PendingAppendChunk> {
    let mut all = Vec::with_capacity(1 + queued.len());
    all.push(in_flight.clone());
    all.extend(queued.iter().cloned());
    all
}

unsafe extern "system" fn poll_timer(_: HWND, _: u32, id: usize, _: u32) {
    let owner = PENDING_APPEND.with(|cell| {
        let state = cell.borrow();
        let Some(state) = state.as_ref() else {
            return None;
        };
        if state.timer != id {
            return None;
        }
        Some(state.owner.clone())
    });
    let Some(owner) = owner else {
        kill_timer(id);
        return;
    };
    let factory: &TextServiceFactory = unsafe { owner.as_impl() };
    factory.poll_pending_append();
}

impl TextServiceFactory {
    pub(super) fn has_pending_append() -> bool {
        PENDING_APPEND.with(|cell| cell.borrow().is_some())
    }

    pub(super) fn actions_can_continue_pending_append(
        actions: &[ClientAction],
        transition: &CompositionState,
        mode: &InputMode,
    ) -> bool {
        if *mode != InputMode::Kana || *transition != CompositionState::Composing {
            return false;
        }
        matches!(
            actions,
            [ClientAction::AppendText(_)
                | ClientAction::AppendTextRaw(_)
                | ClientAction::AppendTextDirect(_)]
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn try_enqueue_async_append(
        &self,
        chunk: PendingAppendChunk,
        base: PendingAppendBase,
        config_snapshot: AppConfigSnapshot,
        temporary_latin: bool,
        ipc_service: IPCService,
        start_composition_if_needed: bool,
    ) -> Result<bool> {
        let (owner, context, existing_tip_composition) = {
            let service = self.borrow()?;
            let state = service.borrow_composition()?;
            let tip_composition = state.tip_composition.clone();
            if tip_composition.is_none() && !start_composition_if_needed {
                return Ok(false);
            }
            (
                service.this::<ITfTextInputProcessor>()?,
                service.context::<ITfContext>()?,
                tip_composition,
            )
        };

        let existing_matches = existing_tip_composition.as_ref().is_some_and(|tip| {
            PENDING_APPEND.with(|cell| {
                cell.borrow().as_ref().is_some_and(|pending| {
                    has_same_com_identity(&pending.context, &context)
                        && has_same_com_identity(&pending.tip_composition, tip)
                })
            })
        });

        if existing_matches {
            let (displayed_preview, projected_hiragana, projected_raw, base_suffix) =
                PENDING_APPEND.with(|cell| {
                    let mut guard = cell.borrow_mut();
                    let pending = guard.as_mut().expect("verified pending state");
                    pending.config_snapshot = config_snapshot.clone();
                    pending.temporary_latin = temporary_latin;
                    push_coalesced_chunk(&mut pending.queued, chunk);
                    let all = collect_all_chunks(&pending.in_flight.chunk, &pending.queued);
                    let (preview, hiragana) = render_pending_incremental_text(
                        &pending.base.preview,
                        &pending.base.raw_hiragana,
                        &all,
                        pending.config_snapshot.romaji_lookup(),
                    );
                    let raw = projected_raw_input(&pending.base.raw_input, &all);
                    (preview, hiragana, raw, pending.base.suffix.clone())
                });

            self.set_text(&displayed_preview, &base_suffix)?;
            self.persist_projected_pending_state(
                displayed_preview,
                base_suffix,
                projected_raw,
                projected_hiragana,
                temporary_latin,
            )?;
            return Ok(true);
        }

        // Different context/composition: flush any stale pending append first.
        if Self::has_pending_append() {
            self.flush_pending_append()?;
        }

        let chunks = [chunk.clone()];
        let (displayed_preview, projected_hiragana) = render_pending_incremental_text(
            &base.preview,
            &base.raw_hiragana,
            &chunks,
            config_snapshot.romaji_lookup(),
        );
        let projected_raw = projected_raw_input(&base.raw_input, &chunks);
        let base_suffix = base.suffix.clone();

        // Render unconverted incremental text into the input field immediately
        // before dispatching the background server RPC. When starting a new
        // composition, start and populate it in a single edit session so the
        // host never observes an empty composition.
        let tip_composition = if existing_tip_composition.is_some() {
            self.set_text(&displayed_preview, &base_suffix)?;
            existing_tip_composition.unwrap()
        } else {
            self.start_composition_with_text(&displayed_preview, &base_suffix)?;
            let service = self.borrow()?;
            let state = service.borrow_composition()?;
            let Some(tip) = state.tip_composition.clone() else {
                return Ok(false);
            };
            tip
        };
        self.persist_projected_pending_state(
            displayed_preview,
            base_suffix,
            projected_raw,
            projected_hiragana,
            temporary_latin,
        )?;

        let previous_candidates = base.candidates.clone();
        let in_flight = dispatch_worker_job(ipc_service, chunk, previous_candidates)?;
        let timer = unsafe { SetTimer(None, 0, FALLBACK_POLL_INTERVAL_MS, Some(poll_timer)) };
        let generation = next_generation();

        PENDING_APPEND.with(|cell| {
            *cell.borrow_mut() = Some(PendingAppendState {
                generation,
                owner,
                context,
                tip_composition,
                base,
                in_flight,
                queued: Vec::new(),
                timer,
                config_snapshot,
                temporary_latin,
            });
        });

        Ok(true)
    }

    fn persist_projected_pending_state(
        &self,
        preview: String,
        suffix: String,
        raw_input: String,
        raw_hiragana: String,
        temporary_latin: bool,
    ) -> Result<()> {
        let text_service = self.borrow()?;
        let mut persisted = text_service.borrow_mut_composition()?;
        persisted.state = CompositionState::Composing;
        persisted.preview = preview;
        persisted.suffix = suffix;
        persisted.raw_input = raw_input;
        persisted.raw_hiragana = raw_hiragana;
        persisted.temporary_latin = temporary_latin;
        persisted.deferred_actions.clear();
        Ok(())
    }

    /// Polls the background append worker on the TSF thread and replaces the
    /// unconverted incremental display with the server's converted result.
    pub(crate) fn poll_pending_append(&self) {
        let ready = PENDING_APPEND.with(|cell| {
            let mut guard = cell.borrow_mut();
            let Some(pending) = guard.as_mut() else {
                return None;
            };
            match pending.in_flight.receiver.try_recv() {
                Ok(outcome) => {
                    let state = guard.take().unwrap();
                    Some((state, Some(outcome)))
                }
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    let state = guard.take().unwrap();
                    Some((state, None))
                }
            }
        });

        let Some((state, outcome)) = ready else {
            return;
        };

        kill_timer(state.timer);

        let Some(outcome) = outcome else {
            tracing::warn!("Async append worker channel disconnected");
            return;
        };

        if let Err(error) = self.complete_pending_append_step(state, outcome, false) {
            tracing::warn!(?error, "Failed to apply async append completion");
        }
    }

    /// Synchronously drains any in-flight and queued async AppendText chunks so
    /// subsequent non-append actions (Enter, Space, Backspace, arrows, etc.)
    /// observe canonical server state.
    pub(crate) fn flush_pending_append(&self) -> Result<()> {
        let Some(state) = PENDING_APPEND.with(|cell| cell.borrow_mut().take()) else {
            return Ok(());
        };
        kill_timer(state.timer);

        let outcome = match state.in_flight.receiver.recv_timeout(FLUSH_INFLIGHT_TIMEOUT) {
            Ok(outcome) => outcome,
            Err(error) => {
                tracing::warn!(?error, "Timed out waiting for in-flight async append during flush");
                return Ok(());
            }
        };

        self.complete_pending_append_step(state, outcome, true)
    }

    /// Cancels any pending async AppendText (for focus loss, external
    /// termination, or IME disable). Queued chunks are dropped and an in-flight
    /// RPC is briefly drained when requested so a subsequent clear_text does
    /// not race ahead of it on the server.
    pub(crate) fn cancel_pending_append(&self, drain_inflight: bool) {
        next_generation();
        let Some(state) = PENDING_APPEND.with(|cell| cell.borrow_mut().take()) else {
            return;
        };
        kill_timer(state.timer);

        if drain_inflight {
            if let Ok(outcome) = state.in_flight.receiver.recv_timeout(CANCEL_DRAIN_TIMEOUT) {
                let _ = IMEState::set_ipc_service(outcome.ipc_service);
            }
        }
    }

    fn matches_current_tsf_composition(
        &self,
        context: &ITfContext,
        tip_composition: &ITfComposition,
    ) -> bool {
        let Ok(service) = self.borrow() else {
            return false;
        };
        let Ok(current_context) = service.context::<ITfContext>() else {
            return false;
        };
        if !has_same_com_identity(context, &current_context) {
            return false;
        }
        let Ok(comp) = service.borrow_composition() else {
            return false;
        };
        comp.tip_composition
            .as_ref()
            .is_some_and(|current| has_same_com_identity(tip_composition, current))
    }

    fn apply_server_append_to_base(
        base: &mut PendingAppendBase,
        chunk: &PendingAppendChunk,
        appended_candidates: Candidates,
        ipc_service: &mut IPCService,
        app_config: &AppConfig,
        temporary_latin: bool,
    ) -> ServerAppendDisposition {
        let session_changed = ipc_service.take_server_reset_recovered()
            && Self::has_client_composition_state(
                &base.raw_input,
                &base.preview,
                &base.suffix,
                &base.fixed_prefix,
                &base.candidates,
            );
        let server_reset_recovered = session_changed
            || Self::append_result_indicates_server_reset(
                &base.raw_input,
                &base.candidates,
                &chunk.text,
                &appended_candidates,
            );
        base.candidates = appended_candidates;
        if server_reset_recovered {
            base.live_conversion_snapshots.clear();
            base.live_conversion_history.clear();
            base.corresponding_count = 0;
            base.cursor_position = None;
            base.preview.clear();
            base.suffix.clear();
            base.raw_input.clear();
            base.raw_hiragana.clear();
            base.fixed_prefix.clear();
        }
        base.selection_index = 0;
        let sync = ipc_service.latest_composition_sync();
        if let Some(synced_raw_input) = sync.raw_input {
            base.raw_input = synced_raw_input;
        } else {
            base.raw_input.push_str(&chunk.text);
        }
        base.cursor_position = sync.cursor;

        if let Some(selected) = Self::select_candidate(&base.candidates, base.selection_index) {
            base.selection_index = selected.index;
            base.corresponding_count = selected.corresponding_count;
            base.preview = Self::merge_preview_with_prefix(&base.fixed_prefix, &selected.text);
            base.suffix = selected.sub_text.clone();
            base.raw_hiragana = selected.hiragana;

            if app_config.general.jev_conversion
                && !temporary_latin
                && base.fixed_prefix.is_empty()
            {
                if let Some(kana_prefix) = base.candidates.hiragana.strip_suffix(&base.suffix) {
                    base.preview = kana_prefix.to_owned();
                    base.raw_hiragana = base.candidates.hiragana.clone();
                }
            }
            ServerAppendDisposition::Selected {
                server_reset_recovered,
            }
        } else if base.candidates.texts.is_empty() && !base.candidates.hiragana.is_empty() {
            base.selection_index = 0;
            base.corresponding_count = 0;
            base.preview = base.fixed_prefix.clone();
            base.suffix = base.candidates.hiragana.clone();
            base.raw_hiragana = base.candidates.hiragana.clone();
            base.cursor_position = base.cursor_position.or(Some(0));
            ServerAppendDisposition::SuffixOnly {
                server_reset_recovered,
            }
        } else if base.candidates.is_empty_composition() {
            ServerAppendDisposition::Empty
        } else {
            ServerAppendDisposition::Unchanged
        }
    }

    fn complete_pending_append_step(
        &self,
        mut state: PendingAppendState,
        outcome: AppendWorkerOutcome,
        synchronous_flush: bool,
    ) -> Result<()> {
        let mut ipc_service = outcome.ipc_service;
        if state.generation != current_generation()
            || !self.matches_current_tsf_composition(&state.context, &state.tip_composition)
        {
            let _ = IMEState::set_ipc_service(ipc_service);
            return Ok(());
        }

        let app_config = state.config_snapshot.app_config().clone();
        let mut last_allow_auto_commit = state.in_flight.chunk.allow_auto_commit;
        let mut disposition = match outcome.result {
            Ok(appended_candidates) => Self::apply_server_append_to_base(
                &mut state.base,
                &state.in_flight.chunk,
                appended_candidates,
                &mut ipc_service,
                &app_config,
                state.temporary_latin,
            ),
            Err(error) => {
                tracing::warn!(?error, "Async append_text RPC failed");
                let _ = IMEState::set_ipc_service(ipc_service);
                return Err(error);
            }
        };

        if matches!(
            disposition,
            ServerAppendDisposition::Selected {
                server_reset_recovered: true
            } | ServerAppendDisposition::SuffixOnly {
                server_reset_recovered: true
            }
        ) {
            if let Ok(service) = self.borrow() {
                if let Ok(mut persisted) = service.borrow_mut_composition() {
                    persisted.typo = Default::default();
                }
            }
        }

        if !state.queued.is_empty() {
            if synchronous_flush {
                for next_chunk in std::mem::take(&mut state.queued) {
                    last_allow_auto_commit = next_chunk.allow_auto_commit;
                    let appended_candidates = match next_chunk.style {
                        PendingAppendStyle::Roman2Kana => ipc_service
                            .append_text_with_context(
                                next_chunk.text.clone(),
                                &state.base.candidates,
                            )?,
                        PendingAppendStyle::Direct => ipc_service
                            .append_text_direct_with_context(
                                next_chunk.text.clone(),
                                &state.base.candidates,
                            )?,
                    };
                    disposition = Self::apply_server_append_to_base(
                        &mut state.base,
                        &next_chunk,
                        appended_candidates,
                        &mut ipc_service,
                        &app_config,
                        state.temporary_latin,
                    );
                }
            } else {
                // Keep the converted prefix on screen while rendering the still-pending
                // tail as unconverted kana and dispatching the batched remainder.
                let next_chunk = state.queued.remove(0);
                let all_remaining = collect_all_chunks(&next_chunk, &state.queued);
                let (displayed_preview, projected_hiragana) = render_pending_incremental_text(
                    &state.base.preview,
                    &state.base.raw_hiragana,
                    &all_remaining,
                    state.config_snapshot.romaji_lookup(),
                );
                let projected_raw = projected_raw_input(&state.base.raw_input, &all_remaining);
                let base_suffix = state.base.suffix.clone();

                self.set_text(&displayed_preview, &base_suffix)?;
                self.persist_projected_pending_state(
                    displayed_preview,
                    base_suffix,
                    projected_raw,
                    projected_hiragana,
                    state.temporary_latin,
                )?;

                let previous_candidates = state.base.candidates.clone();
                let in_flight = dispatch_worker_job(ipc_service, next_chunk, previous_candidates)?;
                let timer =
                    unsafe { SetTimer(None, 0, FALLBACK_POLL_INTERVAL_MS, Some(poll_timer)) };
                state.in_flight = in_flight;
                state.timer = timer;

                if state.generation == current_generation() {
                    PENDING_APPEND.with(|cell| {
                        *cell.borrow_mut() = Some(state);
                    });
                } else {
                    kill_timer(timer);
                }
                return Ok(());
            }
        }

        // All pending increments are now synchronized with the server.
        let transition = CompositionState::Composing;
        match disposition {
            ServerAppendDisposition::Selected { .. } => {
                if !self.displayed_composition_matches(&state.base.preview, &state.base.suffix) {
                    self.set_text(&state.base.preview, &state.base.suffix)?;
                }

                let empty_clauses: Vec<ClauseSnapshot> = Vec::new();
                let empty_future_clauses: Vec<FutureClauseSnapshot> = Vec::new();
                if last_allow_auto_commit {
                    self.maybe_auto_commit_live_conversion_chunk(
                        &app_config,
                        &transition,
                        state.temporary_latin,
                        false,
                        &state.base.fixed_prefix,
                        &empty_clauses,
                        &empty_future_clauses,
                        &mut state.base.raw_input,
                        &mut state.base.raw_hiragana,
                        &mut state.base.preview,
                        &mut state.base.suffix,
                        &mut state.base.corresponding_count,
                        &mut state.base.selection_index,
                        &mut state.base.candidates,
                        &mut state.base.live_conversion_snapshots,
                        &mut state.base.live_conversion_history,
                        &mut ipc_service,
                    )?;
                    state.base.cursor_position = ipc_service.latest_composition_sync().cursor;
                }

                self.reconcile_typo_applied(
                    &transition,
                    &state.base.raw_input,
                    &state.base.raw_hiragana,
                    &state.base.suffix,
                    &state.base.fixed_prefix,
                    &empty_clauses,
                )?;

                self.persist_canonical_base(&state.base, state.temporary_latin, transition.clone())?;

                self.sync_candidate_window_after_text_update(
                    &mut ipc_service,
                    &state.base.candidates,
                    state.base.selection_index,
                    &app_config,
                    &transition,
                    state.base.cursor_position,
                )?;
                let _ = IMEState::set_ipc_service(ipc_service);
                if !synchronous_flush {
                    let _ = self.begin_typo_assist();
                }
            }
            ServerAppendDisposition::SuffixOnly { .. } => {
                if !self.displayed_composition_matches(&state.base.preview, &state.base.suffix) {
                    self.set_text(&state.base.preview, &state.base.suffix)?;
                }
                self.persist_canonical_base(&state.base, state.temporary_latin, transition.clone())?;
                let reading_update =
                    Self::live_conversion_reading(&app_config, &state.base.candidates, &transition);
                let suppressed_by_jev = app_config.general.jev_conversion
                    && !app_config.general.experimental_translation
                    && !state.temporary_latin;
                if reading_update.is_some() && !suppressed_by_jev {
                    self.sync_candidate_window_update(
                        &mut ipc_service,
                        &state.base.candidates,
                        state.base.selection_index,
                        Some(true),
                        true,
                        reading_update,
                        None,
                        Self::live_conversion_reading_vertical_adjustment_update(
                            &app_config,
                            reading_update,
                        ),
                        state.base.cursor_position,
                    )?;
                } else {
                    let _ = self.hide_candidate_window_ui(&mut ipc_service)?;
                }
                let _ = IMEState::set_ipc_service(ipc_service);
            }
            ServerAppendDisposition::Empty => {
                if let Ok(service) = self.borrow() {
                    if let Ok(mut persisted) = service.borrow_mut_composition() {
                        *persisted = Composition::default();
                    }
                }
                let _ = self.hide_candidate_window_ui(&mut ipc_service);
                let _ = self.discard_composition_text();
                let _ = ipc_service.clear_text();
                let _ = IMEState::set_ipc_service(ipc_service);
            }
            ServerAppendDisposition::Unchanged => {
                let _ = IMEState::set_ipc_service(ipc_service);
            }
        }

        Ok(())
    }

    fn displayed_composition_matches(&self, preview: &str, suffix: &str) -> bool {
        self.borrow()
            .ok()
            .and_then(|service| {
                service
                    .borrow_composition()
                    .ok()
                    .map(|comp| comp.preview == preview && comp.suffix == suffix)
            })
            .unwrap_or(false)
    }

    fn persist_canonical_base(
        &self,
        base: &PendingAppendBase,
        temporary_latin: bool,
        transition: CompositionState,
    ) -> Result<()> {
        let text_service = self.borrow()?;
        let mut persisted = text_service.borrow_mut_composition()?;
        persisted.preview = base.preview.clone();
        persisted.suffix = base.suffix.clone();
        persisted.raw_input = base.raw_input.clone();
        persisted.raw_hiragana = base.raw_hiragana.clone();
        persisted.fixed_prefix = base.fixed_prefix.clone();
        persisted.corresponding_count = base.corresponding_count;
        persisted.cursor_position = base.cursor_position;
        persisted.selection_index = base.selection_index;
        persisted.candidates = base.candidates.clone();
        persisted.live_conversion_snapshots = base.live_conversion_snapshots.clone();
        persisted.live_conversion_history = base.live_conversion_history.clone();
        persisted.temporary_latin = temporary_latin;
        persisted.state = transition;
        persisted.deferred_actions.clear();
        Ok(())
    }
}

enum ServerAppendDisposition {
    Selected { server_reset_recovered: bool },
    SuffixOnly { server_reset_recovered: bool },
    Empty,
    Unchanged,
}

#[cfg(test)]
mod tests {
    use super::{
        push_coalesced_chunk, render_pending_incremental_text, PendingAppendChunk,
        PendingAppendStyle,
    };
    use crate::engine::romaji_lookup::RomajiLookup;
    use shared::get_default_romaji_rows;

    #[test]
    fn renders_unconverted_incremental_kana_after_converted_prefix() {
        let lookup = RomajiLookup::from_rows(&get_default_romaji_rows());
        let chunks = vec![PendingAppendChunk {
            text: "iitenki".to_string(),
            style: PendingAppendStyle::Roman2Kana,
            allow_auto_commit: true,
        }];
        let (preview, hiragana) =
            render_pending_incremental_text("今日は", "きょうは", &chunks, &lookup);
        assert_eq!(preview, "今日はいいてんき");
        assert_eq!(hiragana, "きょうはいいてんき");
    }

    #[test]
    fn absorbs_trailing_consonant_from_base_when_next_vowel_arrives() {
        let lookup = RomajiLookup::from_rows(&get_default_romaji_rows());
        let chunks = vec![PendingAppendChunk {
            text: "a".to_string(),
            style: PendingAppendStyle::Roman2Kana,
            allow_auto_commit: true,
        }];
        let (preview, hiragana) =
            render_pending_incremental_text("今日はk", "きょうはk", &chunks, &lookup);
        assert_eq!(preview, "今日はか");
        assert_eq!(hiragana, "きょうはか");
    }

    #[test]
    fn coalesces_consecutive_same_style_chunks_and_preserves_direct_boundaries() {
        let mut queued = Vec::new();
        push_coalesced_chunk(
            &mut queued,
            PendingAppendChunk {
                text: "k".to_string(),
                style: PendingAppendStyle::Roman2Kana,
                allow_auto_commit: true,
            },
        );
        push_coalesced_chunk(
            &mut queued,
            PendingAppendChunk {
                text: "a".to_string(),
                style: PendingAppendStyle::Roman2Kana,
                allow_auto_commit: true,
            },
        );
        push_coalesced_chunk(
            &mut queued,
            PendingAppendChunk {
                text: "1".to_string(),
                style: PendingAppendStyle::Direct,
                allow_auto_commit: false,
            },
        );
        push_coalesced_chunk(
            &mut queued,
            PendingAppendChunk {
                text: "2".to_string(),
                style: PendingAppendStyle::Direct,
                allow_auto_commit: false,
            },
        );
        push_coalesced_chunk(
            &mut queued,
            PendingAppendChunk {
                text: "ga".to_string(),
                style: PendingAppendStyle::Roman2Kana,
                allow_auto_commit: true,
            },
        );

        assert_eq!(queued.len(), 3);
        assert_eq!(queued[0].text, "ka");
        assert_eq!(queued[1].text, "12");
        assert_eq!(queued[2].text, "ga");

        let lookup = RomajiLookup::from_rows(&get_default_romaji_rows());
        let (preview, hiragana) =
            render_pending_incremental_text("結果", "けっか", &queued, &lookup);
        assert_eq!(preview, "結果か12が");
        assert_eq!(hiragana, "けっかか12が");
    }

    #[test]
    fn renders_empty_base_from_first_keystroke_without_waiting_for_server() {
        let lookup = RomajiLookup::from_rows(&get_default_romaji_rows());
        let mut queued = Vec::new();
        for ch in ["k", "y", "o", "u"] {
            push_coalesced_chunk(
                &mut queued,
                PendingAppendChunk {
                    text: ch.to_string(),
                    style: PendingAppendStyle::Roman2Kana,
                    allow_auto_commit: true,
                },
            );
        }
        let (preview, hiragana) = render_pending_incremental_text("", "", &queued, &lookup);
        assert_eq!(preview, "きょう");
        assert_eq!(hiragana, "きょう");
    }
}
