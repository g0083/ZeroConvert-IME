import { loadAssistEngine } from './dictionary-engine.mjs';

let engine;
self.addEventListener('message', async ({ data: { type, model, id, input } }) => {
    if (type === 'initialize') {
        try {
            // Multi-threaded Emscripten Wasm needs only a modest budget cushion over native.
            engine = await loadAssistEngine(undefined, undefined, 1.5, model);
            postMessage({ loadState: 'ready' });
        } catch {
            postMessage({ loadState: 'failed' });
        }
        return;
    }
    try {
        postMessage({ id, answer: engine(input) });
    } catch {
        postMessage({ id, answer: null });
    }
});
