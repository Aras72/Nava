/*
 * Nava web v2 — main-thread manager for the on-device models and the wasm engine workers.
 *
 * - ModelStore keeps downloaded .gz packs in Cache Storage (`nava-models-v1`) so they survive
 *   reloads and app updates, and downloads them with real byte progress.
 * - EngineClient talks to one `engine-worker.js` worker per engine ('asr' / 'translate'),
 *   created lazily so the page stays light until the user actually uses the engine.
 * - LocalEngines ties them together: pack statuses, one-tap downloads, loading the right
 *   model pack into its worker, and the local translation provider for TranslationChain.
 */

import {
  MODEL_CACHE_NAME,
  MODEL_BASE_URL,
  MODEL_FILES,
  LOCAL_PACKS,
  LOCAL_PACK_BY_ID,
  normalizeLang,
  detectTextLang,
  resolveTranslatePair,
  translatePacksForPair
} from './nava-core.js';

/** Beam used for interactive translation (0 → wrapper default: Nava's beam 2). */
export const LOCAL_TRANSLATE_BEAM = 0;

function errorText(e) {
  return String(e && e.message ? e.message : e);
}

// ---------------------------------------------------------------------------
// ModelStore — Cache Storage for the gzipped model packs
// ---------------------------------------------------------------------------

export class ModelStore {
  constructor({
    cacheName = MODEL_CACHE_NAME,
    baseUrl = MODEL_BASE_URL,
    baseHref = (typeof location !== 'undefined' ? location.href : 'https://nava.invalid/'),
    cachesImpl = (typeof caches !== 'undefined' ? caches : null),
    fetchImpl = (...args) => globalThis.fetch(...args),
    storage = (typeof navigator !== 'undefined' ? navigator.storage : null)
  } = {}) {
    this.cacheName = cacheName;
    this.baseUrl = baseUrl;
    this.baseHref = baseHref;
    this.cachesImpl = cachesImpl;
    this.fetchImpl = fetchImpl;
    this.storage = storage;
    this.cache = null;
  }

  urlFor(name) {
    return new URL(this.baseUrl + name, this.baseHref).href;
  }

  async open() {
    if (!this.cachesImpl) throw new Error('Model storage is not available in this browser');
    if (!this.cache) this.cache = await this.cachesImpl.open(this.cacheName);
    return this.cache;
  }

  async hasFile(name) {
    try {
      const cache = await this.open();
      return !!(await cache.match(this.urlFor(name)));
    } catch {
      return false;
    }
  }

  async getGz(name) {
    const cache = await this.open();
    const res = await cache.match(this.urlFor(name));
    if (!res) return null;
    return new Uint8Array(await res.arrayBuffer());
  }

  async deleteFile(name) {
    const cache = await this.open();
    await cache.delete(this.urlFor(name));
  }

  /** Ask the browser to keep this origin's storage (best effort, never prompts on Safari). */
  async requestPersistence() {
    try {
      if (this.storage && typeof this.storage.persist === 'function' && typeof this.storage.persisted === 'function') {
        if (!(await this.storage.persisted())) await this.storage.persist();
      }
    } catch { /* optional */ }
  }

  /** Download one .gz model file with byte progress, verify it, and store it in Cache Storage. */
  async downloadFile(name, { onProgress = null } = {}) {
    const expected = MODEL_FILES[name] || 0;
    const url = this.urlFor(name);
    const res = await this.fetchImpl(url, { cache: 'no-store' });
    if (!res || !res.ok) throw new Error(`HTTP ${res ? res.status : 'error'} for ${name}`);
    const total = expected || Number(res.headers && res.headers.get ? res.headers.get('content-length') : 0) || 0;
    const chunks = [];
    let received = 0;
    if (res.body && typeof res.body.getReader === 'function') {
      const reader = res.body.getReader();
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        if (value && value.length) {
          chunks.push(value);
          received += value.length;
          if (onProgress) onProgress(received, total);
        }
      }
    } else {
      const buf = new Uint8Array(await res.arrayBuffer());
      chunks.push(buf);
      received = buf.length;
      if (onProgress) onProgress(received, total);
    }
    const out = new Uint8Array(received);
    let off = 0;
    for (const c of chunks) { out.set(c, off); off += c.length; }
    if (out.length < 2 || out[0] !== 0x1f || out[1] !== 0x8b) throw new Error(`${name}: downloaded file is not gzip`);
    if (expected && out.length !== expected) throw new Error(`${name}: incomplete download (${out.length} of ${expected} bytes)`);
    const cache = await this.open();
    await cache.put(url, new Response(out, {
      headers: { 'Content-Type': 'application/gzip', 'Content-Length': String(out.length) }
    }));
    return out.length;
  }
}

// ---------------------------------------------------------------------------
// EngineClient — promise RPC over module Web Workers
// ---------------------------------------------------------------------------

export class EngineClient {
  constructor({
    workerUrl = './js/engine-worker.js',
    baseHref = (typeof location !== 'undefined' ? location.href : 'https://nava.invalid/'),
    WorkerImpl = (typeof Worker !== 'undefined' ? Worker : null)
  } = {}) {
    this.workerUrl = workerUrl;
    this.baseHref = baseHref;
    this.WorkerImpl = WorkerImpl;
    this.workers = new Map();
    this.nextId = 1;
    this.onReset = null;
  }

  _ensure(engine) {
    let ctx = this.workers.get(engine);
    if (ctx) return ctx;
    if (!this.WorkerImpl) throw new Error('Web Workers are not available in this browser');
    const worker = new this.WorkerImpl(new URL(this.workerUrl, this.baseHref).href, { type: 'module' });
    const pending = new Map();
    worker.onmessage = (ev) => {
      const msg = ev.data;
      if (!msg || typeof msg.id === 'undefined') return;
      const p = pending.get(msg.id);
      if (!p) return;
      pending.delete(msg.id);
      if (msg.ok) p.resolve(msg.result);
      else p.reject(new Error(msg.error || 'engine error'));
    };
    worker.onerror = (ev) => {
      const err = new Error('The on-device engine stopped unexpectedly' + (ev && ev.message ? `: ${ev.message}` : ''));
      for (const p of pending.values()) p.reject(err);
      pending.clear();
      this.workers.delete(engine);
      if (this.onReset) { try { this.onReset(engine); } catch { /* ignore */ } }
    };
    ctx = { worker, pending };
    this.workers.set(engine, ctx);
    return ctx;
  }

  call(engine, cmd, args = {}, transfer = []) {
    let ctx;
    try {
      ctx = this._ensure(engine);
    } catch (e) {
      return Promise.reject(e);
    }
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      ctx.pending.set(id, { resolve, reject });
      try {
        ctx.worker.postMessage({ id, engine, cmd, args }, transfer);
      } catch (e) {
        ctx.pending.delete(id);
        reject(e);
      }
    });
  }

  terminate(engine) {
    const ctx = this.workers.get(engine);
    if (!ctx) return;
    this.workers.delete(engine);
    try { ctx.worker.terminate(); } catch { /* ignore */ }
    for (const p of ctx.pending.values()) p.reject(new Error('engine stopped'));
    ctx.pending.clear();
  }
}

// ---------------------------------------------------------------------------
// LocalEngines — pack statuses, downloads and worker orchestration
// ---------------------------------------------------------------------------

export class LocalEngines {
  constructor({ store = new ModelStore(), client = new EngineClient() } = {}) {
    this.store = store;
    this.client = client;
    this.listeners = new Set();
    this.status = new Map();
    for (const pack of LOCAL_PACKS) {
      this.status.set(pack.id, { state: 'missing', progress: 0, error: '' });
    }
    this.downloads = new Map();
    this.speechPromise = null;
    this.loadedSpeechPack = '';
    this.loadedCore = false;
    this.loadedPair = '';
    this.translateChain = Promise.resolve();
    if (this.client) {
      this.client.onReset = (engine) => {
        if (engine === 'asr') this.loadedSpeechPack = '';
        if (engine === 'translate') { this.loadedCore = false; this.loadedPair = ''; }
      };
    }
  }

  onChange(fn) {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  _emit(packId) {
    const st = this.status.get(packId);
    for (const fn of this.listeners) {
      try { fn(packId, st); } catch { /* listener error must not break downloads */ }
    }
  }

  getStatus(packId) {
    return this.status.get(packId) || { state: 'missing', progress: 0, error: '' };
  }

  isReady(packId) {
    return this.getStatus(packId).state === 'ready';
  }

  /** Check Cache Storage for every pack (fast) and update statuses. */
  async init() {
    for (const pack of LOCAL_PACKS) {
      const st = this.status.get(pack.id);
      if (st.state === 'downloading') continue;
      let ready = false;
      try {
        ready = true;
        for (const file of pack.files) {
          if (!(await this.store.hasFile(file))) { ready = false; break; }
        }
      } catch { ready = false; }
      st.state = ready ? 'ready' : 'missing';
      st.progress = ready ? 1 : 0;
      st.error = '';
      this._emit(pack.id);
    }
  }

  /** Download every file of one pack with real progress (deduplicated per pack). */
  downloadPack(packId, { onProgress = null } = {}) {
    const pack = LOCAL_PACK_BY_ID[packId];
    if (!pack) return Promise.reject(new Error('unknown pack: ' + packId));
    if (this.isReady(packId)) return Promise.resolve(true);
    if (this.downloads.has(packId)) return this.downloads.get(packId);
    const job = (async () => {
      const st = this.status.get(packId);
      st.state = 'downloading';
      st.progress = 0;
      st.error = '';
      this._emit(packId);
      await this.store.requestPersistence();
      try {
        let doneBytes = 0;
        for (const file of pack.files) {
          const expected = MODEL_FILES[file] || 0;
          if (await this.store.hasFile(file)) {
            doneBytes += expected;
            st.progress = pack.bytes ? Math.min(0.999, doneBytes / pack.bytes) : 0.5;
            if (onProgress) onProgress(st.progress, file);
            this._emit(packId);
            continue;
          }
          await this.store.downloadFile(file, {
            onProgress: (received) => {
              const p = pack.bytes ? Math.min(0.999, (doneBytes + received) / pack.bytes) : 0;
              st.progress = p;
              if (onProgress) onProgress(p, file);
              this._emit(packId);
            }
          });
          doneBytes += expected;
          st.progress = pack.bytes ? Math.min(0.999, doneBytes / pack.bytes) : 0.999;
          this._emit(packId);
        }
        st.state = 'ready';
        st.progress = 1;
        st.error = '';
        this._emit(packId);
        return true;
      } catch (e) {
        st.state = 'error';
        st.error = errorText(e);
        this._emit(packId);
        throw e;
      } finally {
        this.downloads.delete(packId);
      }
    })();
    this.downloads.set(packId, job);
    return job;
  }

  /** Delete a pack's files (files still needed by another ready pack, like VAD, are kept). */
  async deletePack(packId) {
    const pack = LOCAL_PACK_BY_ID[packId];
    if (!pack) return;
    const keep = new Set();
    for (const other of LOCAL_PACKS) {
      if (other.id === packId || !this.isReady(other.id)) continue;
      for (const f of other.files) keep.add(f);
    }
    for (const file of pack.files) {
      if (!keep.has(file)) await this.store.deleteFile(file);
    }
    if (pack.kind === 'speech' && this.loadedSpeechPack === packId) {
      this.loadedSpeechPack = '';
      try { await this.client.call('asr', 'asr.unload'); } catch { /* worker may not exist */ }
    }
    if ((pack.kind === 'core' || pack.kind === 'lang') && this.loadedCore) {
      const [src, tgt] = this.loadedPair ? this.loadedPair.split('>') : [];
      const needed = src && tgt ? translatePacksForPair(src, tgt) : [];
      if (pack.kind === 'core' || needed.includes(packId)) {
        // Free the wasm translator (and core when the core itself was deleted) to give RAM back.
        const dropCore = pack.kind === 'core';
        this.loadedPair = '';
        if (dropCore) this.loadedCore = false;
        this.translateChain = this.translateChain
          .then(() => this.client.call('translate', dropCore ? 'tt.unload' : 'tt.unloadTranslator'))
          .catch(() => {});
      }
    }
    const st = this.status.get(packId);
    st.state = 'missing';
    st.progress = 0;
    st.error = '';
    this._emit(packId);
  }

  /** Make sure the speech pack's model is loaded in the ASR worker. Resolves true when usable. */
  async ensureSpeech(packId) {
    if (!this.isReady(packId)) return false;
    if (this.loadedSpeechPack === packId) return true;
    if (this.speechPromise) {
      try { await this.speechPromise; } catch { /* retry below */ }
      if (this.loadedSpeechPack === packId) return true;
    }
    const pack = LOCAL_PACK_BY_ID[packId];
    if (!pack || pack.kind !== 'speech') return false;
    const job = (async () => {
      const asrGz = await this.store.getGz(pack.tzf);
      const vadGz = await this.store.getGz(pack.vad);
      if (!asrGz || !vadGz) {
        const st = this.status.get(packId);
        st.state = 'missing';
        st.progress = 0;
        this._emit(packId);
        return false;
      }
      await this.client.call('asr', 'asr.load', { packId, asrGz: asrGz.buffer, vadGz: vadGz.buffer }, [asrGz.buffer, vadGz.buffer]);
      this.loadedSpeechPack = packId;
      return true;
    })();
    this.speechPromise = job.catch(() => {});
    try {
      return await job;
    } catch (e) {
      this.loadedSpeechPack = '';
      throw e;
    } finally {
      this.speechPromise = null;
    }
  }

  hasTranslatePair(src, tgt) {
    const s = normalizeLang(src);
    const t = normalizeLang(tgt);
    if (!s || !t) return false;
    return translatePacksForPair(s, t).every((id) => this.isReady(id));
  }

  /** Pack ids a translation direction still needs (for prompts). */
  missingTranslatePacks(src, tgt) {
    const s = normalizeLang(src);
    const t = normalizeLang(tgt);
    if (!s || !t) return [];
    return translatePacksForPair(s, t).filter((id) => !this.isReady(id));
  }

  /** Make sure the translation worker holds the directed translator for src→tgt. */
  async ensureTranslator(src, tgt) {
    const s = normalizeLang(src);
    const t = normalizeLang(tgt);
    if (!s || !t) throw new Error('unsupported language');
    if (!this.hasTranslatePair(s, t)) return null;
    const run = async () => {
      const key = `${s}>${t}`;
      if (this.loadedCore && this.loadedPair === key) return key;
      if (!this.loadedCore) {
        const coreGz = await this.store.getGz('core.ttpack.gz');
        if (!coreGz) throw new Error('Core pack is missing from device storage');
        await this.client.call('translate', 'tt.loadCore', { coreGz: coreGz.buffer }, [coreGz.buffer]);
        this.loadedCore = true;
        this.loadedPair = '';
      }
      const spec = [
        ['srcEmbGz', `${s}.ttpack.gz`],
        ['srcInGz', `${s}_in.ttpack.gz`],
        ['tgtEmbGz', `${t}.ttpack.gz`],
        ['tgtOutGz', `${t}_out.ttpack.gz`]
      ];
      const args = { src: s, tgt: t };
      const transfer = [];
      for (const [field, file] of spec) {
        const gz = await this.store.getGz(file);
        if (!gz) throw new Error(`${file} is missing from device storage`);
        args[field] = gz.buffer;
        transfer.push(gz.buffer);
      }
      await this.client.call('translate', 'tt.loadTranslator', args, transfer);
      this.loadedPair = key;
      return key;
    };
    const job = this.translateChain.then(run);
    this.translateChain = job.catch(() => {});
    return job;
  }

  /** Translate locally; returns null when the needed packs are not on the device. */
  async translateLocal(text, { from = 'auto', to, beam = LOCAL_TRANSLATE_BEAM, isHtml = false } = {}) {
    const pair = resolveTranslatePair({ from, to, text });
    if (!pair) return null;
    if (pair.src === pair.tgt) return text;
    if (!this.hasTranslatePair(pair.src, pair.tgt)) return null;
    const key = await this.ensureTranslator(pair.src, pair.tgt);
    if (!key) return null;
    const res = await this.client.call('translate', 'tt.translate', { text, beam, isHtml });
    return res && typeof res.text === 'string' ? res.text : null;
  }

  /** Provider object for TranslationChain: tried first, labels results "via Nava Local". */
  createTranslationProvider() {
    const self = this;
    return {
      name: 'Nava Local',
      resolveSource(text, from) {
        return normalizeLang(from) || detectTextLang(text);
      },
      async translate(text, { from, to }) {
        return self.translateLocal(text, { from, to });
      }
    };
  }
}
