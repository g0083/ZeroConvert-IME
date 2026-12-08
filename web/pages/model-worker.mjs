import { loadLivePolicy, loadModelEngine } from './dictionary-engine.mjs';
import { assistIds, mergeAssist, planAssist } from './assist-session.mjs';
import { openLearningStore } from './learning-store.mjs';
import { createAssistClient } from './model-assist-client.mjs';

const ASSIST_IDLE_MS = 120;

let store = null;
let storeVersion = 0;
let storeConflict = false;
let pendingLearning = null;
let savingLearning = false;
async function loadModel() {
    let files;
    try {
        store = await openLearningStore();
        if (store) ({ version: storeVersion, files } = await store.read());
    } catch {
        store = null;
    }
    return loadModelEngine(undefined, undefined, files, progress => postMessage({ type: 'load-progress', progress }));
}
const loading = Promise.all([loadModel(), loadLivePolicy()]);
let state;
let committed = '';
let publishedCommitted = null;
let selection = null;
let session = null;
// An edit, selection, settings change or focus change invalidates a request.
let generation = 0;
let assist = null;
let settings = { correction: true, prediction: true, englishFallback: true, autoCorrectionStrength: 'standard' };
let learning = null;
let assistTimer;
let assistClient;
let offered = [];
let primaryAssist = null;
let appliedCorrection = null;
let offerRevision = null;
let clauseBoundary = null;
let touchHints = [];
let lastInputMode = 'qwerty';
const graphemes = new Intl.Segmenter('ja', { granularity: 'grapheme' });

const readingLength = () => state.readingCount ?? [...state.reading].length;
const inputLength = () => state.inputCount ?? [...state.raw].length;
// 256 Unicode code points always fit in the last 512 UTF-16 code units.
const conversionContext = () => [...committed.slice(-512)].slice(-256).join('');

function publishState(type, revision, fields = {}) {
    const reply = { type, revision, session, state: snapshot(), selection, ...fields };
    if (publishedCommitted !== committed) {
        reply.committed = committed;
        publishedCommitted = committed;
    }
    postMessage(reply);
}

function candidatesWithAssist() {
    const answer = offered.find(row => row.id === assist.typoCorrection);
    if (!answer) return state.candidates;
    const rows = state.candidates.slice();
    if (answer.isEnglishFallback || answer.promoteToTopCandidate) {
        const seen = new Set(rows.map(row => row.text + row.suffix));
        const englishRows = [];
        const addEnglish = (text, suffixId) => {
            if (!text || seen.has(text)) return;
            seen.add(text);
            englishRows.push({
                text,
                suffix: '',
                id: `${answer.id}-en-${suffixId}`,
                inputCount: inputLength(),
                englishFallback: true,
            });
        };
        if (answer.promoteToTopCandidate) {
            addEnglish(answer.text, 'top');
            if (Array.isArray(answer.secondaryCandidates)) {
                answer.secondaryCandidates.forEach((text, i) => addEnglish(text, `s${i}`));
            }
            if (englishRows.length) {
                rows.splice(0, 0, englishRows[0]);
                if (englishRows.length > 1) {
                    rows.splice(Math.min(2, rows.length), 0, ...englishRows.slice(1));
                }
            }
        } else {
            addEnglish(answer.text, 't2');
            if (Array.isArray(answer.secondaryCandidates)) {
                answer.secondaryCandidates.forEach((text, i) => addEnglish(text, `s${i}`));
            }
            if (englishRows.length) {
                rows.splice(Math.min(2, rows.length), 0, ...englishRows);
            }
        }
        return rows;
    }
    rows.splice(1, 0, { text: answer.text, suffix: '', id: String(answer.id), inputCount: inputLength(), answer });
    return rows;
}

function snapshot() {
    if (!offered.length && !appliedCorrection) return state;
    return { ...state, candidates: candidatesWithAssist(), appliedCorrection };
}

function invalidateAssist(keepOffer = false) {
    generation += 1;
    clearTimeout(assistTimer);
    assistClient?.invalidate(generation);
    if (!keepOffer) {
        offered = [];
        primaryAssist = null;
        offerRevision = null;
    }
}

function persistLearning(request, action) {
    if (!store || storeConflict) {
        postMessage({ type: 'learning', action, result: storeConflict ? 'conflict' : 'memoryOnly' });
        return;
    }
    pendingLearning = { request, action };
    if (!savingLearning) void flushLearning();
}

async function flushLearning() {
    savingLearning = true;
    // Each snapshot includes all changes made so far. Coalesce new commits
    // while a write is pending instead of retaining an unbounded file queue.
    while (pendingLearning && !storeConflict) {
        const { request, action } = pendingLearning;
        pendingLearning = null;
        try {
            const next = await store.save(storeVersion, request.learningFiles());
            if (next === null) storeConflict = true;
            else storeVersion = next;
            postMessage({ type: 'learning', action, result: storeConflict ? 'conflict' : 'saved' });
        } catch {
            postMessage({ type: 'learning', action, result: 'memoryOnly' });
        }
    }
    pendingLearning = null;
    savingLearning = false;
}
loading.then(([request, live]) => {
    state = request('clear');
    assist = assistIds(live);
    if (request.settings) settings = { ...settings, ...request.settings };
    learning = live.learning({ mode: settings.learning ?? 'enabled', target: false });
    postMessage({ type: 'ready', state, assist, learning, settings, modelMeta: request.modelMeta ?? null });
    // Pre-warm the assist worker in the background so the first typo/prediction has no cold-start stall.
    if (!request.assist && typeof request.copyModel === 'function' && typeof Worker !== 'undefined') {
        setTimeout(() => {
            if (assistClient) return;
            const buf = request.copyModel();
            if (!buf) return;
            try {
                assistClient = createAssistClient(buf, loadState => postMessage({ type: 'assist-load', state: loadState }));
            } catch {
                postMessage({ type: 'assist-load', state: 'failed' });
            }
        }, 50);
    }
}).catch(error => postMessage({ type: 'failed', message: error.message }));

function autoCommit(request, live) {
    const top = state.candidates[0];
    if (!request.autoCommit || !top || state.cursor !== readingLength()) return;
    const prefix = live.observe({ raw: state.raw, reading: state.reading, preview: top.text, suffix: top.suffix });
    if (!prefix) return;
    state = request('shrink', { offset: prefix.rawCount });
    const next = state.candidates[0]?.text;
    const boundary = next && top.text.endsWith(next) ? top.text.length - next.length : 0;
    committed += boundary ? top.text.slice(0, boundary) : prefix.surface;
    touchHints = [];
    state = request('context', { value: conversionContext(), skipCandidates: true });
    live.reset();
}

function* queuedAppends(value, key, trackAutoCommit) {
    if (!trackAutoCommit) {
        yield value;
        return;
    }
    if (key === 'appendKana') {
        yield* value;
        return;
    }
    // The shared policy ignores snapshots with a pending romaji tail. Convert
    // at every possible completed reading so a burst still supplies evidence
    // for the same stable prefixes as separate keystrokes.
    let previous = state.raw.at(-1);
    let pending = '';
    for (const char of value) {
        pending += char;
        if (/[aiueo]/u.test(char) || (char === 'n' && /[n']/iu.test(previous ?? ''))) {
            yield pending;
            pending = '';
        }
        previous = char;
    }
    if (pending) yield pending;
}

function commit(request, candidate, partial) {
    const text = candidate ? candidate.text + (partial ? '' : candidate.suffix) : state.reading;
    committed += text;
    selection = null;
    // Only a committed conversion is learned, and only when the mode permits
    // writing. The reading recorded is the one the engine issued for the
    // candidate, so the store keys match the Windows entries.
    if (candidate?.learningAllowed && learning?.record) {
        const learned = request('recordLearning', { candidateId: candidate.id, offset: partial ? 3 : 1 });
        if (learned.learningChanged) persistLearning(request, 'record');
    }
    if (partial && candidate.inputCount > 0 && candidate.inputCount < inputLength()) {
        state = request('shrink', { offset: candidate.inputCount, skipCandidates: true });
    } else {
        state = request('clear');
    }
    appliedCorrection = null;
    touchHints = [];
    state = request('context', { value: conversionContext() });
}

// The accept boundary comes from the shared policy: a suffix-bearing reading
// commits only the converted prefix, so the browser keeps the same editable
// remainder the Windows client keeps.
function accept(request, live, candidate) {
    const decision = live.decide({
        action: 'accept',
        cursor: state.cursor,
        total: readingLength(),
        has_prefix: Boolean(candidate),
        has_suffix: Boolean(candidate?.suffix),
    }).accept;
    if (decision === 'whole') commit(request, candidate, false);
    else if (decision === 'suffix') commit(request, null, false);
    else commit(request, candidate, true);
}

function startSession(request, live) {
    selection = null;
    committed = '';
    publishedCommitted = null;
    appliedCorrection = null;
    clauseBoundary = null;
    touchHints = [];
    state = request('clear');
    state = request('context', { value: '' });
    live.reset();
}

function adopt(request, live, answer, explicit = true) {
    if (!answer) return false;
    const { action } = live.assist({
        op: 'adopt', id: answer.id, explicit, automatic: answer.autoApply === true,
        applied: Boolean(appliedCorrection),
    });
    if (action === 'replaceComposition') {
        const { reading } = state;
        const top = state.candidates[0];
        const source = top ? top.text + top.suffix : reading;
        state = request('applyCorrection', { value: answer.text });
        appliedCorrection = { text: answer.text, source, reading };
        selection = null;
    } else if (action === 'commitText') {
        commit(request, { text: answer.text, suffix: '', inputCount: inputLength(), answer }, false);
    } else return false;
    offered = [];
    primaryAssist = null;
    offerRevision = null;
    return true;
}

function scheduleAssist(request, live, revision) {
    const reading = state.reading;
    const length = readingLength();
    const hasKana = /[ぁ-ん]/u.test(reading);
    const hasAsciiEnglish = settings.englishFallback !== false && /^[a-zA-Z]{3,24}$/u.test(state.raw ?? '');
    if (selection !== null || state.cursor !== length
        || length < 2 || (!hasKana && !hasAsciiEnglish)) return;
    const top = state.candidates[0];
    const baselineReading = top?.reading ?? '';
    const plan = planAssist(live, settings, appliedCorrection, reading, baselineReading, Boolean(appliedCorrection));
    if (!plan.correction && !plan.prediction) return;
    const requested = generation;
    const requestSession = session;
    const baseline = top ? top.text + top.suffix : '';
    const hintsStr = touchHints.length
        ? touchHints.map(h => `${h.index}:${h.origin}=1.00`).join(';')
        : '';
    const inputMode = touchHints.length ? 'qwerty_swipe_sym' : lastInputMode;
    const input = {
        input: reading, raw: state.raw, baseline, baselineReading,
        context: conversionContext(), revision: requested,
        readLearning: false,
        englishFallbackEnabled: settings.englishFallback !== false,
        autoCorrectionStrength: settings.autoCorrectionStrength || 'standard',
        inputMode,
        ...(hintsStr ? { touchHints: hintsStr } : {}),
    };
    const answers = new Map();
    let correctionDone = !plan.correction;
    let predictionDone = !plan.prediction;
    let displayed = null;
    let started;

    function show() {
        if (requested !== generation) return;
        const { ready } = live.assist({
            op: 'ready', predictionDone, correctionDone,
            automatic: answers.get(assist.typoCorrection)?.autoApply === true,
            elapsedMs: Math.floor(performance.now() - started),
        });
        if (!ready) return;
        const answer = mergeAssist(live, generation, requested, [...answers.values()], displayed, baseline);
        if (!answer) return;
        // Rows arrive after the normal list; a late correction can take the
        // inline slot without moving any ordinary candidate.
        const nextOffered = [...answers.values()].filter(row => row.text !== answer.text || row.id === answer.id);
        if (answer === primaryAssist && nextOffered.length === offered.length
            && nextOffered.every((row, index) => row === offered[index])) return;
        offered = nextOffered;
        displayed = answer.id;
        primaryAssist = answer;
        offerRevision = revision;
        const autoApply = answer.id === assist.typoCorrection && answer.autoApply === true
            && !live.decide({ action: 'pendingRomaji', raw: state.raw, reading }).pending;
        postMessage({ type: 'assist', revision, session: requestSession, answer,
            displayedAssist: displayed, autoApply, reading, state: snapshot() });
    }

    async function run(complete, op, id) {
        let value;
        try {
            value = await complete({ ...input, op });
        } catch {
            // Assistance failure must not interfere with ordinary conversion.
        }
        if (requested !== generation) return;
        if (op === 'correction') correctionDone = true;
        else predictionDone = true;
        if (value?.text && (value.isEnglishFallback || !state.candidates.some(row => row.text + row.suffix === value.text))) {
            answers.set(id, { ...value, id });
        }
        if (correctionDone && predictionDone) clearTimeout(assistTimer);
        show();
    }

    const { waitMs } = live.assist({ op: 'ready', predictionDone, correctionDone });
    // Avoid starting model work for intermediate readings during continuous input.
    assistTimer = setTimeout(() => {
        if (requested !== generation) return;
        let complete;
        try {
            if (request.assist) {
                complete = request.assist;
            } else {
                if (!assistClient) {
                    const buf = request.copyModel?.();
                    if (!buf) return;
                    assistClient = createAssistClient(buf, loadState => postMessage({ type: 'assist-load', state: loadState }));
                }
                complete = assistClient;
            }
        } catch {
            postMessage({ type: 'assist-load', state: 'failed' });
            return;
        }
        started = performance.now();
        const scheduleWait = () => {
            const remaining = waitMs - Math.floor(performance.now() - started);
            if (remaining > 0) {
                assistTimer = setTimeout(scheduleWait, remaining);
                return;
            }
            show();
        };
        assistTimer = setTimeout(scheduleWait, waitMs);
        if (plan.correction) void run(complete, 'correction', assist.typoCorrection);
        if (plan.prediction) void run(complete, 'prediction', assist.predictive);
    }, ASSIST_IDLE_MS);
}

self.addEventListener('message', async ({ data }) => {
    const { revision, key, session: messageSession, batch } = data;
    let { value } = data;
    try {
        const [request, live] = await loading;
        const startedAt = performance.now();
        if (key === 'settings' && value) {
            invalidateAssist();
            const correction = value.correction !== false;
            const prediction = value.prediction !== false;
            const englishFallback = value.englishFallback !== false;
            const next = typeof value.learning === 'string'
                ? live.learning({ mode: value.learning, target: false }) : learning;
            if (request.applySettings && (correction !== settings.correction
                || prediction !== settings.prediction
                || englishFallback !== settings.englishFallback
                || next.mode !== learning.mode)) {
                state = request.applySettings({ correction, prediction, englishFallback, learning: next.mode });
                selection = null;
            }
            settings = { ...settings, correction, prediction, englishFallback };
            learning = next;
            publishState('settings', revision, { settings, learning });
            return;
        }
        if (messageSession !== session && key === 'blur') {
            publishState('state', revision);
            return;
        }
        const sameSession = messageSession === session;
        const selectedBeforeEdit = sameSession && selection !== null ? candidatesWithAssist()[selection] : null;
        const selectionKey = ['space', 'up', 'down', 'select', 'enter', 'tab', 'autoApply'].includes(key);
        invalidateAssist(sameSession && selectionKey);
        if (messageSession !== session) {
            session = messageSession;
            startSession(request, live);
        }
        if (key === 'blur') {
            selection = null;
            publishState('state', revision);
            return;
        }
        if (key === 'forgetAll' || key === 'forget') {
            const row = state.candidates.find(row => row.id === value?.id);
            const cleared = key === 'forgetAll';
            if ((cleared && learning?.clear) || (!cleared && learning?.forget && row?.learningAllowed && row.id === value.id)) {
                state = cleared ? request('clearLearning') : request('forgetLearning', { candidateId: row.id });
                selection = null;
                if (state.learningChanged) persistLearning(request, cleared ? 'clear' : 'forget');
            }
            publishState('state', revision);
            return;
        }
        if (!['append', 'appendKana'].includes(key) || selection !== null) live.reset();
        if (!['adjustClause', 'space', 'up', 'down'].includes(key)) clauseBoundary = null;
        if (['append', 'appendKana', 'sample'].includes(key)) {
            if (key !== 'sample' && selection !== null && state.reading) {
                commit(request, selectedBeforeEdit ?? state.candidates[0], false);
            }
            appliedCorrection = null;
            selection = null;
            if (key === 'sample') {
                state = request('clear');
                state = request('context', { value: '' });
                committed = '';
                touchHints = [];
                lastInputMode = 'qwerty';
                live.reset();
                if (typeof value !== 'string' || !/^[a-zA-Z0-9@#\-_!?.,'"]{1,64}$/u.test(value)) value = 'ashitanokaigi';
                // Feed the entire sample in a single engine call instead of running
                // neural conversion once per character.
                state = request('append', { value });
            } else {
                let originKey = null;
                if (typeof value === 'object' && value !== null && typeof value.text === 'string') {
                    originKey = typeof value.originKey === 'string' ? value.originKey : null;
                    value = value.text;
                }
                const op = key === 'appendKana' ? 'appendDirect' : 'append';
                if (originKey) {
                    if (state.cursor === readingLength() && inputLength() < 256) {
                        touchHints.push({ index: inputLength(), origin: originKey });
                    }
                    lastInputMode = 'qwerty_swipe_sym';
                } else if (key === 'appendKana') {
                    lastInputMode = 'flick';
                } else if (!touchHints.length) {
                    lastInputMode = 'qwerty';
                }
                // Keep individual edits around a cursor split or where auto-commit
                // can free capacity before the rest of the run is appended.
                const canBatch = batch && state.cursor === readingLength()
                    && inputLength() + value.length <= 256;
                const edits = canBatch ? [...queuedAppends(value, key, request.autoCommit)] : [...value];
                const skipIntermediate = !canBatch && edits.length > 1;
                for (let index = 0; index < edits.length; index++) {
                    if (inputLength() >= 256) break;
                    const text = edits[index];
                    const isLast = index === edits.length - 1;
                    const fields = skipIntermediate && !isLast ? { value: text, skipCandidates: true } : { value: text };
                    state = request(op, fields);
                    if (!skipIntermediate || isLast) autoCommit(request, live);
                }
            }
        } else if (key === 'kanaModifier') {
            const previous = [...graphemes.segment(state.reading)][state.cursor - 1]?.segment;
            const replacement = value?.[previous];
            if (replacement && replacement !== previous) {
                selection = null;
                appliedCorrection = null;
                state = request('replacePreviousDirect', { value: replacement });
            }
        } else if (key === 'literal' || key === 'modeChange') {
            if (state.reading) commit(request, selectedBeforeEdit ?? state.candidates[0], false);
            if (key === 'literal') {
                committed += value;
                state = request('context', { value: conversionContext() });
            }
        } else if (key === 'space' || key === 'up' || key === 'down') {
            appliedCorrection = null;
            const count = candidatesWithAssist().length;
            if (count) {
                selection = live.select({
                    current: selection ?? 0,
                    candidates: count,
                    direction: key === 'up' ? 'previous' : 'next',
                });
            } else if (key === 'space' && !state.reading) {
                committed += ' ';
                state = request('context', { value: conversionContext() });
            }
        } else if (key === 'select' && value) {
            const row = candidatesWithAssist()[value.index];
            if (row?.id === value.id) {
                if (row.answer) adopt(request, live, row.answer);
                else commit(request, row, !row.englishFallback);
            }
        } else if (key === 'tab') {
            adopt(request, live, primaryAssist);
        } else if (key === 'autoApply') {
            const match = value?.revision === offerRevision && value?.id === primaryAssist?.id;
            if (match && selection === null && settings.correction && primaryAssist?.id === assist.typoCorrection
                && !live.decide({ action: 'pendingRomaji', raw: state.raw, reading: state.reading }).pending) {
                adopt(request, live, primaryAssist, false);
            }
        } else if (key === 'enter') {
            const selected = candidatesWithAssist()[selection ?? 0];
            if (selected?.answer) adopt(request, live, selected.answer);
            else if (state.reading) accept(request, live, selected);
            else {
                committed += '\n';
                state = request('context', { value: conversionContext() });
            }
        } else if (key === 'confirmAppliedCorrection') {
            appliedCorrection = null;
        } else if (key === 'cancel' && appliedCorrection) {
            state = request('undoCorrection');
            appliedCorrection = null;
            selection = null;
            publishState('state', revision);
            return;
        } else if (key === 'cancel' && selection !== null) {
            selection = null;
        } else if (key === 'cancel') {
            state = request('clear');
            touchHints = [];
        } else if (key === 'adjustClause' && state.reading && (value === -1 || value === 1)) {
            const boundary = clauseBoundary ?? selectedBeforeEdit?.inputCount ?? state.candidates[0]?.inputCount ?? inputLength();
            state = request('adjustClause', { inputCount: boundary, offset: value, value: state.raw });
            clauseBoundary = state.adjustedInputCount ?? boundary;
            selection = null;
            appliedCorrection = null;
        } else if (key === 'backspace' || key === 'delete' || key === 'left' || key === 'right') {
            selection = null;
            appliedCorrection = null;
            if (key === 'left' || key === 'right') {
                if (state.reading) state = request('move', { offset: key === 'left' ? -1 : 1 });
            } else {
                const deletion = live.decide({
                    action: key,
                    cursor: state.cursor,
                    total: readingLength(),
                }).delete;
                if (deletion === 'backward') {
                    state = request('backspace');
                    touchHints = touchHints.filter(h => h.index < inputLength());
                } else if (deletion === 'forward') {
                    state = request('delete');
                    touchHints = touchHints.filter(h => h.index < inputLength());
                }
                else if (key === 'backspace' && !state.reading) {
                    const last = graphemes.segment(committed).containing(committed.length - 1);
                    if (last) committed = committed.slice(0, last.index);
                    state = request('context', { value: conversionContext() });
                }
            }
        }
        if (key === 'enter' || (key === 'select' && selection === null)) {
            offered = [];
            primaryAssist = null;
        }
        const elapsedMs = Math.round(performance.now() - startedAt);
        const measureLatency = ['append', 'appendKana', 'sample', 'backspace', 'delete', 'adjustClause'].includes(key);
        publishState('state', revision, measureLatency ? { elapsedMs } : {});
        if (['append', 'appendKana', 'kanaModifier', 'sample', 'backspace', 'delete', 'left', 'right', 'autoApply'].includes(key)
            || (appliedCorrection && ['tab', 'select'].includes(key))) {
            scheduleAssist(request, live, revision);
        }
    } catch (error) {
        postMessage({ type: 'error', revision, message: error.message });
    }
});
