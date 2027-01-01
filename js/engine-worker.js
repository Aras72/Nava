/*
 * Nava web v2 — dedicated Web Worker hosting one local wasm engine per worker instance:
 *   engine "asr"       → wasm/tinyasr.wasm       (local speech-to-text)
 *   engine "translate" → wasm/tinytranslate.wasm (local translation)
 *
 * The main thread creates one worker lazily per engine (`local-engines.js`). Model bytes are
 * decompressed and decoded here so the UI thread never blocks on a 30 MB pack or a
 * transcription pass.
 */

import {
  AsrService,
  TranslateService,
  WasmAsr,
  WasmTranslate,
  createWorkerRuntime
} from './engine-protocol.js';

let runtime = null;

function wasmUrl(engine) {
  const file = engine === 'translate' ? 'tinytranslate.wasm' : 'tinyasr.wasm';
  return new URL(`../wasm/${file}`, import.meta.url).href;
}

async function loadService(engine) {
  const url = wasmUrl(engine);
  const res = await fetch(url);
  if (!res.ok) throw new Error(`could not load ${url} (HTTP ${res.status})`);
  const bytes = await res.arrayBuffer();
  if (engine === 'translate') {
    return new TranslateService({ instantiate: () => WasmTranslate.instantiate(bytes) });
  }
  return new AsrService({ instantiate: () => WasmAsr.instantiate(bytes) });
}

self.onmessage = (event) => {
  const msg = event.data;
  if (!msg || typeof msg.id === 'undefined' || typeof msg.cmd !== 'string') return;
  if (!runtime) {
    const engine = msg.engine === 'translate' ? 'translate' : 'asr';
    runtime = createWorkerRuntime({ engine, loadService: () => loadService(engine) });
  }
  runtime.post(msg, (reply) => {
    self.postMessage(reply);
  });
};
