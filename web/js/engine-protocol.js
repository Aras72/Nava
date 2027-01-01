/*
 * Nava web v2 — shared WebAssembly engine bindings and worker protocol.
 *
 * Runs inside `engine-worker.js` (Web Worker) and under Node in the test suite, so it has
 * no DOM access. Two pure-Rust engines compiled to wasm32-unknown-unknown live behind a
 * tiny C ABI (no wasm-bindgen):
 *   wasm/tinyasr.wasm       — local speech-to-text (vendor/tinyasr)
 *   wasm/tinytranslate.wasm — local translation  (vendor/tinytranslate)
 */

const textDecoder = new TextDecoder();
const textEncoder = new TextEncoder();

/** ABI version the JS side speaks; must match ABI_VERSION in web-wasm/`. */
export const WASM_ABI_VERSION = 1;

/** Decompress gzip bytes (from `DecompressionStream('gzip')`, iOS Safari 16.4+). */
export async function decompressGzip(input) {
  const bytes = input instanceof Uint8Array
    ? input
    : (input instanceof ArrayBuffer ? new Uint8Array(input) : new Uint8Array(input.buffer, input.byteOffset, input.byteLength));
  if (!bytes || !bytes.length) throw new Error('empty gzip data');
  if (bytes.length < 2 || bytes[0] !== 0x1f || bytes[1] !== 0x8b) throw new Error('not gzip data');
  if (typeof DecompressionStream === 'undefined') {
    throw new Error('This browser is too old for on-device models (iOS 16.4+ / a modern browser is required)');
  }
  const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream('gzip'));
  const out = await new Response(stream).arrayBuffer();
  return new Uint8Array(out);
}

/** Compile + instantiate a wasm module from bytes (or an already compiled module). */
export async function instantiateWasm(bytesOrModule) {
  let mod = bytesOrModule;
  if (!(mod instanceof WebAssembly.Module)) mod = await WebAssembly.compile(bytesOrModule);
  const instance = await WebAssembly.instantiate(mod, {});
  return instance;
}

function checkAbi(versionWord, label) {
  const abi = Number(versionWord) & 0xffff;
  if (abi !== WASM_ABI_VERSION) {
    throw new Error(`${label} wasm ABI mismatch (got ${abi}, expected ${WASM_ABI_VERSION}) — reload the app`);
  }
  return Number(versionWord) >>> 16;
}

// ---------------------------------------------------------------------------
// Shared wasm memory I/O
// ---------------------------------------------------------------------------

class WasmBase {
  constructor(instance) {
    this.instance = instance;
    this.exp = instance.exports;
  }

  memoryBytes() {
    try { return this.exp.memory.buffer.byteLength; } catch { return 0; }
  }

  /** Copy bytes into wasm memory and return the pointer (free with freeWasm). */
  writeBytes(bytes) {
    const len = bytes.length;
    if (!len) return 0;
    const ptr = this.exp.nava_alloc(len);
    if (!ptr) throw new Error(`wasm out of memory (${len} bytes)`);
    new Uint8Array(this.exp.memory.buffer, ptr, len).set(bytes);
    return ptr;
  }

  freeWasm(ptr, len) {
    if (ptr) this.exp.nava_free(ptr, len);
  }

  readUtf8(ptr, len) {
    if (!ptr || !len) return '';
    // slice() copies out of wasm memory before any further call can grow/detach the buffer
    return textDecoder.decode(new Uint8Array(this.exp.memory.buffer, ptr, len).slice());
  }

  readResult() {
    return this.readUtf8(this.exp.nava_result_ptr(), this.exp.nava_result_len());
  }

  readError() {
    return this.readUtf8(this.exp.nava_error_ptr(), this.exp.nava_error_len()) || 'unknown wasm error';
  }
}

// ---------------------------------------------------------------------------
// tinyasr.wasm binding
// ---------------------------------------------------------------------------

export class WasmAsr extends WasmBase {
  static async instantiate(source) {
    return new WasmAsr(await instantiateWasm(source));
  }

  version() {
    const word = this.exp.asr_version();
    const lib = checkAbi(word, 'tinyasr');
    return { lib, abi: word & 0xffff };
  }

  loaded() {
    return !!this.exp.asr_loaded();
  }

  /** Load recognizer (.tzf, uncompressed) + silero_vad.onnx (uncompressed). Throws on failure. */
  load(asrBytes, vadBytes) {
    const a = asrBytes instanceof Uint8Array ? asrBytes : new Uint8Array(asrBytes);
    const v = vadBytes instanceof Uint8Array ? vadBytes : new Uint8Array(vadBytes);
    const ap = this.writeBytes(a);
    let vp = 0;
    try {
      vp = this.writeBytes(v);
      const ok = this.exp.asr_load(ap, a.length, vp, v.length);
      if (!ok) throw new Error(this.readError());
    } finally {
      this.freeWasm(ap, a.length);
      this.freeWasm(vp, v.length);
    }
    return true;
  }

  unload() {
    this.exp.asr_unload();
  }

  langs() {
    if (!this.exp.asr_langs()) return [];
    return this.readResult().split(',').filter(Boolean);
  }

  /** Begin a streaming transcription for microphone chunks. */
  recordStart(lang, beam = 0) {
    const lb = textEncoder.encode(String(lang || ''));
    if (!lb.length) throw new Error('missing language');
    const lp = this.writeBytes(lb);
    try {
      if (!this.exp.asr_record_start(lp, lb.length, beam >>> 0)) throw new Error(this.readError());
    } finally {
      this.freeWasm(lp, lb.length);
    }
    return true;
  }

  /** Append 16 kHz mono f32 samples to the active streaming transcription. */
  recordPush(pcm) {
    const f = pcm instanceof Float32Array ? pcm : new Float32Array(pcm);
    if (!f.length) return true;
    const len = f.length * 4;
    const bytes = new Uint8Array(f.buffer, f.byteOffset, len);
    const ptr = this.writeBytes(bytes);
    try {
      if (!this.exp.asr_record_push(ptr, f.length)) throw new Error(this.readError());
    } finally {
      this.freeWasm(ptr, len);
    }
    return true;
  }

  recordFinish() {
    if (!this.exp.asr_record_finish()) throw new Error(this.readError());
    return this.readResult();
  }

  recordAbort() {
    try { this.exp.asr_record_abort(); } catch { /* ignore */ }
  }

  /** One-shot transcription of a 16 kHz mono f32 clip. */
  transcribe(pcm, lang, beam = 0) {
    const f = pcm instanceof Float32Array ? pcm : new Float32Array(pcm);
    const lb = textEncoder.encode(String(lang || ''));
    const len = f.length * 4;
    const bytes = new Uint8Array(f.buffer, f.byteOffset, len);
    const pp = this.writeBytes(bytes);
    let lp = 0;
    try {
      lp = this.writeBytes(lb);
      if (!this.exp.asr_transcribe(pp, f.length, lp, lb.length, beam >>> 0)) throw new Error(this.readError());
      return this.readResult();
    } finally {
      this.freeWasm(pp, len);
      this.freeWasm(lp, lb.length);
    }
  }
}

// ---------------------------------------------------------------------------
// tinytranslate.wasm binding
// ---------------------------------------------------------------------------

export class WasmTranslate extends WasmBase {
  static async instantiate(source) {
    return new WasmTranslate(await instantiateWasm(source));
  }

  version() {
    const word = this.exp.tt_version();
    const lib = checkAbi(word, 'tinytranslate');
    return { lib, abi: word & 0xffff };
  }

  coreLoaded() {
    return !!this.exp.tt_core_loaded();
  }

  translatorLoaded() {
    return !!this.exp.tt_translator_loaded();
  }

  pair() {
    if (!this.exp.tt_pair()) return '';
    return this.readResult();
  }

  /** Load `core.ttpack` (uncompressed bytes). Replaces any previous core + translator. */
  loadCore(bytes) {
    const b = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
    const ptr = this.writeBytes(b);
    try {
      if (!this.exp.tt_core_load(ptr, b.length)) throw new Error(this.readError());
    } finally {
      this.freeWasm(ptr, b.length);
    }
    return true;
  }

  /** Build the directed translator from the four uncompressed language packs. */
  loadTranslator({ srcEmb, srcIn, tgtEmb, tgtOut }) {
    const parts = [srcEmb, srcIn, tgtEmb, tgtOut].map((p) => (p instanceof Uint8Array ? p : new Uint8Array(p)));
    const ptrs = [0, 0, 0, 0];
    try {
      for (let i = 0; i < 4; i++) {
        if (!parts[i] || !parts[i].length) throw new Error('missing language pack');
        ptrs[i] = this.writeBytes(parts[i]);
      }
      const ok = this.exp.tt_translator_load(ptrs[0], parts[0].length, ptrs[1], parts[1].length, ptrs[2], parts[2].length, ptrs[3], parts[3].length);
      if (!ok) throw new Error(this.readError());
    } finally {
      for (let i = 0; i < 4; i++) this.freeWasm(ptrs[i], parts[i] ? parts[i].length : 0);
    }
    return true;
  }

  unloadTranslator() {
    this.exp.tt_translator_unload();
  }

  unloadCore() {
    this.exp.tt_core_unload();
  }

  /** Translate UTF-8 text; returns the translated string. */
  translate(text, { beam = 0, isHtml = false, ctrlMask = 0 } = {}) {
    const tb = textEncoder.encode(String(text ?? ''));
    if (!tb.length) return '';
    const ptr = this.writeBytes(tb);
    try {
      if (!this.exp.tt_translate(ptr, tb.length, beam >>> 0, isHtml ? 1 : 0, (ctrlMask || 0) >>> 0)) {
        throw new Error(this.readError());
      }
      return this.readResult();
    } finally {
      this.freeWasm(ptr, tb.length);
    }
  }
}

// ---------------------------------------------------------------------------
// Services behind the worker protocol (stateful, one per worker)
// ---------------------------------------------------------------------------

function toBytes(input) {
  if (input instanceof Uint8Array) return input;
  if (input instanceof ArrayBuffer) return new Uint8Array(input);
  if (ArrayBuffer.isView(input)) return new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
  throw new Error('expected binary data');
}

/** Stateful speech service: load/reuse one pack, stream recording chunks, finish. */
export class AsrService {
  constructor({ instantiate, decompress = decompressGzip } = {}) {
    this.instantiate = instantiate; // async () => WasmAsr
    this.decompress = decompress;
    this.wasm = null;
    this.packId = '';
    this.recording = false;
  }

  async ensureWasm() {
    if (!this.wasm) this.wasm = await this.instantiate();
    return this.wasm;
  }

  async handle(cmd, args = {}) {
    switch (cmd) {
      case 'asr.version': {
        const w = await this.ensureWasm();
        return { version: w.version(), memoryBytes: w.memoryBytes() };
      }
      case 'asr.load': {
        const w = await this.ensureWasm();
        const packId = String(args.packId || 'custom');
        if (this.wasm.loaded() && this.packId === packId) {
          return { loaded: true, reused: true, packId, memoryBytes: w.memoryBytes() };
        }
        if (this.recording) throw new Error('recording in progress');
        let asrBytes = await this.decompress(toBytes(args.asrGz));
        let vadBytes = await this.decompress(toBytes(args.vadGz));
        w.load(asrBytes, vadBytes);
        asrBytes = null;
        vadBytes = null;
        this.packId = packId;
        return { loaded: true, reused: false, packId, memoryBytes: w.memoryBytes() };
      }
      case 'asr.unload': {
        if (this.wasm) this.wasm.unload();
        this.packId = '';
        this.recording = false;
        return { loaded: false };
      }
      case 'asr.recordStart': {
        const w = await this.ensureWasm();
        if (!w.loaded()) throw new Error('speech model is not loaded');
        w.recordStart(args.lang, args.beam || 0);
        this.recording = true;
        return { recording: true, lang: args.lang };
      }
      case 'asr.recordPush': {
        if (!this.wasm || !this.recording) throw new Error('no active recording');
        const pcm = args.pcm instanceof Float32Array ? args.pcm : new Float32Array(args.pcm);
        this.wasm.recordPush(pcm);
        return { samples: pcm.length };
      }
      case 'asr.recordFinish': {
        if (!this.wasm || !this.recording) throw new Error('no active recording');
        this.recording = false;
        const text = this.wasm.recordFinish();
        return { text };
      }
      case 'asr.recordAbort': {
        this.recording = false;
        if (this.wasm) this.wasm.recordAbort();
        return { aborted: true };
      }
      case 'asr.status': {
        return {
          loaded: !!(this.wasm && this.wasm.loaded()),
          packId: this.packId,
          recording: this.recording,
          memoryBytes: this.wasm ? this.wasm.memoryBytes() : 0
        };
      }
      default:
        throw new Error(`unknown command: ${cmd}`);
    }
  }
}

/** Stateful translation service: one shared core, one directed translator at a time. */
export class TranslateService {
  constructor({ instantiate, decompress = decompressGzip } = {}) {
    this.instantiate = instantiate;
    this.decompress = decompress;
    this.wasm = null;
    this.pair = '';
  }

  async ensureWasm() {
    if (!this.wasm) this.wasm = await this.instantiate();
    return this.wasm;
  }

  async handle(cmd, args = {}) {
    switch (cmd) {
      case 'tt.version': {
        const w = await this.ensureWasm();
        return { version: w.version(), memoryBytes: w.memoryBytes() };
      }
      case 'tt.loadCore': {
        const w = await this.ensureWasm();
        if (w.coreLoaded()) return { coreLoaded: true, reused: true, memoryBytes: w.memoryBytes() };
        const core = await this.decompress(toBytes(args.coreGz));
        w.loadCore(core);
        this.pair = '';
        return { coreLoaded: true, reused: false, memoryBytes: w.memoryBytes() };
      }
      case 'tt.loadTranslator': {
        const w = await this.ensureWasm();
        if (!w.coreLoaded()) throw new Error('translation core is not loaded');
        const src = String(args.src || '');
        const tgt = String(args.tgt || '');
        const key = `${src}>${tgt}`;
        if (this.pair === key && w.translatorLoaded()) {
          return { pair: key, reused: true, memoryBytes: w.memoryBytes() };
        }
        // Free the previous direction first so only one pair lives in wasm memory.
        w.unloadTranslator();
        this.pair = '';
        let srcEmb = await this.decompress(toBytes(args.srcEmbGz));
        let srcIn = await this.decompress(toBytes(args.srcInGz));
        let tgtEmb = await this.decompress(toBytes(args.tgtEmbGz));
        let tgtOut = await this.decompress(toBytes(args.tgtOutGz));
        try {
          w.loadTranslator({ srcEmb, srcIn, tgtEmb, tgtOut });
        } finally {
          srcEmb = srcIn = tgtEmb = tgtOut = null;
        }
        this.pair = key;
        return { pair: key, reused: false, memoryBytes: w.memoryBytes() };
      }
      case 'tt.unloadTranslator': {
        if (this.wasm) this.wasm.unloadTranslator();
        this.pair = '';
        return { pair: '' };
      }
      case 'tt.unload': {
        if (this.wasm) this.wasm.unloadCore();
        this.pair = '';
        return { coreLoaded: false };
      }
      case 'tt.translate': {
        const w = await this.ensureWasm();
        if (!w.translatorLoaded()) throw new Error('translator is not loaded');
        const text = w.translate(args.text, { beam: args.beam || 0, isHtml: !!args.isHtml, ctrlMask: args.ctrlMask || 0 });
        return { text };
      }
      case 'tt.status': {
        return {
          coreLoaded: !!(this.wasm && this.wasm.coreLoaded()),
          pair: this.wasm && this.wasm.translatorLoaded() ? (this.wasm.pair() || this.pair) : '',
          memoryBytes: this.wasm ? this.wasm.memoryBytes() : 0
        };
      }
      default:
        throw new Error(`unknown command: ${cmd}`);
    }
  }
}

/**
 * In-order message runtime used inside the Web Worker (and by the protocol tests):
 * every `{id, cmd, args}` is processed strictly after the previous one and answered with
 * `{id, ok, result}` or `{id, ok:false, error}`. Messages without an `id` are ignored.
 */
export function createWorkerRuntime({ engine, loadService }) {
  let servicePromise = null;
  let queue = Promise.resolve();
  async function processMessage(msg) {
    if (msg.cmd === 'ping') return { id: msg.id, ok: true, result: { engine, pong: true } };
    if (!servicePromise) servicePromise = Promise.resolve().then(loadService);
    try {
      const service = await servicePromise;
      const result = await service.handle(msg.cmd, msg.args || {});
      return { id: msg.id, ok: true, result };
    } catch (e) {
      return { id: msg.id, ok: false, error: String(e && e.message ? e.message : e) };
    }
  }
  function post(msg, reply) {
    if (!msg || typeof msg.id === 'undefined' || typeof msg.cmd !== 'string') return queue;
    queue = queue.then(async () => {
      const res = await processMessage(msg);
      if (typeof reply === 'function') reply(res);
    });
    return queue;
  }
  return { post, idle: () => queue };
}
