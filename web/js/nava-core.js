/*
 * Nava web core — pure, dependency-free logic shared by the web app and the Node test suite.
 * No DOM access here so every function can be tested directly under Node.
 */

export const APP_VERSION = 'web-v2.0.3';
/** Built-in YouTube CORS proxy (Aras's locked-down Cloudflare Worker) — works out of the box. */
export const DEFAULT_PROXY_URL = 'https://nava.arasshafiei72.workers.dev/?url=';
export const GEMINI_MODEL = 'gemini-3.5-flash-lite';
export const LANG_NAMES = { fa: 'Persian', en: 'English', tr: 'Turkish' };
export const MAX_RECORD_MS = 10 * 60 * 1000;

// ---------------------------------------------------------------------------
// Small text helpers
// ---------------------------------------------------------------------------

const HTML_ENTITIES = {
  amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' ', ndash: '–', mdash: '—',
  hellip: '…', laquo: '«', raquo: '»', lsquo: '‘', rsquo: '’', ldquo: '“', rdquo: '”'
};

export function decodeEntities(s) {
  const str = String(s ?? '');
  if (str.indexOf('&') < 0) return str;
  return str.replace(/&(#x?[0-9a-fA-F]+|[a-zA-Z]+);/g, (m, e) => {
    if (e[0] === '#') {
      const hex = e[1] === 'x' || e[1] === 'X';
      const cp = parseInt(e.slice(hex ? 2 : 1), hex ? 16 : 10);
      if (!Number.isFinite(cp) || cp < 0 || cp > 0x10ffff) return m;
      try { return String.fromCodePoint(cp); } catch { return m; }
    }
    const key = e.toLowerCase();
    return Object.prototype.hasOwnProperty.call(HTML_ENTITIES, key) ? HTML_ENTITIES[key] : m;
  });
}

/** Remove subtitle markup (HTML-ish tags, VTT timestamps, ASS alignment tags) and decode entities. */
export function cleanCueText(text) {
  let s = String(text ?? '').replace(/\r\n?/g, '\n');
  s = s.replace(/\{\\[^}]*\}/g, '');
  s = s.replace(/<\d+:\d{1,2}(?::\d{2})?[.,]\d+>/g, '');
  s = s.replace(/<\/?[a-zA-Z][^>]*>/g, '');
  s = decodeEntities(s);
  s = s.replace(/[ \t]+\n/g, '\n').replace(/\n{3,}/g, '\n\n');
  return s.trim();
}

export function normalizeLang(code) {
  const base = String(code ?? '').trim().toLowerCase().split(/[-_]/)[0];
  return base === 'en' || base === 'fa' || base === 'tr' ? base : null;
}

export function formatElapsed(totalSeconds) {
  const s = Math.max(0, Math.floor(Number(totalSeconds) || 0));
  const m = Math.floor(s / 60);
  const r = s % 60;
  return `${m}:${String(r).padStart(2, '0')}`;
}

// ---------------------------------------------------------------------------
// Subtitle timestamps / SRT / VTT
// ---------------------------------------------------------------------------

/** Parse `HH:MM:SS,mmm`, `MM:SS.mmm` or `HH:MM:SS.mmm` into milliseconds. Returns null if invalid. */
export function parseTimestamp(str) {
  const m = String(str ?? '').trim().match(/^(?:(\d+):)?(\d{1,2}):(\d{2})(?:[.,](\d{1,3}))?$/);
  if (!m) return null;
  const h = m[1] ? parseInt(m[1], 10) : 0;
  const mi = parseInt(m[2], 10);
  const sec = parseInt(m[3], 10);
  const frac = (m[4] || '0').padEnd(3, '0').slice(0, 3);
  if (mi > 59 || sec > 59) return null;
  return ((h * 3600 + mi * 60 + sec) * 1000) + parseInt(frac, 10);
}

export function formatSrtTime(ms) {
  const t = Math.max(0, Math.round(Number(ms) || 0));
  const h = Math.floor(t / 3600000);
  const m = Math.floor(t / 60000) % 60;
  const s = Math.floor(t / 1000) % 60;
  const r = t % 1000;
  return `${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')},${String(r).padStart(3, '0')}`;
}

const SRT_TIME_RE = /^\d{2,}:\d{2}:\d{2},\d{3}$/;

function normalizeInput(text) {
  return String(text ?? '').replace(/^\uFEFF/, '').replace(/\r\n?/g, '\n');
}

/** Parse SRT text. Keeps the original timestamp strings in `startRaw`/`endRaw` for lossless output. */
export function parseSrt(input) {
  const text = normalizeInput(input);
  const blocks = text.split(/\n{2,}/);
  const cues = [];
  let skipped = 0;
  for (const block of blocks) {
    if (!block.trim()) continue;
    const lines = block.split('\n').map((l) => l.replace(/\s+$/, ''));
    const tl = lines.findIndex((l) => l.includes('-->'));
    if (tl < 0) { skipped++; continue; }
    const tm = lines[tl].match(/^\s*([0-9:.,]+)\s*-->\s*([0-9:.,]+)(?:\s+.*)?$/);
    if (!tm) { skipped++; continue; }
    const startMs = parseTimestamp(tm[1]);
    const endMs = parseTimestamp(tm[2]);
    if (startMs == null || endMs == null) { skipped++; continue; }
    let index = cues.length + 1;
    if (tl > 0 && /^\d+$/.test(lines[0].trim())) index = parseInt(lines[0].trim(), 10);
    const body = lines.slice(tl + 1).join('\n').trim();
    cues.push({
      index,
      startMs,
      endMs,
      startRaw: tm[1].trim(),
      endRaw: tm[2].trim(),
      text: body,
      translation: null
    });
  }
  return { format: 'srt', cues, skipped };
}

/** Parse WebVTT text into the same cue shape. VTT timestamps are normalized to SRT form. */
export function parseVtt(input) {
  const text = normalizeInput(input);
  const blocks = text.split(/\n{2,}/);
  const cues = [];
  let skipped = 0;
  for (const block of blocks) {
    if (!block.trim()) continue;
    const lines = block.split('\n').map((l) => l.replace(/\s+$/, ''));
    const first = lines[0].trim();
    if (/^(WEBVTT|NOTE|STYLE|REGION)\b/.test(first)) continue;
    const tl = lines.findIndex((l) => l.includes('-->'));
    if (tl < 0) { skipped++; continue; }
    const tm = lines[tl].match(/^\s*([0-9:.,]+)\s*-->\s*([0-9:.,]+)(?:\s+.*)?$/);
    if (!tm) { skipped++; continue; }
    const startMs = parseTimestamp(tm[1]);
    const endMs = parseTimestamp(tm[2]);
    if (startMs == null || endMs == null) { skipped++; continue; }
    const body = lines.slice(tl + 1).join('\n').trim();
    cues.push({
      index: cues.length + 1,
      startMs,
      endMs,
      startRaw: formatSrtTime(startMs),
      endRaw: formatSrtTime(endMs),
      text: body,
      translation: null
    });
  }
  return { format: 'vtt', cues, skipped };
}

/** Auto-detect SRT vs WebVTT. */
export function parseSubtitles(input, hint = '') {
  const text = normalizeInput(input);
  const head = text.trimStart().slice(0, 64);
  const isVtt = /^WEBVTT/i.test(head) || /\.vtt$/i.test(String(hint || ''));
  return isVtt ? parseVtt(text) : parseSrt(text);
}

/**
 * Serialize cues to SRT. Uses `cue.translation` when present and `useTranslation` is true,
 * otherwise the cleaned original text. Timestamps are preserved from the source file.
 */
export function serializeSrt(cues, { useTranslation = true } = {}) {
  const out = [];
  const list = Array.isArray(cues) ? cues : [];
  list.forEach((c, i) => {
    const start = SRT_TIME_RE.test(String(c.startRaw || '')) ? c.startRaw : formatSrtTime(c.startMs);
    const end = SRT_TIME_RE.test(String(c.endRaw || '')) ? c.endRaw : formatSrtTime(c.endMs);
    const translated = useTranslation && typeof c.translation === 'string' && c.translation.trim() !== ''
      ? c.translation.trim()
      : null;
    const body = translated != null ? translated : cleanCueText(c.text);
    out.push(`${i + 1}\n${start} --> ${end}\n${body}\n`);
  });
  return out.join('\n');
}

/** Group cue indices into translation batches. */
export function batchCues(cues, { maxCues = 24, maxChars = 1500 } = {}) {
  const batches = [];
  let cur = [];
  let chars = 0;
  for (let i = 0; i < cues.length; i++) {
    const len = String(cues[i].text ?? '').length + 1;
    if (cur.length && (cur.length >= maxCues || chars + len > maxChars)) {
      batches.push(cur);
      cur = [];
      chars = 0;
    }
    cur.push(i);
    chars += len;
  }
  if (cur.length) batches.push(cur);
  return batches;
}

/**
 * Split a block translation back into individual lines.
 * Returns an array of exactly `expected` strings, or null when the line count doesn't match.
 */
export function splitTranslatedBlock(translated, expected) {
  const raw = String(translated ?? '').replace(/\r\n?/g, '\n').trim();
  if (expected <= 0) return [];
  if (expected === 1) return [raw];
  const lines = raw.split('\n').map((l) => l.trim());
  while (lines.length && lines[0] === '') lines.shift();
  while (lines.length && lines[lines.length - 1] === '') lines.pop();
  if (lines.length !== expected) return null;
  return lines;
}

// ---------------------------------------------------------------------------
// Translation providers (all called with an injectable fetch for tests)
// ---------------------------------------------------------------------------

function fetchWithTimeout(fetchImpl, url, options = {}, timeoutMs = 8000) {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), timeoutMs);
  return Promise.resolve()
    .then(() => fetchImpl(url, { ...options, signal: ctrl.signal }))
    .finally(() => clearTimeout(timer));
}

async function readJson(res) {
  if (res && typeof res.json === 'function') return res.json();
  if (res && typeof res.text === 'function') return JSON.parse(await res.text());
  throw new Error('Invalid response');
}

export function parseGtx(json) {
  if (!Array.isArray(json) || !Array.isArray(json[0])) return null;
  let out = '';
  for (const seg of json[0]) {
    if (Array.isArray(seg) && typeof seg[0] === 'string') out += seg[0];
  }
  return out.trim() ? out : null;
}

export function parseDict(json) {
  if (typeof json === 'string') return json.trim() || null;
  if (Array.isArray(json)) {
    const parts = [];
    for (const item of json) {
      if (typeof item === 'string') parts.push(item);
      else if (Array.isArray(item) && typeof item[0] === 'string') parts.push(item[0]);
    }
    const out = parts.join('');
    return out.trim() || null;
  }
  if (json && typeof json === 'object' && Array.isArray(json.sentences)) {
    const out = json.sentences.map((s) => (s && typeof s.trans === 'string' ? s.trans : '')).join('');
    return out.trim() || null;
  }
  return null;
}

export function parseMyMemory(json) {
  if (!json || typeof json !== 'object') return null;
  const status = Number(json.responseStatus ?? 200);
  const t = json.responseData && json.responseData.translatedText;
  if (typeof t !== 'string' || !t.trim()) return null;
  if (Number.isFinite(status) && status !== 200) return null;
  const out = decodeEntities(t);
  // MyMemory sometimes returns its own quota / error sentences as the translation.
  if (/^(MYMEMORY WARNING|QUERY LENGTH LIMIT|INVALID LANGUAGE PAIR)/i.test(out)) return null;
  return out;
}

export function extractGeminiText(json) {
  const parts = json && json.candidates && json.candidates[0] && json.candidates[0].content
    ? json.candidates[0].content.parts : null;
  if (!Array.isArray(parts)) return null;
  const out = parts.map((p) => (p && typeof p.text === 'string' ? p.text : '')).join('');
  return out.trim() || null;
}

export async function translateWithGoogleGtx(fetchImpl, text, { from = 'auto', to, timeoutMs = 6000 } = {}) {
  const src = normalizeLang(from) || 'auto';
  const url = `https://translate.googleapis.com/translate_a/single?client=gtx&sl=${src}&tl=${encodeURIComponent(to)}&dt=t&q=${encodeURIComponent(text)}`;
  const res = await fetchWithTimeout(fetchImpl, url, { method: 'GET' }, timeoutMs);
  if (!res.ok) throw new Error(`Google HTTP ${res.status}`);
  const out = parseGtx(await readJson(res));
  if (!out) throw new Error('Google: unexpected response');
  return out;
}

export async function translateWithGoogleDict(fetchImpl, text, { from = 'auto', to, timeoutMs = 6000 } = {}) {
  const src = normalizeLang(from) || 'auto';
  const url = `https://clients5.google.com/translate_a/t?client=dict-chrome-ex&sl=${src}&tl=${encodeURIComponent(to)}&q=${encodeURIComponent(text)}`;
  const res = await fetchWithTimeout(fetchImpl, url, { method: 'GET' }, timeoutMs);
  if (!res.ok) throw new Error(`Google dict HTTP ${res.status}`);
  const out = parseDict(await readJson(res));
  if (!out) throw new Error('Google dict: unexpected response');
  return out;
}

export async function translateWithMyMemory(fetchImpl, text, { from = 'auto', to, timeoutMs = 6000 } = {}) {
  const src = normalizeLang(from) || 'autodetect';
  if (src === to) return text;
  const url = `https://api.mymemory.translated.net/get?q=${encodeURIComponent(text)}&langpair=${encodeURIComponent(`${src}|${to}`)}`;
  const res = await fetchWithTimeout(fetchImpl, url, { method: 'GET' }, timeoutMs);
  if (!res.ok) throw new Error(`MyMemory HTTP ${res.status}`);
  const out = parseMyMemory(await readJson(res));
  if (!out) throw new Error('MyMemory: unexpected response');
  return out;
}

export const LINGVA_INSTANCES = [
  'lingva.ml',
  'lingva.garudalinux.org',
  'translate.plausibility.cloud',
  'lingva.lunar.icu',
  'lingva.thedaviddelta.com'
];

export async function translateWithLingva(fetchImpl, text, { from = 'auto', to, timeoutMs = 5000, instances = LINGVA_INSTANCES } = {}) {
  const src = normalizeLang(from) || 'auto';
  let lastErr = 'Lingva: no instance answered';
  for (const host of instances) {
    try {
      const url = `https://${host}/api/v1/${src}/${encodeURIComponent(to)}/${encodeURIComponent(text)}`;
      const res = await fetchWithTimeout(fetchImpl, url, { method: 'GET' }, Math.min(timeoutMs, 4000));
      if (!res.ok) { lastErr = `Lingva(${host}) HTTP ${res.status}`; continue; }
      const json = await readJson(res);
      const out = json && typeof json.translation === 'string' ? json.translation.trim() : '';
      if (out) return out;
      lastErr = `Lingva(${host}): empty response`;
    } catch (e) {
      lastErr = `Lingva(${host}): ${e && e.message ? e.message : e}`;
    }
  }
  throw new Error(lastErr);
}

export async function translateWithGemini(fetchImpl, key, text, {
  from = 'auto', to, model = GEMINI_MODEL, timeoutMs = 20000, context = ''
} = {}) {
  if (!key || !String(key).trim()) throw new Error('Missing Gemini key');
  const url = `https://generativelanguage.googleapis.com/v1beta/models/${encodeURIComponent(model)}:generateContent?key=${encodeURIComponent(key.trim())}`;
  const src = normalizeLang(from);
  const target = LANG_NAMES[to] || to;
  const prompts = [];
  prompts.push(`You are the translation engine inside Nava, a speech-to-text app. Translate the user's text${src ? ` from ${LANG_NAMES[src] || src}` : ' from its detected language'} into ${target}.`);
  prompts.push('Preserve line breaks and the exact number of lines. Translate each line in order on its own line. Do not add explanations, numbering, quotes or notes. Output only the translated text.');
  if (context) prompts.push(`Recent context (do not translate): ${context}`);
  prompts.push('');
  prompts.push(String(text));
  const body = {
    contents: [{ role: 'user', parts: [{ text: prompts.join('\n') }] }],
    generationConfig: { temperature: 0.2 }
  };
  const res = await fetchWithTimeout(fetchImpl, url, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body)
  }, timeoutMs);
  if (!res.ok) {
    const err = new Error(`Gemini HTTP ${res.status}`);
    err.status = res.status;
    throw err;
  }
  const out = extractGeminiText(await readJson(res));
  if (!out) throw new Error('Gemini: empty response');
  return out;
}

/** Transcribe an audio clip with Gemini (used only when Web Speech API is unavailable). */
export async function transcribeWithGemini(fetchImpl, key, base64Audio, mimeType, {
  model = GEMINI_MODEL, timeoutMs = 90000, hintLang = ''
} = {}) {
  if (!key || !String(key).trim()) throw new Error('Missing Gemini key');
  const url = `https://generativelanguage.googleapis.com/v1beta/models/${encodeURIComponent(model)}:generateContent?key=${encodeURIComponent(key.trim())}`;
  const langHint = hintLang && LANG_NAMES[hintLang] ? ` The speech is in ${LANG_NAMES[hintLang]}.` : '';
  const prompt = `Transcribe the speech in this audio clip accurately.${langHint} Write only the transcript in the spoken language with normal punctuation. Do not translate and do not add notes.`;
  const body = {
    contents: [{
      role: 'user',
      parts: [
        { text: prompt },
        { inline_data: { mime_type: mimeType || 'audio/webm', data: base64Audio } }
      ]
    }],
    generationConfig: { temperature: 0 }
  };
  const res = await fetchWithTimeout(fetchImpl, url, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body)
  }, timeoutMs);
  if (!res.ok) {
    const err = new Error(`Gemini HTTP ${res.status}`);
    err.status = res.status;
    throw err;
  }
  const out = extractGeminiText(await readJson(res));
  if (!out) throw new Error('Gemini: empty transcript');
  return out;
}

const FREE_PROVIDERS = [
  { id: 'google', name: 'Google', fn: translateWithGoogleGtx },
  { id: 'google-dict', name: 'Google dict', fn: translateWithGoogleDict },
  { id: 'mymemory', name: 'MyMemory', fn: translateWithMyMemory },
  { id: 'lingva', name: 'Lingva', fn: translateWithLingva }
];

/**
 * Translation chain: optional Gemini key first, then the free CORS-friendly providers
 * (Google gtx → Google dict → MyMemory → Lingva). Remembers the last working provider
 * and backs off from Gemini after failures, mirroring Nava desktop/TV.
 */
export class TranslationChain {
  constructor({
    geminiKey = '',
    model = GEMINI_MODEL,
    fetchImpl = (...args) => globalThis.fetch(...args),
    timeoutMs = 6000,
    geminiTimeoutMs = 20000,
    now = () => Date.now()
  } = {}) {
    this.fetchImpl = fetchImpl;
    this.model = model;
    this.timeoutMs = timeoutMs;
    this.geminiTimeoutMs = geminiTimeoutMs;
    this.now = now;
    this.geminiKey = String(geminiKey || '').trim();
    this.geminiCooldownUntil = 0;
    this.preferredIdx = 0;
    this.local = null;
  }

  setGeminiKey(key) {
    this.geminiKey = String(key || '').trim();
    this.geminiCooldownUntil = 0;
  }

  /**
   * Install the on-device translator tried first for every request.
   * `provider.name` labels the result (`via Nava Local`); `provider.translate(text, {from, to})`
   * returns the translated string, or null when its packs are not ready (falls through to the
   * online chain), and may throw on a real failure.
   */
  setLocalProvider(provider) {
    this.local = provider || null;
  }

  resetPreferred() {
    this.preferredIdx = 0;
  }

  async translate(text, { from = 'auto', to, context = '' } = {}) {
    const t = String(text ?? '');
    if (!t.trim()) return { text: '', provider: 'none' };
    if (!to) throw new Error('Missing target language');
    const src = normalizeLang(from);
    if (src && src === to) return { text: t, provider: 'same-language' };

    const errors = [];
    if (this.local) {
      try {
        const localSrc = src || (typeof this.local.resolveSource === 'function' ? this.local.resolveSource(t, from) : null);
        if (localSrc && localSrc === to) return { text: t, provider: 'same-language' };
        const out = await this.local.translate(t, { from, to });
        if (out && String(out).trim()) {
          return { text: String(out), provider: this.local.name || 'Nava Local' };
        }
      } catch (e) {
        errors.push(`${this.local.name || 'Nava Local'}: ${e && e.message ? e.message : e}`);
      }
    }
    if (this.geminiKey && this.now() >= this.geminiCooldownUntil) {
      try {
        const out = await translateWithGemini(this.fetchImpl, this.geminiKey, t, {
          from, to, model: this.model, timeoutMs: this.geminiTimeoutMs, context
        });
        return { text: out, provider: 'Gemini' };
      } catch (e) {
        this._coolDownGemini(e);
        errors.push(`Gemini: ${e && e.message ? e.message : e}`);
      }
    }

    const n = FREE_PROVIDERS.length;
    const start = this.preferredIdx;
    for (let step = 0; step < n; step++) {
      const idx = (start + step) % n;
      const p = FREE_PROVIDERS[idx];
      try {
        const out = await p.fn(this.fetchImpl, t, { from, to, timeoutMs: this.timeoutMs });
        if (out && out.trim()) {
          this.preferredIdx = idx;
          return { text: out, provider: p.name };
        }
        errors.push(`${p.name}: empty response`);
      } catch (e) {
        errors.push(`${p.name}: ${e && e.message ? e.message : e}`);
      }
    }
    const err = new Error(errors.length ? errors.join(' | ') : 'No translation provider available');
    err.attempts = errors;
    throw err;
  }

  _coolDownGemini(e) {
    const s = e && e.status;
    const secs = s === 429 ? 60 : (s === 400 || s === 401 || s === 403 || s === 404 ? 180 : 20);
    this.geminiCooldownUntil = this.now() + secs * 1000;
  }
}

/**
 * Translate an array of cue strings in batches. Falls back to per-line translation when a
 * batch's translated line count doesn't match. Never throws for individual line failures:
 * failed lines keep their original text and are listed in `failures`.
 */
export async function translateLines(chain, lines, {
  from = 'auto', to, maxCues = 24, maxChars = 1500, onProgress = null, shouldCancel = null
} = {}) {
  const texts = lines.map((l) => String(l ?? ''));
  const results = texts.slice();
  const completed = texts.map((t) => !t.trim());
  const failures = [];
  const providers = new Set();
  const total = texts.length;
  let done = 0;
  let cancelled = false;
  const batches = batchCues(texts.map((t) => ({ text: t })), { maxCues, maxChars });

  for (const batch of batches) {
    if (shouldCancel && shouldCancel()) { cancelled = true; break; }
    const group = batch.map((i) => texts[i]);
    let translated = null;
    let batchOk = false;
    if (group.every((g) => !g.trim())) {
      translated = group;
      batchOk = true;
    } else {
      try {
        const res = await chain.translate(group.join('\n'), { from, to });
        translated = splitTranslatedBlock(res.text, group.length);
        if (translated) { providers.add(res.provider); batchOk = true; }
      } catch (e) {
        translated = null;
      }
    }
    if (!batchOk) {
      // Batch failed or line count mismatch → translate one by one.
      translated = group.slice();
      for (let k = 0; k < group.length; k++) {
        if (shouldCancel && shouldCancel()) { cancelled = true; break; }
        const srcLine = group[k];
        if (!srcLine.trim()) { done++; continue; }
        try {
          const res = await chain.translate(srcLine, { from, to });
          translated[k] = res.text;
          results[batch[k]] = String(res.text).trim();
          completed[batch[k]] = true;
          providers.add(res.provider);
        } catch (e) {
          failures.push({ index: batch[k], error: e && e.message ? e.message : String(e) });
        }
        done++;
        if (onProgress) onProgress({ done: Math.min(done, total), total, providers: [...providers] });
      }
      if (cancelled) break;
    } else {
      for (let k = 0; k < batch.length; k++) {
        const srcLine = group[k];
        const out = translated[k];
        if (!srcLine.trim()) continue;
        if (typeof out === 'string' && out.trim()) {
          results[batch[k]] = out.trim();
          completed[batch[k]] = true;
        }
      }
      done = batch[batch.length - 1] + 1;
      if (onProgress) onProgress({ done: Math.min(done, total), total, providers: [...providers] });
    }
  }
  return { results, completed, failures, providers: [...providers], cancelled };
}

// ---------------------------------------------------------------------------
// YouTube link parsing, proxy and caption parsing
// ---------------------------------------------------------------------------

const VIDEO_ID_RE = /^[A-Za-z0-9_-]{11}$/;

export function isValidVideoId(id) {
  return typeof id === 'string' && VIDEO_ID_RE.test(id);
}

/** Extract the 11-character video id from any YouTube link shape, raw id, or shared text. */
export function extractVideoId(input) {
  const s = String(input ?? '').trim();
  if (!s) return null;
  if (isValidVideoId(s)) return s;
  let start = s.indexOf('https://');
  if (start < 0) start = s.indexOf('http://');
  if (start < 0) return null;
  const candidate = s.slice(start);
  const url = candidate.split(/\s+/)[0].replace(/^["'<(,.\]]+|["'>(,.\]]+$/g, '');
  const afterScheme = url.includes('://') ? url.slice(url.indexOf('://') + 3) : url;
  const noFrag = afterScheme.split('#')[0];
  const slash = noFrag.indexOf('/');
  const host = (slash >= 0 ? noFrag.slice(0, slash) : noFrag).toLowerCase();
  const pathQuery = slash >= 0 ? noFrag.slice(slash) : '';
  const qIdx = pathQuery.indexOf('?');
  const path = qIdx >= 0 ? pathQuery.slice(0, qIdx) : pathQuery;
  const query = qIdx >= 0 ? pathQuery.slice(qIdx + 1) : '';
  let h = host;
  if (h.startsWith('www.')) h = h.slice(4);
  if (h.startsWith('m.')) h = h.slice(2);
  if (h === 'youtu.be') {
    const id = path.replace(/^\/+/, '').split('/')[0];
    return isValidVideoId(id) ? id : null;
  }
  if (h !== 'youtube.com' && h !== 'music.youtube.com' && h !== 'youtube-nocookie.com') return null;
  if (path === '/watch') {
    for (const pair of query.split('&')) {
      const eq = pair.indexOf('=');
      if (eq > 0 && pair.slice(0, eq) === 'v') {
        const id = pair.slice(eq + 1).split('&')[0];
        if (isValidVideoId(id)) return id;
      }
    }
    return null;
  }
  for (const prefix of ['/shorts/', '/live/', '/embed/', '/v/']) {
    if (path.startsWith(prefix)) {
      const id = path.slice(prefix.length).split('/')[0];
      if (isValidVideoId(id)) return id;
    }
  }
  return null;
}

/** First YouTube URL inside shared text (e.g. a share sheet message with extra words). */
export function extractVideoIdFromText(input) {
  const direct = extractVideoId(input);
  if (direct) return direct;
  const re = /https?:\/\/\S+/g;
  let m;
  while ((m = re.exec(String(input ?? ''))) !== null) {
    const u = m[0].replace(/^["'<(,.\]]+|["'>(,.\]]+$/g, '');
    const id = extractVideoId(u);
    if (id) return id;
  }
  return null;
}

function looksLikeUrl(s) {
  const t = s.trim();
  if (/^https?:\/\//i.test(t)) return true;
  return /^[a-z0-9-]+(\.[a-z0-9-]+)+([/?#:]|$)/i.test(t);
}

/**
 * Decide what the YouTube box contains:
 *   { type:'video', videoId } | { type:'search', query } | { type:'invalid-url' } | { type:'empty' }
 */
export function classifyYouTubeInput(input) {
  const s = String(input ?? '').trim();
  if (!s) return { type: 'empty' };
  const id = extractVideoIdFromText(s);
  if (id) return { type: 'video', videoId: id };
  if (looksLikeUrl(s)) return { type: 'invalid-url' };
  return { type: 'search', query: s };
}

export function buildWatchUrl(videoId) {
  return `https://www.youtube.com/watch?v=${encodeURIComponent(videoId)}&hl=en&bpctr=9999999999`;
}

// ---------------------------------------------------------------------------
// Privacy-enhanced YouTube embed + transcript list helpers
// ---------------------------------------------------------------------------

/** Privacy-enhanced embed host (no tracking cookies until the viewer interacts). */
export const YT_EMBED_HOST = 'https://www.youtube-nocookie.com';
export const YT_IFRAME_ALLOW = 'accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share';
export const YT_REFERRER_POLICY = 'strict-origin-when-cross-origin';

/**
 * Build the privacy-enhanced embed URL for a video:
 *   https://www.youtube-nocookie.com/embed/<id>?playsinline=1&rel=0[&origin=…]
 * Returns '' for an invalid video id. `origin` is the page origin (iframe API `origin` param).
 */
export function buildYtEmbedUrl(videoId, { origin = '' } = {}) {
  const id = String(videoId ?? '').trim();
  if (!isValidVideoId(id)) return '';
  const params = new URLSearchParams({ playsinline: '1', rel: '0' });
  const originStr = String(origin ?? '').trim();
  if (originStr) params.set('origin', originStr);
  return `${YT_EMBED_HOST}/embed/${id}?${params.toString()}`;
}

/**
 * Calm explanation for a YouTube IFrame API error code (onError `data`).
 * 101/150 = owner disabled embedding; 152/153 = request/referrer refused (common behind
 * shared VPN IPs); 100 = unavailable; 2/5 = player/parameter problems. Returns '' for 0/NaN.
 */
export function ytEmbedErrorMessage(code) {
  const n = Number(code);
  if (!Number.isFinite(n) || n === 0) return '';
  if (n === 101 || n === 150) {
    return 'YouTube does not allow this video to play inside the app. Tap "Open in YouTube" to watch it — your translated transcript is right below.';
  }
  if (n === 152 || n === 153) {
    return 'YouTube refused the in-app player on this connection (often a VPN check). Tap "Open in YouTube" to watch it — your translated transcript is right below.';
  }
  if (n === 100) {
    return 'This video is not available in the in-app player. Tap "Open in YouTube" to open it — your translated transcript is right below.';
  }
  return 'The in-app player could not start here. Tap "Open in YouTube" to watch it — your translated transcript is right below.';
}

export function buildSearchUrl(query) {
  return `https://www.youtube.com/results?search_query=${encodeURIComponent(query)}&hl=en`;
}

export function buildCaptionUrl(baseUrl) {
  let url = String(baseUrl ?? '').trim();
  if (!url) return url;
  // YouTube returns caption links in three shapes: absolute, protocol-relative (`//...`) and,
  // since the 2025 player response, a site-relative path (`/api/timedtext?...`).
  if (url.startsWith('//')) url = 'https:' + url;
  else if (url.startsWith('/')) url = 'https://www.youtube.com' + url;
  if (!/[?&]fmt=/.test(url)) url += (url.includes('?') ? '&' : '?') + 'fmt=json3';
  return url;
}

/**
 * True when a caption track URL is PO-token gated: YouTube tags those links with `exp=xpe`
 * (or `exp=xpv`) and answers them with HTTP 200 and an EMPTY body unless the request also
 * carries a `pot` proof-of-origin token minted by the player. The web watch page's caption
 * tracks are gated; the InnerTube player's ANDROID-client tracks are not.
 */
export function isPoTokenGated(baseUrl) {
  return /[?&]exp=xp[ev](?:[&#]|$)/.test(String(baseUrl ?? ''));
}

export const INNERTUBE_PLAYER_URL = 'https://www.youtube.com/youtubei/v1/player?prettyPrint=false';
export const ANDROID_CLIENT_VERSION = '20.10.38';

/**
 * InnerTube `player` request body for the ANDROID app client (mirrors Nava Android/Windows and
 * the official app). Caption tracks returned to this client do not carry `exp=xpe`, so their
 * baseUrl can be fetched with a plain GET through the CORS proxy.
 */
export function buildInnertubePlayerBody(videoId, {
  clientName = 'ANDROID',
  clientVersion = ANDROID_CLIENT_VERSION,
  hl = 'en',
  gl = 'US'
} = {}) {
  const client = { clientName, clientVersion, hl, gl };
  if (clientName === 'ANDROID') {
    client.androidSdkVersion = 30;
    client.osName = 'Android';
    client.osVersion = '11';
  }
  return { context: { client }, videoId, contentCheckOk: true, racyCheckOk: true };
}

/** Track candidates in the order they should be tried: the picked track, other tracks of the
 *  same language, then un-gated tracks (English first, manual before auto) and the rest. */
export function orderCaptionCandidates(tracks, first) {
  const list = Array.isArray(tracks) ? tracks.slice() : [];
  const out = [];
  const push = (t) => { if (t && !out.includes(t)) out.push(t); };
  push(first);
  if (first) for (const t of list) if (langMatches(t.lang, first.lang)) push(t);
  const rest = list.filter((t) => !out.includes(t));
  rest.sort((a, b) => {
    const ga = isPoTokenGated(a.baseUrl) ? 1 : 0;
    const gb = isPoTokenGated(b.baseUrl) ? 1 : 0;
    if (ga !== gb) return ga - gb;
    const ea = langMatches(a.lang, 'en') ? 0 : 1;
    const eb = langMatches(b.lang, 'en') ? 0 : 1;
    if (ea !== eb) return ea - eb;
    if (!!a.isAuto !== !!b.isAuto) return a.isAuto ? 1 : -1;
    return 0;
  });
  for (const t of rest) push(t);
  return out.slice(0, 6);
}

export function normalizeProxyUrl(raw) {
  const s = String(raw ?? '').trim();
  if (!s) return { ok: true, value: '' };
  const probe = s.replaceAll('{url}', 'https%3A%2F%2Fexample.com').replaceAll('{raw}', 'https://example.com');
  try {
    const u = new URL(probe);
    if (u.protocol !== 'https:' && u.protocol !== 'http:') {
      return { ok: false, error: 'Proxy must start with http:// or https://' };
    }
    return { ok: true, value: s };
  } catch {
    return { ok: false, error: 'Invalid proxy URL' };
  }
}

/**
 * Build the proxied URL for a target. Supported forms:
 *   https://proxy.example/?url={url}   → {url} replaced with encodeURIComponent(target)
 *   https://proxy.example/?u={raw}     → {raw} replaced with the raw target URL
 *   https://proxy.example/fetch?u=     → encoded target appended after '='
 *   https://proxy.example/             → encoded target appended after '/'
 *   https://proxy.example              → ?url=<encoded target> appended
 */
export function applyProxy(proxyUrl, targetUrl) {
  const p = String(proxyUrl ?? '').trim();
  if (!p) return targetUrl;
  if (p.includes('{url}')) return p.replaceAll('{url}', encodeURIComponent(targetUrl));
  if (p.includes('{raw}')) return p.replaceAll('{raw}', targetUrl);
  if (p.endsWith('=') || p.endsWith('/')) return p + encodeURIComponent(targetUrl);
  return p + (p.includes('?') ? '&' : '?') + 'url=' + encodeURIComponent(targetUrl);
}

/** The proxy Nava Web should use: a saved custom override, otherwise the built-in default. */
export function resolveProxyUrl(savedProxyUrl, defaultProxyUrl = DEFAULT_PROXY_URL) {
  const saved = String(savedProxyUrl ?? '').trim();
  return saved || String(defaultProxyUrl ?? '').trim();
}

/** True when proxyUrl is the built-in default proxy (ignoring surrounding whitespace). */
export function isDefaultProxyUrl(proxyUrl, defaultProxyUrl = DEFAULT_PROXY_URL) {
  return String(proxyUrl ?? '').trim() === String(defaultProxyUrl ?? '').trim();
}

/**
 * Interpret a value typed into Settings → YouTube proxy.
 *   blank or the built-in URL → reset to the built-in default (stored override removed)
 *   a valid http(s) URL       → custom override to store and use
 *   anything else             → { ok: false, error } and nothing changes
 */
export function normalizeProxySetting(input, defaultProxyUrl = DEFAULT_PROXY_URL) {
  const fallback = String(defaultProxyUrl ?? '').trim();
  const raw = String(input ?? '').trim();
  if (!raw) return { ok: true, stored: '', value: fallback, custom: false };
  const norm = normalizeProxyUrl(raw);
  if (!norm.ok) return { ok: false, error: norm.error };
  if (isDefaultProxyUrl(norm.value, fallback)) {
    return { ok: true, stored: '', value: fallback, custom: false };
  }
  return { ok: true, stored: norm.value, value: norm.value, custom: true };
}

// ---- embedded JSON extraction ------------------------------------------------

function findMatchingBrace(s, openIdx) {
  let depth = 0;
  let inStr = false;
  let quote = '';
  let esc = false;
  for (let i = openIdx; i < s.length; i++) {
    const c = s[i];
    if (inStr) {
      if (esc) { esc = false; continue; }
      if (c === '\\') { esc = true; continue; }
      if (c === quote) inStr = false;
      continue;
    }
    if (c === '"' || c === "'") { inStr = true; quote = c; continue; }
    if (c === '{') depth++;
    else if (c === '}') {
      depth--;
      if (depth === 0) return i + 1;
    }
  }
  return -1;
}

function readJsString(s, startIdx) {
  const quote = s[startIdx];
  if (quote !== "'" && quote !== '"') return null;
  let out = '';
  for (let i = startIdx + 1; i < s.length; i++) {
    const c = s[i];
    if (c === quote) return out;
    if (c !== '\\') { out += c; continue; }
    const n = s[++i];
    if (n === undefined) return null;
    if (n === 'x') { out += String.fromCharCode(parseInt(s.slice(i + 1, i + 3), 16)); i += 2; }
    else if (n === 'u') {
      if (s[i + 1] === '{') {
        const close = s.indexOf('}', i + 2);
        out += String.fromCodePoint(parseInt(s.slice(i + 2, close), 16));
        i = close;
      } else {
        out += String.fromCharCode(parseInt(s.slice(i + 1, i + 5), 16));
        i += 4;
      }
    } else {
      const map = { n: '\n', r: '\r', t: '\t', b: '\b', f: '\f', v: '\v', '0': '\0' };
      out += Object.prototype.hasOwnProperty.call(map, n) ? map[n] : n;
    }
  }
  return null;
}

/**
 * Extract a JSON object assigned in an HTML page, e.g. `var ytInitialData = {...};`.
 * Also handles the single/double-quoted escaped JSON string form some YouTube pages use.
 */
export function extractAssignedJson(html, marker) {
  const s = String(html ?? '');
  if (!s) return null;
  let from = 0;
  while (from < s.length) {
    const pos = s.indexOf(marker, from);
    if (pos < 0) return null;
    from = pos + marker.length;
    let i = from;
    const limit = Math.min(s.length, from + 96);
    while (i < limit && /[\s:=]/.test(s[i])) i++;
    if (i >= limit) continue;
    const ch = s[i];
    if (ch === '{') {
      const end = findMatchingBrace(s, i);
      if (end > i) {
        try { return JSON.parse(s.slice(i, end)); } catch { /* try next occurrence */ }
      }
    } else if (ch === "'" || ch === '"') {
      const lit = readJsString(s, i);
      if (lit) {
        try { return JSON.parse(lit); } catch { /* try next occurrence */ }
      }
    }
  }
  return null;
}

export function extractYtInitialPlayerResponse(html) {
  const s = String(html ?? '').trim();
  if (s.startsWith('{')) {
    try {
      const j = JSON.parse(s);
      if (j && (j.captions || j.videoDetails || j.playabilityStatus)) return j;
    } catch { /* fall through */ }
  }
  return extractAssignedJson(s, 'ytInitialPlayerResponse');
}

export function textOf(node) {
  if (!node) return '';
  if (typeof node === 'string') return node;
  if (typeof node.simpleText === 'string') return node.simpleText;
  if (Array.isArray(node.runs)) return node.runs.map((r) => (r && typeof r.text === 'string' ? r.text : '')).join('');
  if (typeof node.content === 'string') return node.content;
  if (node.text && typeof node.text === 'object') return textOf(node.text);
  if (typeof node.text === 'string') return node.text;
  return '';
}

export function parsePlayerInfo(obj) {
  if (!obj || typeof obj !== 'object') return null;
  const vd = obj.videoDetails || {};
  const ps = obj.playabilityStatus || {};
  const tracks = [];
  const arr = obj.captions && obj.captions.playerCaptionsTracklistRenderer
    ? obj.captions.playerCaptionsTracklistRenderer.captionTracks : null;
  if (Array.isArray(arr)) {
    for (const t of arr) {
      if (!t || typeof t !== 'object') continue;
      const baseUrl = typeof t.baseUrl === 'string' ? t.baseUrl : '';
      const lang = typeof t.languageCode === 'string' ? t.languageCode : '';
      if (!baseUrl || !lang) continue;
      const kind = typeof t.kind === 'string' ? t.kind : '';
      const vssId = typeof t.vssId === 'string' ? t.vssId : '';
      tracks.push({
        baseUrl,
        lang,
        kind,
        vssId,
        isAuto: kind.toLowerCase() === 'asr' || vssId.startsWith('a.'),
        name: textOf(t.name) || lang
      });
    }
  }
  return {
    videoId: typeof vd.videoId === 'string' ? vd.videoId : '',
    title: typeof vd.title === 'string' ? vd.title : '',
    status: typeof ps.status === 'string' ? ps.status : '',
    reason: typeof ps.reason === 'string' ? ps.reason : '',
    tracks
  };
}

export function langMatches(code, lang) {
  const a = String(code ?? '').toLowerCase().split(/[-_]/)[0];
  const b = String(lang ?? '').toLowerCase().split(/[-_]/)[0];
  return !!a && a === b;
}

/** Choose the caption track like Nava desktop/TV: target language first, then English, then any. */
export function pickCaptionTrack(tracks, target) {
  const list = Array.isArray(tracks) ? tracks : [];
  if (!list.length) return null;
  const t = normalizeLang(target) || String(target ?? '').toLowerCase();
  let i = list.findIndex((x) => langMatches(x.lang, t) && !x.isAuto);
  if (i >= 0) return { track: list[i], alreadyTarget: true };
  i = list.findIndex((x) => langMatches(x.lang, t));
  if (i >= 0) return { track: list[i], alreadyTarget: true };
  i = list.findIndex((x) => langMatches(x.lang, 'en') && !x.isAuto);
  if (i >= 0) return { track: list[i], alreadyTarget: false };
  i = list.findIndex((x) => langMatches(x.lang, 'en'));
  if (i >= 0) return { track: list[i], alreadyTarget: false };
  i = list.findIndex((x) => !x.isAuto);
  if (i >= 0) return { track: list[i], alreadyTarget: false };
  return { track: list[0], alreadyTarget: false };
}

export function parseJson3(body) {
  const out = [];
  let root;
  try { root = typeof body === 'string' ? JSON.parse(body) : body; } catch { return out; }
  const events = root && Array.isArray(root.events) ? root.events : [];
  for (const ev of events) {
    if (!ev) continue;
    const start = Number(ev.tStartMs) || 0;
    const dur = Number(ev.dDurationMs) || 0;
    let raw = '';
    if (Array.isArray(ev.segs)) {
      for (const seg of ev.segs) raw += seg && typeof seg.utf8 === 'string' ? seg.utf8 : '';
    } else if (typeof ev.utf8 === 'string') raw = ev.utf8;
    const text = cleanCaptionText(raw);
    if (!text) continue;
    let end = start + dur;
    if (end <= start) end = start + 1500;
    out.push({ startMs: start, endMs: end, text });
  }
  out.sort((a, b) => a.startMs - b.startMs);
  return out;
}

function attrOf(attrs, name) {
  const re = new RegExp(`(?:^|\\s)${name}="([^"]*)"`);
  const m = attrs.match(re);
  return m ? m[1] : null;
}

export function parseCaptionsXml(body) {
  const out = [];
  const textTag = /<text\b([^>]*)>([\s\S]*?)<\/text>/g;
  let m;
  while ((m = textTag.exec(body)) !== null) {
    const text = cleanCaptionText(m[2]);
    if (!text) continue;
    const start = parseFloat(attrOf(m[1], 'start') || '0') || 0;
    const dur = parseFloat(attrOf(m[1], 'dur') || '2') || 2;
    const sm = Math.round(start * 1000);
    let em = Math.round((start + dur) * 1000);
    if (em <= sm) em = sm + 1500;
    out.push({ startMs: sm, endMs: em, text });
  }
  if (out.length) return out.sort((a, b) => a.startMs - b.startMs);
  const pTag = /<p\s([^>]*)>([\s\S]*?)<\/p>/g;
  while ((m = pTag.exec(body)) !== null) {
    const text = cleanCaptionText(m[2].replace(/<[^>]*>/g, ''));
    if (!text) continue;
    const sm = Math.round(parseFloat(attrOf(m[1], 't') || '0') || 0);
    const dur = parseFloat(attrOf(m[1], 'd') || '1500') || 1500;
    let em = Math.round(sm + dur);
    if (em <= sm) em = sm + 1500;
    out.push({ startMs: sm, endMs: em, text });
  }
  return out.sort((a, b) => a.startMs - b.startMs);
}

/** Clean a YouTube caption fragment (strips <c>/<00:00:00.000> tags and normalizes spaces). */
export function cleanCaptionText(raw) {
  let s = String(raw ?? '');
  s = s.replace(/<[^>]*>/g, '');
  s = decodeEntities(s);
  s = s.replace(/\u00a0/g, ' ');
  s = s.replace(/[ \t]+/g, ' ').replace(/\s*\n\s*/g, ' ').trim();
  return s;
}

export function parseCaptionsBody(body) {
  const t = String(body ?? '').replace(/^\uFEFF/, '').trimStart();
  if (!t) return [];
  if (t.startsWith('{')) return parseJson3(t);
  if (t.startsWith('<')) return parseCaptionsXml(t);
  return [];
}

const MERGE_MIN_MS = 1800;
const MERGE_MAX_MS = 6000;
const MERGE_MAX_CHARS = 85;
const MERGE_MAX_GAP_MS = 1200;
const MERGE_TIGHT_GAP_MS = 400;

function endsSentence(text) {
  const t = String(text ?? '').trimEnd();
  if (!t) return false;
  return '.?!…。？！؟'.includes(t[t.length - 1]);
}

function isCjk(code) {
  return (code >= 0x3040 && code <= 0x30ff) || (code >= 0x3400 && code <= 0x4dbf) ||
    (code >= 0x4e00 && code <= 0x9fff) || (code >= 0xac00 && code <= 0xd7af);
}

function joinText(a, b) {
  const x = String(a ?? '').trimEnd();
  const y = String(b ?? '').trimStart();
  if (!x) return y;
  if (!y) return x;
  const last = x.charCodeAt(x.length - 1);
  const first = y.charCodeAt(0);
  return isCjk(last) || isCjk(first) ? x + y : `${x} ${y}`;
}

/**
 * Merge short adjacent caption fragments into readable ~1.8–6 s lines, mirroring Nava TV:
 * merge when the previous line is under 1.8 s (or the gap is under 400 ms), never past 6 s or
 * 85 characters, break on sentence punctuation, never bridge a gap over 1.2 s, never overlap.
 */
export function mergeCaptionCues(raw) {
  const out = [];
  for (const c of raw) {
    const text = String(c.text ?? '').trim();
    if (!text) continue;
    const cStart = Math.max(0, c.startMs);
    let cEnd = c.endMs;
    if (cEnd <= cStart) cEnd = cStart + 1500;
    const last = out[out.length - 1];
    if (last) {
      if (cStart < last.startMs) continue;
      const gap = cStart - last.endMs;
      const lastDur = last.endMs - last.startMs;
      const combinedEnd = Math.max(cEnd, last.endMs);
      const combinedDur = combinedEnd - last.startMs;
      const combinedLen = last.text.length + 1 + text.length;
      const canMerge = gap <= MERGE_MAX_GAP_MS && combinedDur <= MERGE_MAX_MS &&
        combinedLen <= MERGE_MAX_CHARS && !endsSentence(last.text) &&
        (lastDur < MERGE_MIN_MS || gap <= MERGE_TIGHT_GAP_MS);
      if (canMerge) {
        last.endMs = combinedEnd;
        last.text = joinText(last.text, text);
        last.original = last.text;
        continue;
      }
      if (last.endMs > cStart) last.endMs = Math.max(cStart, last.startMs + 200);
    }
    out.push({ startMs: cStart, endMs: cEnd, text, original: text });
  }
  for (let i = 0; i < out.length - 1; i++) {
    const a = out[i];
    const b = out[i + 1];
    if (a.endMs > b.startMs) a.endMs = Math.max(b.startMs, a.startMs + 1);
  }
  return out.map((c, i) => ({
    index: i + 1,
    startMs: c.startMs,
    endMs: c.endMs,
    startRaw: formatSrtTime(c.startMs),
    endRaw: formatSrtTime(c.endMs),
    text: c.text,
    original: c.original,
    translation: null
  }));
}

// ---- YouTube caption fetch (InnerTube first, watch page fallback) ---------

function parseJsonSafe(text) {
  try { return JSON.parse(String(text ?? '')); } catch { return null; }
}

function captionError(message, code, extra = {}) {
  const err = new Error(message);
  err.code = code;
  return Object.assign(err, extra);
}

const PROXY_UPDATE_MESSAGE =
  'YouTube now blocks plain caption links (it needs a proof-of-origin token), so captions only work through the updated Cloudflare Worker. Open cloudflare-worker.js from the Nava repository, paste it over the old code in your Cloudflare Worker and click Deploy once — then try again.';

/**
 * Fetch and parse a YouTube video's captions through a CORS proxy.
 *
 * `get(url)` and `post(url, bodyObject)` resolve to `{ status, text }` (status 0 when the
 * network failed) and are injected by the caller, so the whole chain is testable under Node.
 *
 * Flow:
 *   1. POST the InnerTube player request as the ANDROID app client. Its caption tracks are
 *      NOT PO-token gated, so a plain GET of baseUrl returns the real captions. (Requires the
 *      v2 Cloudflare Worker that relays POST to youtubei/v1/player.)
 *   2. Otherwise (or when the proxy cannot POST) GET the watch page HTML and read
 *      `ytInitialPlayerResponse`. Those tracks normally carry `exp=xpe` and answer an empty body.
 *   3. Pick the track (target → manual English → auto English → any), fetch its caption URL
 *      (fmt=json3 first, then the raw baseUrl), and on an empty/gated body fall through to the
 *      other tracks of that language and then to un-gated tracks.
 *
 * Resolves to `{ videoId, title, track, alreadyTarget, cues, source, attempts }`.
 */
export async function fetchYoutubeCaptions(videoId, { target = 'fa', get, post = null } = {}) {
  const attempts = [];
  let info = null;
  let blocked = null;
  let source = '';
  let postStatus = 0;

  if (typeof post === 'function') {
    try {
      const res = await post(INNERTUBE_PLAYER_URL, buildInnertubePlayerBody(videoId));
      postStatus = (res && Number(res.status)) || 0;
      if (postStatus >= 200 && postStatus < 300) {
        const pi = parsePlayerInfo(parseJsonSafe(res.text));
        if (pi && pi.status === 'OK') {
          info = pi;
          source = 'innertube';
          if (!pi.tracks.length) attempts.push('innerTube: no caption tracks');
        } else if (pi && pi.status) {
          blocked = blocked || pi;
          attempts.push(`innerTube: ${pi.status}${pi.reason ? ' — ' + pi.reason : ''}`);
        } else {
          attempts.push('innerTube: unreadable response');
        }
      } else {
        attempts.push(`innerTube HTTP ${postStatus}`);
      }
    } catch (e) {
      attempts.push(`innerTube: ${e && e.message ? e.message : e}`);
    }
  }

  // InnerTube answered with status OK (even with zero tracks) is authoritative about whether
  // the video has captions; only fall back to the watch page when it gave no usable answer.
  if (!info && typeof get === 'function') {
    try {
      const res = await get(buildWatchUrl(videoId));
      const st = (res && Number(res.status)) || 0;
      if (st >= 200 && st < 300) {
        const pi = parsePlayerInfo(extractYtInitialPlayerResponse(res.text));
        if (pi && pi.status === 'OK') {
          info = pi;
          source = 'watch';
          if (!pi.tracks.length) attempts.push('watch: no caption tracks');
        } else if (pi && pi.status) {
          blocked = blocked || pi;
          attempts.push(`watch: ${pi.status}${pi.reason ? ' — ' + pi.reason : ''}`);
        } else {
          attempts.push('watch: could not read the video page');
        }
      } else {
        attempts.push(`watch HTTP ${st}`);
      }
    } catch (e) {
      attempts.push(`watch: ${e && e.message ? e.message : e}`);
    }
  }

  if (!info) {
    if (blocked) {
      throw captionError(`YouTube says this video is not playable — ${blocked.reason || blocked.status}.`, 'NOT_PLAYABLE', { attempts });
    }
    throw captionError(
      `Could not read this video on YouTube (${attempts.join(' · ') || 'no response'}). Check the proxy URL in Settings.`,
      'PLAYER_FAILED', { attempts }
    );
  }
  if (info.status && info.status !== 'OK') {
    throw captionError(`YouTube says this video is not playable — ${info.reason || info.status}.`, 'NOT_PLAYABLE', { attempts });
  }
  if (!info.tracks.length) {
    throw captionError('This video has no captions (or the owner turned them off).', 'NO_CAPTIONS', { attempts });
  }

  const picked = pickCaptionTrack(info.tracks, target);
  if (!picked) throw captionError('This video has no captions (or the owner turned them off).', 'NO_CAPTIONS', { attempts });

  let empties = 0;
  let gatedTried = false;
  let lastTrack = picked.track;
  for (const track of orderCaptionCandidates(info.tracks, picked.track)) {
    lastTrack = track;
    if (isPoTokenGated(track.baseUrl)) gatedTried = true;
    const urls = [...new Set([buildCaptionUrl(track.baseUrl), String(track.baseUrl ?? '').trim()].filter(Boolean))];
    for (const url of urls) {
      let res;
      try {
        res = await get(url);
      } catch (e) {
        attempts.push(`caption fetch: ${e && e.message ? e.message : e}`);
        continue;
      }
      const st = (res && Number(res.status)) || 0;
      if (st < 200 || st >= 300) { attempts.push(`caption HTTP ${st}`); continue; }
      const text = String((res && res.text) ?? '');
      if (!text.trim()) { empties++; continue; }
      const raw = parseCaptionsBody(text);
      if (!raw.length) continue;
      const cues = mergeCaptionCues(raw);
      if (!cues.length) continue;
      return {
        videoId,
        title: info.title || videoId,
        track,
        alreadyTarget: langMatches(track.lang, target),
        cues,
        source,
        attempts
      };
    }
  }

  if (gatedTried && (postStatus < 200 || postStatus >= 300)) {
    // The proxy could not fetch the ANDROID-client player response (a v1 GET-only Worker
    // answers 405, and the browser blocks the preflight so `post` throws with status 0).
    throw captionError(PROXY_UPDATE_MESSAGE, 'PROXY_UPDATE_REQUIRED', { attempts });
  }
  if (empties > 0) {
    throw captionError(
      `YouTube returned an empty caption track for “${lastTrack.name || lastTrack.lang}”. ${PROXY_UPDATE_MESSAGE}`,
      'CAPTIONS_EMPTY', { attempts }
    );
  }
  throw captionError('YouTube returned no readable caption text for this video.', 'CAPTIONS_EMPTY', { attempts });
}

// ---- YouTube search page ------------------------------------------------

function walkObjects(node, visit) {
  if (!node || typeof node !== 'object') return;
  if (Array.isArray(node)) {
    for (const x of node) walkObjects(x, visit);
    return;
  }
  visit(node);
  for (const k of Object.keys(node)) walkObjects(node[k], visit);
}

function findVideoIdDeep(node) {
  let found = null;
  walkObjects(node, (o) => {
    if (found) return;
    if (o.watchEndpoint && isValidVideoId(o.watchEndpoint.videoId)) { found = o.watchEndpoint.videoId; return; }
    if (o.reelWatchEndpoint && isValidVideoId(o.reelWatchEndpoint.videoId)) { found = o.reelWatchEndpoint.videoId; return; }
    if (typeof o.contentId === 'string' && isValidVideoId(o.contentId)) { found = o.contentId; }
  });
  return found;
}

function lastThumbUrl(thumb) {
  if (!thumb) return '';
  const list = Array.isArray(thumb.thumbnails) ? thumb.thumbnails : [];
  if (list.length) return list[list.length - 1].url || '';
  if (thumb.thumbnailViewModel && thumb.thumbnailViewModel.image && Array.isArray(thumb.thumbnailViewModel.image.sources)) {
    const s = thumb.thumbnailViewModel.image.sources;
    return s.length ? s[s.length - 1].url || '' : '';
  }
  if (thumb.thumbnails && thumb.thumbnails.thumbnails) return lastThumbUrl(thumb.thumbnails);
  return '';
}

function normalizeSearchItem(item) {
  const title = String(item.title || '').trim();
  const videoId = String(item.videoId || '');
  if (!title || !isValidVideoId(videoId)) return null;
  return {
    videoId,
    title,
    channel: String(item.channel || '').trim(),
    duration: String(item.duration || '').trim(),
    views: String(item.views || '').trim(),
    thumbnail: String(item.thumbnail || '')
  };
}

/**
 * Parse a YouTube results page (desktop, mobile or lockup view models) into up to `limit` results.
 * Accepts the full HTML document or a raw ytInitialData JSON string.
 */
export function parseYouTubeSearchResults(html, { limit = 30 } = {}) {
  const src = String(html ?? '');
  let data = null;
  const trimmed = src.trim();
  if (trimmed.startsWith('{')) {
    try { data = JSON.parse(trimmed); } catch { data = null; }
  }
  if (!data) data = extractAssignedJson(src, 'ytInitialData');
  if (!data) return [];

  const items = [];
  walkObjects(data, (o) => {
    if (o.videoRenderer) {
      const v = o.videoRenderer;
      const item = normalizeSearchItem({
        videoId: v.videoId,
        title: textOf(v.title),
        channel: textOf(v.ownerText) || textOf(v.longBylineText),
        duration: textOf(v.lengthText),
        views: textOf(v.viewCountText) || textOf(v.shortViewCountText),
        thumbnail: lastThumbUrl(v.thumbnail)
      });
      if (item) items.push(item);
    } else if (o.videoWithContextRenderer) {
      const v = o.videoWithContextRenderer;
      const item = normalizeSearchItem({
        videoId: v.navigationEndpoint && v.navigationEndpoint.watchEndpoint ? v.navigationEndpoint.watchEndpoint.videoId : '',
        title: textOf(v.headline),
        channel: textOf(v.shortBylineText),
        duration: textOf(v.lengthText),
        views: textOf(v.shortViewCountText),
        thumbnail: lastThumbUrl(v.thumbnail)
      });
      if (item) items.push(item);
    } else if (o.lockupViewModel) {
      const lv = o.lockupViewModel;
      const meta = (lv.metadata && lv.metadata.lockupMetadataViewModel) || {};
      const parts = [];
      walkObjects(meta, (x) => {
        if (x.metadataParts && Array.isArray(x.metadataParts)) {
          for (const p of x.metadataParts) {
            const t = textOf(p);
            if (t) parts.push(t);
          }
        }
      });
      const channel = parts[0] || '';
      const extra = parts.slice(1).join(' · ');
      const overlay = lv.contentImage && lv.contentImage.thumbnailViewModel &&
        lv.contentImage.thumbnailViewModel.overlays ? lv.contentImage.thumbnailViewModel.overlays : [];
      const badge = overlay.length ? textOf(overlay[0]) : '';
      const item = normalizeSearchItem({
        videoId: findVideoIdDeep(lv),
        title: textOf(meta.title),
        channel,
        duration: badge || extra,
        views: extra,
        thumbnail: lastThumbUrl(lv.contentImage && lv.contentImage.thumbnailViewModel ? lv.contentImage.thumbnailViewModel.image : null)
      });
      if (item) items.push(item);
    }
  });

  const seen = new Set();
  const unique = [];
  for (const it of items) {
    if (seen.has(it.videoId)) continue;
    seen.add(it.videoId);
    unique.push(it);
    if (unique.length >= limit) break;
  }
  return unique;
}

/** Human-friendly duration mm:ss for subtitles metadata. */
export function formatDurationMs(ms) {
  const s = Math.max(0, Math.round((Number(ms) || 0) / 1000));
  const h = Math.floor(s / 3600);
  const m = Math.floor(s / 60) % 60;
  const r = s % 60;
  return h > 0
    ? `${h}:${String(m).padStart(2, '0')}:${String(r).padStart(2, '0')}`
    : `${m}:${String(r).padStart(2, '0')}`;
}

/** Compact cue clock for the transcript list: `MM:SS`, or `H:MM:SS` past an hour. */
export function formatTranscriptTime(ms) {
  const total = Math.max(0, Math.floor((Number(ms) || 0) / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor(total / 60) % 60;
  const s = total % 60;
  return h > 0
    ? `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`
    : `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
}

/**
 * Shape cues for the fixed-height translated transcript panel under the YouTube player.
 * Each entry carries the seek seconds, a `MM:SS` timestamp, the translated text (or the
 * cleaned original when a cue was not translated) and the subtle original line underneath.
 */
export function buildTranscriptEntries(cues, { lang = '' } = {}) {
  const list = Array.isArray(cues) ? cues : [];
  return list.map((cue, i) => {
    const original = cleanCueText(cue.text);
    const rawTr = cue.translation != null ? String(cue.translation).trim() : '';
    const translated = !!rawTr && rawTr !== original;
    const text = translated ? rawTr : original;
    const startMs = Number(cue.startMs) || 0;
    return {
      index: i,
      seconds: Math.max(0, startMs / 1000),
      time: formatTranscriptTime(startMs),
      text,
      original: translated ? original : '',
      translated,
      rtl: translated && lang === 'fa'
    };
  });
}

/** Find the cue active at time `tSec` (binary search over startMs). Returns index or -1. */
export function findActiveCue(cues, tSec) {
  const list = Array.isArray(cues) ? cues : [];
  const ms = tSec * 1000;
  let lo = 0;
  let hi = list.length - 1;
  let ans = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (list[mid].startMs <= ms) { ans = mid; lo = mid + 1; } else hi = mid - 1;
  }
  if (ans < 0) return -1;
  for (let i = ans; i >= 0; i--) {
    if (ms >= list[i].startMs && ms < list[i].endMs) return i;
    if (i < ans && ms - list[i].endMs > 4000) break;
  }
  return -1;
}

// ---------------------------------------------------------------------------
// Speech engine selection (iOS-safe dictation)
// ---------------------------------------------------------------------------

/** True on iPhone/iPad/iPod (including iPadOS reporting itself as a Mac with touch). */
export function detectIOS(navLike = {}) {
  const ua = String(navLike.userAgent || '');
  const platform = String(navLike.platform || '');
  const touch = Number(navLike.maxTouchPoints || 0);
  return /iPad|iPhone|iPod/.test(ua) || (platform === 'MacIntel' && touch > 1);
}

/** Errors after which the microphone must never be started again without a tap. */
export const SPEECH_BLOCKING_ERRORS = Object.freeze(['not-allowed', 'service-not-allowed', 'aborted']);

/**
 * Whether a finished speech-recognition session may be restarted automatically.
 * iOS Safari asks for the microphone again on every programmatic start() and drops
 * the session after a short pause without returning text, so on iOS each session is
 * one explicit user tap. Permission errors never auto-restart on any platform.
 */
export function shouldAutoRestartSpeech({ isIOS = false, listening = true, mode = 'speech', error = '' } = {}) {
  if (!listening || mode !== 'speech') return false;
  if (isIOS) return false;
  const err = String(error || '').toLowerCase();
  if (SPEECH_BLOCKING_ERRORS.includes(err)) return false;
  return true;
}

/** Map a SpeechRecognition error code to the kind of message the UI should show. */
export function classifySpeechError(error) {
  const err = String(error || '').toLowerCase();
  if (err === 'not-allowed' || err === 'service-not-allowed') return 'permission';
  if (err === 'network') return 'network';
  if (err === 'no-speech' || err === 'aborted') return 'silent';
  return 'other';
}

/**
 * Pick the recording engine for a mic tap.
 *   'speech'  → Web Speech API (Safari / Chrome dictation)
 *   'gemini'  → MediaRecorder → Gemini audio transcription
 *   ''        → neither available
 * On iOS a saved Gemini key wins by default: Safari's webkitSpeechRecognition stops
 * after a short pause and often returns empty text for Persian. `preference` is an
 * explicit choice ('speech' | 'gemini' | '') from the engine switch under the mic.
 */
export function chooseSpeechEngine({ isIOS = false, hasSR = false, hasGeminiKey = false, hasLocal = false, preference = '' } = {}) {
  const pref = String(preference || '');
  if (pref === 'local' && hasLocal) return 'local';
  if (pref === 'gemini' && hasGeminiKey) return 'gemini';
  if (pref === 'speech' && hasSR) return 'speech';
  // Nava's own local engine (tinyasr in WebAssembly) is the default everywhere: it works
  // offline, needs no key, and does not depend on Safari's flaky dictation service.
  if (hasLocal) return 'local';
  if (isIOS && hasGeminiKey) return 'gemini';
  if (hasSR) return 'speech';
  if (hasGeminiKey) return 'gemini';
  return '';
}


// ---------------------------------------------------------------------------
// Local engines (v2): model catalog, language routing and audio resampling
// ---------------------------------------------------------------------------

/** Cache Storage bucket holding downloaded model packs (kept across app updates). */
export const MODEL_CACHE_NAME = 'nava-models-v1';
/** Same-origin folder where the .gz packs are published (gh-pages/models/). */
export const MODEL_BASE_URL = './models/';

/** Every model file, its exact compressed size in bytes (verified after download). */
export const MODEL_FILES = Object.freeze({
  'en-fa.tzf.gz': 30111631,
  'tr-az.tzf.gz': 31313496,
  'silero_vad.onnx.gz': 1936861,
  'core.ttpack.gz': 25417297,
  'en.ttpack.gz': 3379341,
  'en_in.ttpack.gz': 7045355,
  'en_out.ttpack.gz': 7479962,
  'fa.ttpack.gz': 3387800,
  'fa_in.ttpack.gz': 6999241,
  'fa_out.ttpack.gz': 7398815,
  'tr.ttpack.gz': 3386264,
  'tr_in.ttpack.gz': 6998549,
  'tr_out.ttpack.gz': 7404933
});

/** "29 MB" (powers of 1024, rounded like the store listing). */
export function formatModelSize(bytes) {
  const mb = Number(bytes || 0) / 1048576;
  return mb >= 9.95 || mb < 1 ? `${Math.round(mb)} MB` : `${mb.toFixed(1)} MB`;
}

function makePack(base, files) {
  const bytes = files.reduce((sum, f) => sum + MODEL_FILES[f], 0);
  return Object.freeze({ ...base, files: Object.freeze(files.slice()), bytes, size: formatModelSize(bytes) });
}

/** All downloadable packs, in display order. */
export const LOCAL_PACKS = Object.freeze([
  makePack({
    id: 'speech-en-fa', kind: 'speech', label: 'Speech · EN / FA', note: 'English & Persian voice typing',
    langs: ['en', 'fa'], tzf: 'en-fa.tzf.gz', vad: 'silero_vad.onnx.gz'
  }, ['en-fa.tzf.gz', 'silero_vad.onnx.gz']),
  makePack({
    id: 'speech-tr-az', kind: 'speech', label: 'Speech · TR / AZ', note: 'Optional · Turkish voice typing', optional: true,
    langs: ['tr', 'az'], tzf: 'tr-az.tzf.gz', vad: 'silero_vad.onnx.gz'
  }, ['tr-az.tzf.gz', 'silero_vad.onnx.gz']),
  makePack({ id: 'translate-core', kind: 'core', label: 'Translate · Core', note: 'Shared translation core' }, ['core.ttpack.gz']),
  makePack({ id: 'translate-en', kind: 'lang', lang: 'en', label: 'Translate · EN', note: 'English pack' }, ['en.ttpack.gz', 'en_in.ttpack.gz', 'en_out.ttpack.gz']),
  makePack({ id: 'translate-fa', kind: 'lang', lang: 'fa', label: 'Translate · FA', note: 'Persian pack' }, ['fa.ttpack.gz', 'fa_in.ttpack.gz', 'fa_out.ttpack.gz']),
  makePack({ id: 'translate-tr', kind: 'lang', lang: 'tr', label: 'Translate · TR', note: 'Turkish pack' }, ['tr.ttpack.gz', 'tr_in.ttpack.gz', 'tr_out.ttpack.gz'])
]);
export const LOCAL_PACK_BY_ID = Object.freeze(Object.fromEntries(LOCAL_PACKS.map((p) => [p.id, p])));

/** The language tinyasr should recognize: the explicit pick, or the device language for Auto. */
export function resolveSpeechLang(inLang, navLang = 'en-US') {
  const explicit = normalizeLang(inLang);
  if (explicit) return explicit;
  const nav = String(navLang || '').toLowerCase();
  if (nav.startsWith('fa')) return 'fa';
  if (nav.startsWith('tr')) return 'tr';
  return 'en';
}

/** Speech model pack that contains `lang` (en/fa → en-fa, tr → tr-az). */
export function speechPackForLang(lang) {
  const l = normalizeLang(lang);
  if (l === 'tr') return 'speech-tr-az';
  return 'speech-en-fa';
}

/** Cheap script-based source language guess used when the user picked "Auto". */
export function detectTextLang(text, fallback = 'en') {
  const s = String(text || '');
  if (/[\u0600-\u06FF]/.test(s)) return 'fa';
  if (/[A-Za-z\u00C0-\u024F]/.test(s)) {
    if (/[\u011E\u011F\u00DC\u00FC\u015E\u015F\u0131\u0130\u00D6\u00F6\u00C7\u00E7]/.test(s)) return 'tr';
    return 'en';
  }
  return normalizeLang(fallback) || 'en';
}

/** Concrete local translation direction for a request ({src, tgt}) or null when the target is unknown. */
export function resolveTranslatePair({ from = 'auto', to, text = '', fallback = 'en' } = {}) {
  const tgt = normalizeLang(to);
  if (!tgt) return null;
  const src = normalizeLang(from) || detectTextLang(text, fallback);
  if (!src) return null;
  return { src, tgt };
}

/** Pack ids needed for a local translation direction (core + one pack per language). */
export function translatePacksForPair(src, tgt) {
  const ids = ['translate-core'];
  const s = normalizeLang(src);
  const t = normalizeLang(tgt);
  if (s) ids.push(`translate-${s}`);
  if (t && t !== s) ids.push(`translate-${t}`);
  return ids;
}

/** The .gz files a local translation direction needs, in load order (deduplicated). */
export function translateFilesForPair(src, tgt) {
  const s = normalizeLang(src);
  const t = normalizeLang(tgt);
  const files = ['core.ttpack.gz'];
  if (s) files.push(`${s}.ttpack.gz`, `${s}_in.ttpack.gz`);
  if (t) {
    if (!s || t !== s) files.push(`${t}.ttpack.gz`);
    files.push(`${t}_out.ttpack.gz`);
  }
  return [...new Set(files)];
}

/** Total download size of the packs needed for one translation direction. */
export function translatePairSize(src, tgt) {
  return translateFilesForPair(src, tgt).reduce((sum, f) => sum + (MODEL_FILES[f] || 0), 0);
}

/**
 * Streaming linear-interpolation resampler (chunk in → 16 kHz out, no inter-chunk clicks).
 * Used for microphone audio: iOS commonly runs the AudioContext at 44.1/48 kHz even when
 * 16 kHz was requested. When rates already match, `feed` returns a copy untouched.
 */
export class StreamResampler {
  constructor(inRate, outRate = 16000) {
    const i = Number(inRate) || 16000;
    const o = Number(outRate) || 16000;
    this.inRate = i;
    this.outRate = o;
    this.step = i / o;
    this.passthrough = i === o;
    this.tail = new Float32Array(0);
    this.pos = 0;
    this.inSamples = 0;
    this.outSamples = 0;
  }

  /** Resample the next input chunk; returns the produced 16 kHz samples (possibly empty). */
  feed(chunk) {
    if (!chunk || !chunk.length) return new Float32Array(0);
    if (this.passthrough) {
      this.inSamples += chunk.length;
      this.outSamples += chunk.length;
      return new Float32Array(chunk);
    }
    const n = chunk.length;
    const buf = new Float32Array(this.tail.length + n);
    buf.set(this.tail, 0);
    buf.set(chunk, this.tail.length);
    const last = buf.length - 1;
    const out = [];
    let pos = this.pos;
    while (pos < last) {
      const i0 = Math.floor(pos);
      const frac = pos - i0;
      const a = buf[i0];
      const b = buf[i0 + 1];
      out.push(a + (b - a) * frac);
      pos += this.step;
    }
    // Keep the sample at floor(pos) (and anything after it) for the next chunk's interpolation.
    const keepFrom = Math.min(Math.floor(pos), buf.length);
    this.tail = buf.slice(keepFrom);
    this.pos = pos - keepFrom;
    this.inSamples += n;
    const res = Float32Array.from(out);
    this.outSamples += res.length;
    return res;
  }
}

/** One-shot resample helper (whole buffer). */
export function resampleFloat32(input, inRate, outRate = 16000) {
  const src = input instanceof Float32Array ? input : Float32Array.from(input || []);
  const r = new StreamResampler(inRate, outRate);
  return r.feed(src);
}

/** Concatenate Float32Array chunks into one buffer. */
export function concatFloat32(chunks) {
  const parts = Array.from(chunks || []).filter((c) => c && c.length);
  const total = parts.reduce((n, c) => n + c.length, 0);
  const out = new Float32Array(total);
  let off = 0;
  for (const c of parts) { out.set(c, off); off += c.length; }
  return out;
}

/** Peak of a 16 kHz f32 clip (used to detect a silent/blocked microphone recording). */
export function pcmPeak(pcm) {
  let max = 0;
  for (let i = 0; i < pcm.length; i++) {
    const v = Math.abs(pcm[i]);
    if (v > max) max = v;
  }
  return max;
}
