use anyhow::{Context as _, Result};
use tao::{
    event_loop::EventLoop,
    platform::windows::{WindowBuilderExtWindows, WindowExtWindows},
    window::{Window, WindowBuilder},
};
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        SetWindowLongW, GWL_EXSTYLE, GWL_STYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
        WS_POPUP,
    },
};
use wry::{WebContext, WebViewBuilder};

use crate::UserEvent;

pub fn create_ruby_window(event_loop: &EventLoop<UserEvent>) -> Result<Window> {
    let window = WindowBuilder::new()
        .with_decorations(false)
        .with_title("Ruby")
        .with_focused(false)
        .with_visible(false)
        .with_undecorated_shadow(false)
        .with_transparent(true)
        .build(event_loop)
        .context("Failed to create ruby window")?;

    let hwnd = window.hwnd() as *mut std::ffi::c_void;

    unsafe {
        let exnewstyle = WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOPMOST.0;
        SetWindowLongW(HWND(hwnd), GWL_EXSTYLE, exnewstyle as i32);

        let style = WS_POPUP.0;
        SetWindowLongW(HWND(hwnd), GWL_STYLE, style as i32);
    };

    Ok(window)
}

pub fn create_ruby_webview<'a>(web_context: &'a mut WebContext) -> Result<WebViewBuilder<'a>> {
    const CORRECTION_DIFF_SCRIPT: &str = include_str!("correction_diff.js");
    let html = r##"
        <html>
            <head>
                <style>
                    body, html {
                        overscroll-behavior: none;
                        width: 100%;
                        height: 100%;
                    }
                    body {
                        margin: 0;
                        /* Keep the left inset in sync with RUBY_READING_LEFT_INSET_LOGICAL. */
                        padding: 5px 7px 4px 7px;
                        filter: drop-shadow(2px 2px 3px rgba(0, 0, 0, 0.16));
                        box-sizing: border-box;
                        display: flex;
                        align-items: flex-end;
                        justify-content: center;
                        overflow: hidden;
                    }
                    main {
                        position: relative;
                        width: fit-content;
                        min-width: 44px;
                        max-width: 100%;
                        min-height: 34px;
                        padding: 6px 12px;
                        border: 1px solid #E4E4E4;
                        border-radius: 15px;
                        background-color: #FFFFFF;
                        box-sizing: border-box;
                        color: #111827;
                        font-family: "Yu Gothic UI", "Meiryo", sans-serif;
                        font-size: 16px;
                        line-height: 1.35;
                        text-align: left;
                        white-space: normal;
                        overflow: visible;
                        user-select: none;
                        pointer-events: none;
                    }
                    #reading { display: block; max-width: 100%; }
                    .reading-text { display: block; overflow: hidden; white-space: nowrap; padding: 0 2px; }
                    .reading-caret {
                        display: inline-block;
                        width: 0;
                        height: 1.1em;
                        vertical-align: -0.15em;
                        position: relative;
                        pointer-events: none;
                    }
                    .reading-caret::after {
                        content: "";
                        position: absolute;
                        left: -1px;
                        top: 0;
                        bottom: 0;
                        width: 2px;
                        border-radius: 1px;
                        background-color: var(--ime-accent, #2563EB);
                    }
                    .ai-assist-pill {
                        display: flex;
                        align-items: center;
                        gap: 8px;
                        margin-bottom: 4px;
                        padding: 4px 7px;
                        border-radius: 6px;
                        font-size: 12px;
                        line-height: 1.5;
                        background-color: #EEF2FF;
                        color: #4338CA;
                        border: 1px solid #C7D2FE;
                        box-sizing: border-box;
                        white-space: normal;
                        pointer-events: auto;
                        cursor: pointer;
                        transition: filter 120ms ease;
                    }
                    .ai-assist-pill:hover {
                        filter: brightness(0.96);
                    }
                    .assist-change { flex: 1; min-width: 0; overflow-wrap: anywhere; }
                    .assist-original { opacity: .8; }
                    .assist-replacement { font-weight: 600; }
                    .assist-replacement mark { background: #DDE5FF; color: inherit; border-radius: 2px; }
                    .assist-action { flex-shrink: 0; white-space: nowrap; font-size: 11px; }
                    .assist-undo-action { pointer-events: auto; cursor: pointer; }
                    .ai-assist-tab {
                        display: inline-block;
                        margin-right: 3px;
                        padding: 0 4px;
                        font-size: 10px;
                        font-weight: bold;
                        border-radius: 3px;
                        background-color: #FFFFFF;
                        color: #4338CA;
                        border: 1px solid #A5B4FC;
                    }

                    /* Translation Mode Card Styles */
                    main.translation-mode {
                        width: auto;
                        min-width: 340px;
                        max-width: 460px;
                        padding: 10px 14px;
                        border-radius: 12px;
                        background-color: var(--ime-background, #ffffff);
                        border: 1px solid var(--ime-border, #cbd5e1);
                        color: var(--ime-text, #0f172a);
                        box-shadow: 0 10px 30px rgba(0, 0, 0, 0.28), 0 2px 8px rgba(0, 0, 0, 0.12);
                    }
                    main.translation-mode::after {
                        display: none !important;
                    }
                    .translation-card {
                        display: flex;
                        flex-direction: column;
                        gap: 8px;
                        width: 420px;
                        max-width: 100%;
                        box-sizing: border-box;
                    }
                    .translation-header {
                        display: flex;
                        align-items: center;
                        justify-content: space-between;
                        font-size: 11px;
                        color: var(--ime-muted, #64748b);
                    }
                    .translation-badge {
                        background: var(--ime-selection, #dbeafe);
                        color: var(--ime-accent, #2563eb);
                        padding: 2px 7px;
                        border-radius: 5px;
                        font-weight: 700;
                        font-size: 11px;
                        letter-spacing: 0.3px;
                    }
                    .translation-status {
                        font-size: 11px;
                        color: var(--ime-muted, #64748b);
                    }
                    .translation-content {
                        display: flex;
                        flex-direction: column;
                        gap: 4px;
                        margin: 2px 0;
                    }
                    .translation-row {
                        display: flex;
                        align-items: flex-start;
                        gap: 8px;
                        font-size: 14px;
                        line-height: 1.4;
                    }
                    .translation-label {
                        font-size: 11px;
                        font-weight: 600;
                        color: var(--ime-muted, #64748b);
                        min-width: 44px;
                        padding-top: 2px;
                        flex-shrink: 0;
                    }
                    .translation-label.en-label {
                        font-weight: 700;
                        color: var(--ime-accent, #2563eb);
                    }
                    .translation-text {
                        flex: 1;
                        min-width: 0;
                        font-weight: 500;
                        white-space: pre-wrap;
                        overflow-wrap: anywhere;
                        max-height: 112px;
                        overflow-y: auto;
                        color: var(--ime-text, #0f172a);
                    }
                    .translation-text.en-text {
                        font-weight: 600;
                        color: var(--ime-accent, #2563eb);
                    }
                    .translation-text.loading {
                        color: var(--ime-muted, #64748b);
                        font-style: italic;
                        font-weight: 400;
                    }
                    .translation-footer {
                        display: flex;
                        align-items: center;
                        justify-content: space-between;
                        font-size: 11px;
                        color: var(--ime-muted, #64748b);
                        border-top: 1px solid var(--ime-border, #e2e8f0);
                        padding-top: 6px;
                        margin-top: 2px;
                    }
                    .translation-shortcuts {
                        display: flex;
                        gap: 10px;
                        align-items: center;
                    }
                    .translation-shortcuts .key {
                        background: var(--ime-surface, #f1f5f9);
                        border: 1px solid var(--ime-border, #cbd5e1);
                        border-radius: 4px;
                        padding: 1px 5px;
                        font-size: 10px;
                        font-family: monospace;
                        color: var(--ime-text, #0f172a);
                    }
                    .translation-model {
                        font-size: 11px;
                        color: var(--ime-muted, #64748b);
                        font-weight: 600;
                    }

                    :root main.translation-mode {
                        background: var(--ime-background);
                        border-color: var(--ime-border);
                        color: var(--ime-text);
                    }
                    :root .translation-badge {
                        background: var(--ime-selection);
                        color: var(--ime-accent);
                    }
                    :root .translation-shortcuts .key {
                        background: var(--ime-surface);
                        border-color: var(--ime-border);
                        color: var(--ime-text);
                    }
                    :root .translation-footer {
                        border-top-color: var(--ime-border);
                    }
                    :root .translation-text.en-text {
                        color: var(--ime-accent);
                    }
                    :root .translation-label.en-label {
                        color: var(--ime-accent);
                    }
                    :root .translation-status,
                    :root .translation-label,
                    :root .translation-model,
                    :root .translation-text.loading,
                    :root .translation-footer {
                        color: var(--ime-muted);
                    }
                    #measurement {
                        position: fixed;
                        left: 0;
                        top: 0;
                        display: block;
                        width: max-content;
                        overflow: visible;
                        font-family: "Yu Gothic UI", "Meiryo", sans-serif;
                        font-size: 16px;
                        line-height: 1.35;
                        text-align: left;
                        white-space: normal;
                        visibility: hidden;
                        pointer-events: none;
                        box-sizing: border-box;
                    }
                    main::after {
                        content: "";
                        position: absolute;
                        left: 50%;
                        top: 100%;
                        width: 1px;
                        height: 4px;
                        background-color: #A3A3A3;
                        transform: translateX(-50%);
                    }

                    @media (prefers-color-scheme: dark) {
                        main {
                            border-color: #424242;
                            background-color: #1E1E1E;
                            color: #FFFFFF;
                        }
                        main::after {
                            background-color: #6B7280;
                        }
                        .ai-assist-pill {
                            background-color: #312E81;
                            color: #C7D2FE;
                            border-color: #4338CA;
                        }
                        .assist-replacement mark { background: #4338CA; }
                        .ai-assist-tab {
                            background-color: #1E1B4B;
                            color: #E0E7FF;
                            border-color: #6366F1;
                        }
                        .reading-caret::after {
                            background-color: var(--ime-accent, #60A5FA);
                        }
                        main.translation-mode {
                            background-color: #1e1e24;
                            border-color: #3f3f4e;
                            color: #f8fafc;
                        }
                        .translation-badge {
                            background: #1e3a8a;
                            color: #93c5fd;
                        }
                        .translation-header,
                        .translation-status,
                        .translation-label {
                            color: #94a3b8;
                        }
                        .translation-label.en-label {
                            color: #60a5fa;
                        }
                        .translation-text {
                            color: #f8fafc;
                        }
                        .translation-text.en-text {
                            color: #60a5fa;
                        }
                        .translation-text.loading {
                            color: #94a3b8;
                        }
                        .translation-footer {
                            border-top-color: #3f3f4e;
                            color: #94a3b8;
                        }
                        .translation-shortcuts .key {
                            background: #2b2b36;
                            border-color: #3f3f4e;
                            color: #f8fafc;
                        }
                        .translation-model {
                            color: #94a3b8;
                        }
                    }
                </style>
                <script>
__CORRECTION_DIFF_SCRIPT__
                </script>
                <script>
                    let currentRequestId = 0;
                    let measureFrame = null;
                    let resizeObserver = null;
                    function computeMaxOverlayWidth() {
                        const avail = Number.isFinite(screen.availWidth) && screen.availWidth > 0
                            ? screen.availWidth
                            : 1280;
                        return Math.max(160, Math.min(720, avail - 16));
                    }

                    function cssPixels(style, property) {
                        const value = Number.parseFloat(style.getPropertyValue(property));
                        return Number.isFinite(value) ? value : 0;
                    }

                    function horizontalBox(style) {
                        return cssPixels(style, 'padding-left')
                            + cssPixels(style, 'padding-right')
                            + cssPixels(style, 'border-left-width')
                            + cssPixels(style, 'border-right-width');
                    }

                    function verticalBox(style) {
                        return cssPixels(style, 'padding-top')
                            + cssPixels(style, 'padding-bottom')
                            + cssPixels(style, 'border-top-width')
                            + cssPixels(style, 'border-bottom-width');
                    }

                    function scheduleMeasureRuby() {
                        measureRuby();
                    }

                    function measureRuby() {
                        const readingElement = document.getElementById('reading');
                        const measurementElement = document.getElementById('measurement');
                        const main = document.querySelector('main');
                        const body = document.body;
                        if (!readingElement || !measurementElement || !main || !body) {
                            return;
                        }

                        const isTranslation = main.classList.contains('translation-mode');
                        const mainStyle = window.getComputedStyle(main);
                        const bodyStyle = window.getComputedStyle(body);
                        const maxOverlayWidth = computeMaxOverlayWidth();
                        const bodyHorizontal = horizontalBox(bodyStyle);
                        const bodyVertical = verticalBox(bodyStyle);
                        const mainHorizontal = horizontalBox(mainStyle);
                        const mainVertical = verticalBox(mainStyle);
                        const maxContentWidth = isTranslation
                            ? Math.max(380, maxOverlayWidth - mainHorizontal - bodyHorizontal)
                            : Math.max(80, maxOverlayWidth - mainHorizontal - bodyHorizontal);

                        measurementElement.style.width = 'max-content';
                        measurementElement.style.maxWidth = maxContentWidth + 'px';
                        const intrinsicRect = measurementElement.getBoundingClientRect();
                        const measurementWidth = Math.min(
                            maxContentWidth,
                            Math.max(
                                Math.min(measurementElement.scrollWidth, maxContentWidth),
                                intrinsicRect.width
                            )
                        );
                        const resolvedContentWidth = Math.ceil(measurementWidth);

                        // Re-measure height at the exact resolved content width so wrapped
                        // elements (such as .ai-assist-pill) never clip at the top edge.
                        measurementElement.style.width = resolvedContentWidth + 'px';
                        const wrappedRect = measurementElement.getBoundingClientRect();

                        // Buffer for 150%+ DPI subpixel rounding and the 2px reading caret.
                        const safetyWidth = isTranslation ? 2 : 6;
                        const safetyHeight = 4;

                        const desiredMainWidth = Math.max(
                            resolvedContentWidth + mainHorizontal + safetyWidth,
                            cssPixels(mainStyle, 'min-width')
                        );
                        const width = Math.min(
                            maxOverlayWidth,
                            Math.ceil(desiredMainWidth + bodyHorizontal)
                        );

                        let contentHeight = Math.max(
                            wrappedRect.height,
                            measurementElement.scrollHeight
                        );
                        if (Math.abs(window.innerWidth - width) <= 4) {
                            contentHeight = Math.max(
                                contentHeight,
                                readingElement.getBoundingClientRect().height,
                                readingElement.scrollHeight
                            );
                        }
                        const desiredMainHeight = Math.max(
                            contentHeight + mainVertical + safetyHeight,
                            cssPixels(mainStyle, 'min-height')
                        );
                        const height = Math.ceil(desiredMainHeight + bodyVertical);

                        if (!Number.isFinite(width) || !Number.isFinite(height)) {
                            return;
                        }

                        window.ipc.postMessage(JSON.stringify({
                            type: 'ruby-resize',
                            requestId: currentRequestId,
                            width,
                            height
                        }));
                        ensureReadingCaretVisible();
                    }

                    function ensureReadingCaretVisible() {
                        const container = document.querySelector('#reading .reading-text');
                        const caret = container ? container.querySelector('.reading-caret') : null;
                        if (!container) {
                            return;
                        }
                        if (!caret || container.scrollWidth <= container.clientWidth) {
                            container.scrollLeft = 0;
                            return;
                        }
                        const containerRect = container.getBoundingClientRect();
                        const caretRect = caret.getBoundingClientRect();
                        const caretOffset = (caretRect.left - containerRect.left) + container.scrollLeft;
                        const margin = 16;
                        if (caretOffset < container.scrollLeft + margin) {
                            container.scrollLeft = Math.max(0, caretOffset - margin);
                        } else if (caretOffset > container.scrollLeft + container.clientWidth - margin) {
                            container.scrollLeft = caretOffset - container.clientWidth + margin;
                        }
                    }

                    function escapeHtml(str) {
                        return String(str).replace(/[&<>"']/g, function(m) {
                            switch (m) {
                                case '&': return '&amp;';
                                case '<': return '&lt;';
                                case '>': return '&gt;';
                                case '"': return '&quot;';
                                case "'": return '&#39;';
                                default: return m;
                            }
                        });
                    }

                    function renderReadingWithCursor(text, cursor) {
                        if (!text || cursor === null || cursor === undefined) {
                            return escapeHtml(text);
                        }
                        const chars = Array.from(String(text));
                        const clamped = Math.max(0, Math.min(chars.length, cursor));
                        const before = chars.slice(0, clamped).join('');
                        const after = chars.slice(clamped).join('');
                        return escapeHtml(before)
                            + '<span class="reading-caret" aria-hidden="true"></span>'
                            + escapeHtml(after);
                    }

                    function correctionDiff(source, replacement) {
                        return window.CorrectionDiff.correctionDiff(source, replacement, {
                            escapeHtml: escapeHtml,
                        });
                    }

                    function updateReading(reading, requestId) {
                        const readingElement = document.getElementById('reading');
                        const measurementElement = document.getElementById('measurement');
                        const main = document.querySelector('main');
                        if (!readingElement || !measurementElement) {
                            return;
                        }

                        const numericRequestId = Number(requestId);
                        currentRequestId = Number.isFinite(numericRequestId)
                            ? numericRequestId
                            : currentRequestId + 1;
                        const text = typeof reading === 'string' ? reading : '';
                        
                        let readingText = text, assist = null, cursorPos = null;
                        let translationData = null;
                        // Structured presentation travels in the existing reading envelope.
                        // Legacy tab hints remain readable during a rolling binary update.
                        try {
                            const value = JSON.parse(text);
                            if (value && value.translationMode) {
                                translationData = value;
                            } else if (value && typeof value === 'object' && typeof value.reading === 'string' && (value.assist || typeof value.cursor === 'number')) {
                                readingText = value.reading;
                                assist = value.assist || null;
                                if (typeof value.cursor === 'number' && Number.isFinite(value.cursor)) {
                                    cursorPos = Math.trunc(value.cursor);
                                }
                            }
                        } catch (_) {}

                        readingElement.innerHTML = '';

                        if (translationData) {
                            if (main) main.classList.add('translation-mode');
                            const ja = translationData.source || '';
                            const en = translationData.translation || '';
                            const errorKind = String(translationData.translationError || '');
                            const hasError = errorKind !== '';
                            const isLoading = !en && !hasError;
                            const modelStr = String(translationData.model || '0.8b').toLowerCase();
                            const modelTag = modelStr.includes('2b') ? '2B' : '0.8B';
                            const targetStr = String(translationData.target || 'auto');
                            const sourceLabel = targetStr === 'en' ? '入力:' : '日本語:';
                            const resultLabel = targetStr === 'en' ? '英訳:' : targetStr === 'ja' ? '日本語訳:' : '英訳:';

                            const errorDetail = errorKind === 'timeout'
                                ? '翻訳がタイムアウトしました。入力し直して再試行してください'
                                : '翻訳サーバーを準備できませんでした。しばらく待ってから再試行してください';
                            const errorStatus = errorKind === 'timeout' ? '翻訳タイムアウト' : '翻訳サーバー未準備';

                            const statusText = hasError
                                ? errorStatus
                                : (isLoading ? (ja ? '翻訳中' : '入力待ち') : 'リアルタイム英訳入力中');

                            const jaText = ja || '入力待ち…';
                            const enText = hasError
                                ? errorDetail
                                : (isLoading ? '翻訳中…' : en);
                            const loadingClass = isLoading ? ' loading' : '';

                            readingElement.innerHTML =
                                '<div class="translation-card">' +
                                    '<div class="translation-header">' +
                                        '<span class="translation-badge">翻訳モード (PLaMo 3)</span>' +
                                        '<span class="translation-status">' + escapeHtml(statusText) + '</span>' +
                                    '</div>' +
                                    '<div class="translation-content">' +
                                        '<div class="translation-row ja">' +
                                            '<span class="translation-label">' + escapeHtml(sourceLabel) + '</span>' +
                                            '<span class="translation-text ja-text">' + escapeHtml(jaText) + '</span>' +
                                        '</div>' +
                                        '<div class="translation-row en">' +
                                            '<span class="translation-label en-label">' + escapeHtml(resultLabel) + '</span>' +
                                            '<span class="translation-text en-text' + loadingClass + '">' + escapeHtml(enText) + '</span>' +
                                        '</div>' +
                                    '</div>' +
                                    '<div class="translation-footer">' +
                                        '<div class="translation-shortcuts">' +
                                            '<span><span class="key">Enter</span> 確定</span>' +
                                            '<span><span class="key">Esc</span> 取消</span>' +
                                            '<span><span class="key">Ctrl+T</span> 終了</span>' +
                                        '</div>' +
                                        '<span class="translation-model">' + escapeHtml(modelTag) + '</span>' +
                                    '</div>' +
                                '</div>';
                        } else {
                            if (main) main.classList.remove('translation-mode');
                            if (!assist && text.includes('\t')) {
                                const parts = text.split('\t');
                                readingText = parts[0];
                                assist = { status: parts[1].startsWith('🔮') ? 'prediction' : 'proposal',
                                    source: readingText, replacement: parts[1].replace(/^[💡🔮]\s*/u, '').replace(' [Tab]', '') };
                            }
                            if (assist && typeof assist.replacement === 'string') {
                                const applied = assist.status === 'applied';
                                const prediction = assist.status === 'prediction';
                                const translation = assist.status === 'translation';
                                const diff = correctionDiff(String(assist.source || readingText), assist.replacement);
                                const change = translation ? '英訳: ' + escapeHtml(assist.replacement) : prediction ? escapeHtml(typeof assist.continuation === 'string' && assist.continuation ? assist.continuation : assist.replacement) :
                                    '<span class="assist-original">' + escapeHtml(diff.original) + '</span> → ' +
                                    '<span class="assist-replacement">' + diff.replacement + '</span>';
                                let assistHtml = '<span class="ai-assist-pill" role="status">' +
                                    '<span class="assist-change">' + change + '</span>' +
                                    '<span class="assist-action">' + (applied ? '補正済み · ' : '') +
                                    '<span class="ai-assist-tab">' + (applied ? 'Esc' : 'Tab') + '</span>' +
                                    (applied ? '戻す' : prediction || translation ? 'で確定' : 'で補正') + '</span></span>';
                                if ((prediction || assist.status === 'proposal') && assist.undoAvailable) {
                                    assistHtml += '<span class="assist-action assist-undo-action" role="button">補正済み · Escで戻す</span>';
                                }
                                readingElement.innerHTML += assistHtml;
                            }
                            readingElement.innerHTML += '<span class="reading-text">' + renderReadingWithCursor(readingText, cursorPos) + '</span>';
                        }

                        // Measure the actual styled badges, including their margins,
                        // padding and borders. A plain-text approximation can be a few
                        // pixels too narrow, causing the entire inline-block assist
                        // pill to be replaced by the reading's ellipsis.
                        measurementElement.innerHTML = readingElement.innerHTML;

                        scheduleMeasureRuby();
                    }

                    window.addEventListener('DOMContentLoaded', () => {
                        const main = document.querySelector('main');
                        if (window.ResizeObserver && main) {
                            resizeObserver = new ResizeObserver(scheduleMeasureRuby);
                            resizeObserver.observe(main);
                        }

                        const readingRoot = document.getElementById('reading');
                        if (readingRoot) {
                            readingRoot.addEventListener('click', (event) => {
                                const targetEl = event.target instanceof Element
                                    ? event.target
                                    : event.target && event.target.parentElement;
                                const undoAction = targetEl
                                    ? targetEl.closest('.assist-undo-action')
                                    : null;
                                if (undoAction) {
                                    event.preventDefault();
                                    event.stopPropagation();
                                    if (window.ipc && typeof window.ipc.postMessage === 'function') {
                                        window.ipc.postMessage(JSON.stringify({ type: 'ruby-assist-undo' }));
                                    }
                                    return;
                                }
                                const pill = targetEl
                                    ? targetEl.closest('.ai-assist-pill')
                                    : null;
                                if (!pill) {
                                    return;
                                }
                                event.preventDefault();
                                event.stopPropagation();
                                if (window.ipc && typeof window.ipc.postMessage === 'function') {
                                    window.ipc.postMessage(JSON.stringify({ type: 'ruby-assist-click' }));
                                }
                            });
                        }

                        scheduleMeasureRuby();
                    });
                </script>
            </head>
            <body>
                <main>
                    <span id="reading"></span>
                </main>
                <div id="measurement" aria-hidden="true"></div>
            </body>
        </html>"##
        .replace("__CORRECTION_DIFF_SCRIPT__", CORRECTION_DIFF_SCRIPT);
    let webview_builder = WebViewBuilder::with_web_context(web_context)
        .with_transparent(true)
        .with_html(html);

    Ok(webview_builder)
}
