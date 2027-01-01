/* Nava web app — UI glue on top of js/nava-core.js */
import {
  APP_VERSION, DEFAULT_PROXY_URL, LANG_NAMES, MAX_RECORD_MS,
  normalizeLang, formatElapsed, cleanCueText,
  parseSubtitles, serializeSrt, formatSrtTime, translateLines,
  TranslationChain, translateWithGemini, transcribeWithGemini,
  classifyYouTubeInput, fetchYoutubeCaptions,
  buildSearchUrl, applyProxy, normalizeProxyUrl,
  resolveProxyUrl, isDefaultProxyUrl, normalizeProxySetting,
  parseYouTubeSearchResults, formatDurationMs, findActiveCue,
  buildYtEmbedUrl, ytEmbedErrorMessage, buildTranscriptEntries,
  YT_IFRAME_ALLOW, YT_REFERRER_POLICY,
  detectIOS, shouldAutoRestartSpeech, classifySpeechError, chooseSpeechEngine,
  resolveSpeechLang, speechPackForLang, resolveTranslatePair, formatModelSize,
  LOCAL_PACKS, LOCAL_PACK_BY_ID, StreamResampler
} from './nava-core.js';
import { LocalEngines } from './local-engines.js';

const $ = (id) => document.getElementById(id);
const store = {
  get(key, fallback = '') {
    try { const v = localStorage.getItem(key); return v == null ? fallback : v; } catch { return fallback; }
  },
  set(key, value) {
    try { localStorage.setItem(key, value); } catch { /* storage full or blocked */ }
  },
  remove(key) {
    try { localStorage.removeItem(key); } catch { /* ignore */ }
  }
};

const K = {
  gemini: 'nava.geminiKey',
  proxy: 'nava.proxyUrl',
  prefs: 'nava.prefs',
  history: 'nava.history'
};

// ---------------------------------------------------------------------------
// DOM references
// ---------------------------------------------------------------------------
const els = {
  app: $('app'),
  offlineChip: $('offlineChip'),
  // tabs
  tabMain: $('tab-main'), tabSubs: $('tab-subs'), tabSettings: $('tab-settings'),
  tabBtns: { main: $('tabbtn-main'), subs: $('tabbtn-subs'), settings: $('tabbtn-settings') },
  // main
  inLang: $('inLang'), outLang: $('outLang'),
  micCard: document.querySelector('.mic-card'), micBtn: $('micBtn'), micStatus: $('micStatus'), micHint: $('micHint'), micEngine: $('micEngine'),
  micPrompt: $('micPrompt'), micPromptText: $('micPromptText'), micPromptProgress: $('micPromptProgress'), micPromptFill: $('micPromptFill'),
  micPromptStatus: $('micPromptStatus'), micPromptBtn: $('micPromptBtn'),
  transcript: $('transcript'), copyTranscript: $('copyTranscript'),
  translation: $('translation'), trProvider: $('trProvider'), copyTranslation: $('copyTranslation'),
  translateBtn: $('translateBtn'), transStatus: $('transStatus'),
  trPrompt: $('trPrompt'), trPromptText: $('trPromptText'), trPromptProgress: $('trPromptProgress'), trPromptFill: $('trPromptFill'),
  trPromptStatus: $('trPromptStatus'), trPromptBtn: $('trPromptBtn'),
  mainModelsTag: $('mainModelsTag'), mainModelList: $('mainModelList'),
  settingsModelsTag: $('settingsModelsTag'), settingsModelList: $('settingsModelList'),
  historyList: $('historyList'), clearHistory: $('clearHistory'),
  // subtitles
  subTarget: $('subTarget'),
  proxyBadge: $('proxyBadge'), proxyTag: $('proxyTag'), ytInput: $('ytInput'), ytGo: $('ytGo'), ytHint: $('ytHint'),
  ytProgress: $('ytProgress'), ytProgressFill: $('ytProgressFill'), ytProgressText: $('ytProgressText'),
  ytResults: $('ytResults'), ytPlayerWrap: $('ytPlayerWrap'), ytPlayer: $('ytPlayer'), ytCaption: $('ytCaption'),
  ytEmbedNotice: $('ytEmbedNotice'), ytTranscript: $('ytTranscript'), ytTranscriptMeta: $('ytTranscriptMeta'),
  ytTitle: $('ytTitle'), ytOpen: $('ytOpen'), ytCopy: $('ytCopy'), ytDownload: $('ytDownload'), ytMessage: $('ytMessage'),
  dropZone: $('dropZone'), subFile: $('subFile'), subPaste: $('subPaste'), subLoadPaste: $('subLoadPaste'),
  subMeta: $('subMeta'), subTranslate: $('subTranslate'),
  subProgress: $('subProgress'), subProgressFill: $('subProgressFill'), subProgressText: $('subProgressText'), subCancel: $('subCancel'),
  subSearchRow: $('subSearchRow'), subSearch: $('subSearch'), subCount: $('subCount'), subPrev: $('subPrev'), subNext: $('subNext'),
  cueBox: $('cueBox'), subCopy: $('subCopy'), subDownload: $('subDownload'),
  // settings
  geminiKey: $('geminiKey'), geminiToggle: $('geminiToggle'), geminiSave: $('geminiSave'), geminiTest: $('geminiTest'),
  geminiClear: $('geminiClear'), geminiStatus: $('geminiStatus'),
  proxyUrl: $('proxyUrl'), proxySave: $('proxySave'), proxyTest: $('proxyTest'), proxyClear: $('proxyClear'), proxyStatus: $('proxyStatus'),
  installBtn: $('installBtn'), versionBadge: $('versionBadge')
};

const state = {
  tab: 'main',
  settings: { geminiKey: '', proxyUrl: DEFAULT_PROXY_URL },
  prefs: { inLang: 'auto', outLang: 'fa', subTarget: 'fa', speechEngine: '' },
  history: [],
  activeEntryId: null,
  translateToken: 0,
  deferredInstall: null
};

const chain = new TranslationChain({ geminiKey: '' });
const localEngines = new LocalEngines();
chain.setLocalProvider(localEngines.createTranslationProvider());

// ---------------------------------------------------------------------------
// Small UI helpers
// ---------------------------------------------------------------------------
function uid() {
  return Date.now().toString(36) + Math.random().toString(36).slice(2, 7);
}

function setDir(el, rtl) {
  el.classList.toggle('rtl', !!rtl);
  if (el.tagName === 'TEXTAREA' || el.tagName === 'DIV' || el.tagName === 'P') el.dir = rtl ? 'rtl' : 'ltr';
}

function isPersianText(text) {
  return /[\u0600-\u06FF]/.test(String(text || ''));
}

function autoGrow(el) {
  if (!el) return;
  el.style.height = 'auto';
  const next = Math.max(92, Math.min(180, el.scrollHeight + 2));
  el.style.height = next + 'px';
}

function setStatus(el, text, kind = '') {
  if (!el) return;
  el.textContent = text || '';
  const base = el.classList.contains('status-text') ? 'status-text' : 'status-line';
  el.className = base + (kind ? ' ' + kind : '');
}

function flashButton(btn, label, cls = 'copied', ms = 1500) {
  if (!btn) return;
  if (!btn.dataset.label) btn.dataset.label = btn.textContent;
  btn.textContent = label;
  btn.classList.add(cls);
  clearTimeout(btn._flashTimer);
  btn._flashTimer = setTimeout(() => {
    btn.textContent = btn.dataset.label;
    btn.classList.remove(cls);
  }, ms);
}

function fallbackCopy(text) {
  const ta = document.createElement('textarea');
  ta.value = text;
  ta.setAttribute('readonly', '');
  ta.style.position = 'fixed';
  ta.style.opacity = '0';
  ta.style.top = '0';
  document.body.appendChild(ta);
  ta.select();
  ta.setSelectionRange(0, text.length);
  const ok = document.execCommand && document.execCommand('copy');
  ta.remove();
  if (!ok) throw new Error('copy failed');
}

async function copyText(text, btn) {
  if (!text || !String(text).trim()) return false;
  try {
    if (navigator.clipboard && window.isSecureContext) await navigator.clipboard.writeText(String(text));
    else fallbackCopy(String(text));
    if (btn) flashButton(btn, 'Copied ✓');
    return true;
  } catch (e) {
    try {
      fallbackCopy(String(text));
      if (btn) flashButton(btn, 'Copied ✓');
      return true;
    } catch (e2) {
      if (btn) flashButton(btn, 'Copy failed', 'confirm');
      return false;
    }
  }
}

function downloadTextFile(text, filename, mime = 'application/x-subrip;charset=utf-8') {
  const blob = new Blob([text], { type: mime });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  a.rel = 'noopener';
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 5000);
}

function fmtHistoryTime(ts) {
  try {
    return new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' }).format(new Date(ts));
  } catch {
    return new Date(ts).toLocaleString();
  }
}

// ---------------------------------------------------------------------------
// Tabs
// ---------------------------------------------------------------------------
const TAB_NAMES = ['main', 'subs', 'settings'];

function switchTab(name, { writeHash = true } = {}) {
  if (!TAB_NAMES.includes(name)) name = 'main';
  state.tab = name;
  for (const t of TAB_NAMES) {
    const on = t === name;
    const panel = els['tab' + t.charAt(0).toUpperCase() + t.slice(1)];
    const btn = els.tabBtns[t];
    panel.classList.toggle('is-active', on);
    panel.hidden = !on;
    btn.classList.toggle('is-active', on);
    btn.setAttribute('aria-selected', on ? 'true' : 'false');
  }
  if (writeHash) {
    try { history.replaceState(null, '', '#' + name); } catch { /* ignore */ }
  }
}

for (const t of TAB_NAMES) {
  els.tabBtns[t].addEventListener('click', () => switchTab(t));
}

// ---------------------------------------------------------------------------
// Settings / prefs persistence
// ---------------------------------------------------------------------------
function loadSettings() {
  state.settings.geminiKey = store.get(K.gemini, '').trim();
  // Fresh visitors (no saved override) get the built-in YouTube proxy automatically.
  const savedProxy = normalizeProxyUrl(store.get(K.proxy, ''));
  state.settings.proxyUrl = resolveProxyUrl(savedProxy.ok ? savedProxy.value : '');
  try {
    const p = JSON.parse(store.get(K.prefs, '{}'));
    if (p && typeof p === 'object') state.prefs = { ...state.prefs, ...p };
  } catch { /* ignore */ }
  if (!['auto', 'fa', 'en', 'tr'].includes(state.prefs.inLang)) state.prefs.inLang = 'auto';
  if (!['none', 'fa', 'en', 'tr'].includes(state.prefs.outLang)) state.prefs.outLang = 'fa';
  if (!['fa', 'en', 'tr'].includes(state.prefs.subTarget)) state.prefs.subTarget = 'fa';
  if (!['', 'local', 'speech', 'gemini'].includes(state.prefs.speechEngine)) state.prefs.speechEngine = '';

  els.inLang.value = state.prefs.inLang;
  els.outLang.value = state.prefs.outLang;
  els.subTarget.value = state.prefs.subTarget;
  els.geminiKey.value = state.settings.geminiKey;
  els.proxyUrl.value = state.settings.proxyUrl;
  chain.setGeminiKey(state.settings.geminiKey);
  els.versionBadge.textContent = APP_VERSION;
  updateProxyBadge();
  updateMicHintForCapabilities();
}

function savePrefs() {
  state.prefs.inLang = els.inLang.value;
  state.prefs.outLang = els.outLang.value;
  state.prefs.subTarget = els.subTarget.value;
  store.set(K.prefs, JSON.stringify(state.prefs));
}

els.inLang.addEventListener('change', savePrefs);
els.outLang.addEventListener('change', () => {
  savePrefs();
  const rtl = els.outLang.value === 'fa';
  if (!els.translation.classList.contains('is-empty')) setDir(els.translation, rtl);
});
els.subTarget.addEventListener('change', savePrefs);

// ---------------------------------------------------------------------------
// History storage
// ---------------------------------------------------------------------------
function loadHistory() {
  try {
    const raw = JSON.parse(store.get(K.history, '[]'));
    if (Array.isArray(raw)) {
      state.history = raw.filter((e) => e && typeof e.text === 'string' && e.text.trim()).slice(0, 100);
    }
  } catch {
    state.history = [];
  }
}

function saveHistory() {
  store.set(K.history, JSON.stringify(state.history.slice(0, 100)));
}

function langLabel(lang) {
  if (!lang || lang === 'auto') return 'AUTO';
  return String(lang).toUpperCase();
}

function renderHistory() {
  const list = els.historyList;
  list.innerHTML = '';
  if (!state.history.length) {
    const empty = document.createElement('div');
    empty.className = 'empty';
    empty.textContent = 'No history yet';
    list.appendChild(empty);
    return;
  }
  for (const entry of state.history) {
    const item = document.createElement('div');
    item.className = 'history-item';

    const head = document.createElement('div');
    head.className = 'hi-head';
    const badge = document.createElement('span');
    badge.className = 'hi-badge';
    const target = entry.target && entry.target !== 'none' ? entry.target.toUpperCase() : '';
    badge.textContent = target ? `${langLabel(entry.lang)}→${target}` : langLabel(entry.lang);
    const time = document.createElement('span');
    time.textContent = fmtHistoryTime(entry.ts);
    head.appendChild(badge);
    head.appendChild(time);

    const orig = document.createElement('div');
    orig.className = 'hi-orig';
    orig.textContent = entry.text;
    orig.dir = entry.lang === 'fa' || (entry.lang !== 'en' && entry.lang !== 'tr' && isPersianText(entry.text)) ? 'rtl' : 'ltr';

    item.appendChild(head);
    item.appendChild(orig);

    if (entry.translation) {
      const tr = document.createElement('div');
      tr.className = 'hi-tr';
      tr.textContent = entry.translation;
      tr.dir = entry.target === 'fa' ? 'rtl' : 'ltr';
      item.appendChild(tr);
    }

    const actions = document.createElement('div');
    actions.className = 'hi-actions';

    const copyBtn = document.createElement('button');
    copyBtn.type = 'button';
    copyBtn.className = 'mini-btn';
    copyBtn.textContent = 'Copy';
    copyBtn.addEventListener('click', () => copyText(entry.translation || entry.text, copyBtn));

    const retransBtn = document.createElement('button');
    retransBtn.type = 'button';
    retransBtn.className = 'mini-btn';
    retransBtn.textContent = 'Re-translate';
    retransBtn.addEventListener('click', () => {
      let to = els.outLang.value;
      if (to === 'none') to = entry.target && entry.target !== 'none' ? entry.target : 'fa';
      entry.target = to;
      translateEntry(entry);
    });

    const delBtn = document.createElement('button');
    delBtn.type = 'button';
    delBtn.className = 'mini-btn';
    delBtn.textContent = '✕';
    delBtn.setAttribute('aria-label', 'Delete history item');
    delBtn.addEventListener('click', () => {
      const i = state.history.findIndex((e) => e.id === entry.id);
      if (i >= 0) state.history.splice(i, 1);
      if (state.activeEntryId === entry.id) state.activeEntryId = null;
      saveHistory();
      renderHistory();
    });

    actions.appendChild(copyBtn);
    actions.appendChild(retransBtn);
    actions.appendChild(delBtn);
    item.appendChild(actions);
    list.appendChild(item);
  }
}

let clearArmed = false;
let clearTimer = null;
function resetClearButton() {
  clearArmed = false;
  els.clearHistory.textContent = 'Clear all';
  els.clearHistory.classList.remove('confirm');
  clearTimeout(clearTimer);
}
els.clearHistory.addEventListener('click', () => {
  if (!state.history.length) return;
  if (!clearArmed) {
    clearArmed = true;
    els.clearHistory.textContent = 'Tap again';
    els.clearHistory.classList.add('confirm');
    clearTimer = setTimeout(resetClearButton, 3000);
    return;
  }
  state.history = [];
  state.activeEntryId = null;
  saveHistory();
  renderHistory();
  resetClearButton();
});

// ---------------------------------------------------------------------------
// Local models — on-device engine packs (Cache Storage)
// ---------------------------------------------------------------------------
let micPromptPack = '';
let trPromptPacks = [];
let trPromptAutoRun = false;
let trPromptBusy = false;
let trPromptError = '';
let modelRenderQueued = false;

function packStatusText(st) {
  if (st.state === 'ready') return 'Ready on device';
  if (st.state === 'downloading') return `Downloading ${Math.round((st.progress || 0) * 100)}%`;
  if (st.state === 'error') return 'Failed — tap Retry';
  return 'Not downloaded';
}

function buildModelRow(pack) {
  const st = localEngines.getStatus(pack.id);
  const row = document.createElement('div');
  row.className = 'model-row' + (st.state === 'ready' ? ' is-ready' : st.state === 'downloading' ? ' is-downloading' : st.state === 'error' ? ' is-error' : '');
  row.dataset.pack = pack.id;

  const info = document.createElement('div');
  info.className = 'model-info';
  const name = document.createElement('span');
  name.className = 'model-name';
  name.textContent = pack.label + (pack.optional ? ' · optional' : '');
  const meta = document.createElement('span');
  meta.className = 'model-meta';
  meta.textContent = `${pack.note} · ${pack.size}`;
  info.appendChild(name);
  info.appendChild(meta);
  if (st.state === 'downloading') {
    const bar = document.createElement('div');
    bar.className = 'progress model-progress';
    const track = document.createElement('div');
    track.className = 'progress-track';
    const fill = document.createElement('span');
    fill.className = 'progress-fill';
    fill.style.width = `${Math.round((st.progress || 0) * 100)}%`;
    track.appendChild(fill);
    bar.appendChild(track);
    info.appendChild(bar);
  }

  const side = document.createElement('div');
  side.className = 'model-side';
  const status = document.createElement('span');
  status.className = 'model-status is-' + st.state;
  status.textContent = packStatusText(st);
  if (st.state === 'error' && st.error) status.title = st.error;
  side.appendChild(status);

  const actions = document.createElement('div');
  actions.className = 'model-actions';
  if (st.state === 'missing' || st.state === 'error') {
    const dl = document.createElement('button');
    dl.type = 'button';
    dl.className = 'mini-btn model-btn';
    dl.dataset.action = 'download';
    dl.dataset.pack = pack.id;
    dl.textContent = st.state === 'error' ? 'Retry' : 'Download';
    actions.appendChild(dl);
  } else if (st.state === 'ready') {
    const del = document.createElement('button');
    del.type = 'button';
    del.className = 'mini-btn model-btn danger';
    del.dataset.action = 'delete';
    del.dataset.pack = pack.id;
    del.textContent = 'Delete';
    actions.appendChild(del);
  }
  side.appendChild(actions);
  row.appendChild(info);
  row.appendChild(side);
  return row;
}

function renderModelLists() {
  const ready = LOCAL_PACKS.filter((p) => localEngines.isReady(p.id)).length;
  for (const [listEl, tagEl] of [[els.mainModelList, els.mainModelsTag], [els.settingsModelList, els.settingsModelsTag]]) {
    if (!listEl) continue;
    listEl.innerHTML = '';
    for (const pack of LOCAL_PACKS) listEl.appendChild(buildModelRow(pack));
    if (tagEl) tagEl.textContent = ready ? `${ready} on device` : 'On-device';
  }
}

function scheduleModelRender() {
  if (modelRenderQueued) return;
  modelRenderQueued = true;
  const run = () => {
    modelRenderQueued = false;
    renderModelLists();
    updateMicPromptUI();
    updateTranslatePromptUI();
  };
  if (typeof requestAnimationFrame === 'function') requestAnimationFrame(run);
  else setTimeout(run, 50);
}

async function onModelListClick(ev) {
  const btn = ev.target && ev.target.closest ? ev.target.closest('button[data-action]') : null;
  if (!btn) return;
  const packId = btn.dataset.pack;
  const action = btn.dataset.action;
  if (!packId || !LOCAL_PACK_BY_ID[packId]) return;
  if (action === 'download') {
    btn.disabled = true;
    localEngines.downloadPack(packId).catch(() => { /* the row shows Failed — tap Retry */ });
  } else if (action === 'delete') {
    btn.disabled = true;
    try { await localEngines.deletePack(packId); } catch { scheduleModelRender(); }
  }
}

if (els.mainModelList) els.mainModelList.addEventListener('click', onModelListClick);
if (els.settingsModelList) els.settingsModelList.addEventListener('click', onModelListClick);

localEngines.onChange(scheduleModelRender);

// ---------------------------------------------------------------------------
// One-tap model prompts (mic / translate without the packs on the device)
// ---------------------------------------------------------------------------
function showMicPrompt(packId) {
  const pack = LOCAL_PACK_BY_ID[packId];
  if (!pack) return;
  micPromptPack = packId;
  els.micPromptText.textContent = `${pack.label} (${pack.size}) is not on this device yet. Download it once to speak with Nava's local engine — offline and without any key.`;
  updateMicPromptUI();
}

function updateMicPromptUI() {
  if (!micPromptPack) return;
  const pack = LOCAL_PACK_BY_ID[micPromptPack];
  const st = localEngines.getStatus(micPromptPack);
  if (st.state === 'ready') {
    micPromptPack = '';
    els.micPrompt.hidden = true;
    return;
  }
  els.micPrompt.hidden = false;
  if (st.state === 'downloading') {
    els.micPromptProgress.hidden = false;
    els.micPromptFill.style.width = `${Math.round((st.progress || 0) * 100)}%`;
    els.micPromptStatus.textContent = `Downloading ${pack.label} · ${Math.round((st.progress || 0) * 100)}%`;
    els.micPromptBtn.hidden = true;
  } else if (st.state === 'error') {
    els.micPromptProgress.hidden = true;
    els.micPromptBtn.hidden = false;
    els.micPromptBtn.disabled = false;
    els.micPromptBtn.textContent = 'Retry download';
  } else {
    els.micPromptProgress.hidden = true;
    els.micPromptBtn.hidden = false;
    els.micPromptBtn.disabled = false;
    els.micPromptBtn.textContent = `Download · ${pack.size}`;
  }
}

function shortPackLabel(id) {
  const pack = LOCAL_PACK_BY_ID[id];
  if (!pack) return id;
  return pack.label.replace(/^Translate · /, '');
}

function showTranslatePrompt(missingIds, autoRun = false) {
  trPromptError = '';
  trPromptPacks = missingIds.slice();
  trPromptAutoRun = !!autoRun;
  const total = trPromptPacks.reduce((n, id) => n + (LOCAL_PACK_BY_ID[id] ? LOCAL_PACK_BY_ID[id].bytes : 0), 0);
  els.trPromptText.textContent = `Local translation needs ${trPromptPacks.map(shortPackLabel).join(' + ')} (${formatModelSize(total)}). Download once to translate on-device — offline and private.`;
  updateTranslatePromptUI();
}

function hideTranslatePrompt() {
  trPromptPacks = [];
  trPromptAutoRun = false;
  trPromptError = '';
  if (els.trPrompt) els.trPrompt.hidden = true;
}

function maybePromptLocalTranslation(text, from, to) {
  const pair = resolveTranslatePair({ from, to, text });
  if (!pair || pair.src === pair.tgt) { hideTranslatePrompt(); return; }
  const missing = localEngines.missingTranslatePacks(pair.src, pair.tgt);
  if (!missing.length) { hideTranslatePrompt(); return; }
  showTranslatePrompt(missing, true);
}

function updateTranslatePromptUI() {
  if (trPromptBusy) return;
  if (!trPromptPacks.length) {
    if (els.trPrompt) els.trPrompt.hidden = true;
    return;
  }
  const missing = trPromptPacks.filter((id) => !localEngines.isReady(id));
  if (missing.length === 0) {
    const rerun = trPromptAutoRun;
    hideTranslatePrompt();
    if (rerun && els.transcript.value.trim()) translateCurrent();
    return;
  }
  els.trPrompt.hidden = false;
  els.trPromptProgress.hidden = true;
  els.trPromptBtn.hidden = false;
  els.trPromptBtn.disabled = false;
  const total = missing.reduce((n, id) => n + LOCAL_PACK_BY_ID[id].bytes, 0);
  els.trPromptBtn.textContent = `Download · ${formatModelSize(total)}`;
  if (trPromptError) setStatus(els.trPromptStatus, trPromptError, 'err');
}

async function onTrPromptClick() {
  if (trPromptBusy) return;
  const needed = trPromptPacks.filter((id) => !localEngines.isReady(id));
  if (!needed.length) return;
  trPromptBusy = true;
  trPromptError = '';
  const totalBytes = needed.reduce((n, id) => n + LOCAL_PACK_BY_ID[id].bytes, 0);
  let doneBytes = 0;
  els.trPromptBtn.hidden = true;
  els.trPromptProgress.hidden = false;
  els.trPromptFill.style.width = '0%';
  els.trPromptStatus.className = 'status-text';
  els.trPromptStatus.textContent = 'Starting download…';
  try {
    for (const id of needed) {
      const pack = LOCAL_PACK_BY_ID[id];
      await localEngines.downloadPack(id, {
        onProgress: (p) => {
          const overall = totalBytes ? Math.min(0.999, (doneBytes + p * pack.bytes) / totalBytes) : 0;
          els.trPromptFill.style.width = `${Math.round(overall * 100)}%`;
          els.trPromptStatus.textContent = `Downloading ${pack.label} · ${Math.round(overall * 100)}%`;
        }
      });
      doneBytes += pack.bytes;
    }
    els.trPromptFill.style.width = '100%';
  } catch (e) {
    trPromptError = `Download failed: ${e && e.message ? e.message : e}`;
  } finally {
    trPromptBusy = false;
    updateTranslatePromptUI();
    scheduleModelRender();
  }
}

els.micPromptBtn.addEventListener('click', () => {
  if (!micPromptPack) return;
  if (localEngines.isReady(micPromptPack)) { els.micPrompt.hidden = true; micPromptPack = ''; return; }
  const block = micPromptPack;
  els.micPromptBtn.disabled = true;
  localEngines.downloadPack(block).catch(() => { /* row shows Failed — tap Retry */ });
});
if (els.trPromptBtn) els.trPromptBtn.addEventListener('click', onTrPromptClick);

// ---------------------------------------------------------------------------
// Translation panel
// ---------------------------------------------------------------------------
function clearTranslationPanel() {
  els.translation.textContent = 'Translation appears here';
  els.translation.classList.add('is-empty');
  els.translation.classList.remove('rtl');
  els.translation.dir = 'ltr';
  els.trProvider.hidden = true;
  els.trProvider.textContent = '';
  setStatus(els.transStatus, '');
}

function setTranslationPanel(text, provider, target, note = '', kind = '') {
  const hasText = !!(text && String(text).trim());
  els.translation.textContent = hasText ? text : 'Translation appears here';
  els.translation.classList.toggle('is-empty', !hasText);
  setDir(els.translation, target === 'fa' || (target === 'auto' && isPersianText(text)));
  if (provider) {
    els.trProvider.hidden = false;
    els.trProvider.textContent = provider === 'same-language' ? 'same language' : `via ${provider}`;
  } else {
    els.trProvider.hidden = true;
  }
  setStatus(els.transStatus, note, kind);
}

async function translateEntry(entry, { panel = false } = {}) {
  if (!entry || !entry.text || !entry.text.trim()) return;
  const to = entry.target && entry.target !== 'none' ? entry.target : null;
  if (!to) {
    if (panel) {
      clearTranslationPanel();
      setStatus(els.transStatus, 'Pick a target language to translate', 'warn');
    }
    return;
  }
  entry.translation = entry.translation || '';
  const from = entry.lang && entry.lang !== 'auto' ? entry.lang : 'auto';
  if (panel) {
    maybePromptLocalTranslation(entry.text, from, to);
    els.translation.classList.add('is-empty');
    els.translation.textContent = 'Translating…';
    els.trProvider.hidden = true;
    setStatus(els.transStatus, 'Translating…');
  }
  const token = ++state.translateToken;
  try {
    const res = await chain.translate(entry.text, { from, to });
    entry.translation = res.text;
    entry.provider = res.provider;
    saveHistory();
    renderHistory();
    if (panel && token === state.translateToken && state.activeEntryId === entry.id) {
      const note = res.provider === 'same-language'
        ? 'Same language — no translation needed'
        : `Translated ✓ — ${from === 'auto' ? 'auto' : from} → ${to} · via ${res.provider}`;
      setTranslationPanel(res.text, res.provider, to, note, 'ok');
    }
  } catch (e) {
    if (panel && token === state.translateToken && state.activeEntryId === entry.id) {
      els.translation.classList.add('is-empty');
      els.translation.textContent = 'Translation unavailable';
      els.translation.dir = 'ltr';
      els.translation.classList.remove('rtl');
      els.trProvider.hidden = true;
      setStatus(els.transStatus, 'Translation failed — check your connection or add a Gemini key in Settings.', 'err');
    }
  }
}

function translateCurrent() {
  const text = els.transcript.value.trim();
  if (!text) {
    setStatus(els.transStatus, 'Nothing to translate yet', 'warn');
    return;
  }
  const target = els.outLang.value;
  if (target === 'none') {
    setStatus(els.transStatus, 'Pick a target language first', 'warn');
    return;
  }
  let entry = state.history.find((e) => e.id === state.activeEntryId) || null;
  if (!entry || entry.text !== text) {
    entry = {
      id: uid(),
      ts: Date.now(),
      lang: els.inLang.value,
      target,
      text,
      translation: '',
      provider: ''
    };
    state.history.unshift(entry);
    if (state.history.length > 100) state.history.length = 100;
    state.activeEntryId = entry.id;
    saveHistory();
    renderHistory();
  } else {
    entry.target = target;
  }
  translateEntry(entry, { panel: true });
}

function commitTranscript(text, langCode) {
  const clean = String(text || '').trim();
  if (!clean) return;
  els.transcript.value = clean;
  autoGrow(els.transcript);
  const target = els.outLang.value;
  const entry = {
    id: uid(),
    ts: Date.now(),
    lang: langCode || els.inLang.value,
    target,
    text: clean,
    translation: '',
    provider: ''
  };
  state.history.unshift(entry);
  if (state.history.length > 100) state.history.length = 100;
  state.activeEntryId = entry.id;
  saveHistory();
  renderHistory();
  if (target !== 'none') {
    translateEntry(entry, { panel: true });
  } else {
    clearTranslationPanel();
    setStatus(els.transStatus, 'Pick a target language to translate', 'warn');
  }
}

els.translateBtn.addEventListener('click', translateCurrent);

els.copyTranscript.addEventListener('click', () => {
  const ok = copyText(els.transcript.value, els.copyTranscript);
  if (!ok) setStatus(els.transStatus, 'Nothing to copy', 'warn');
});

els.copyTranslation.addEventListener('click', () => {
  if (els.translation.classList.contains('is-empty')) {
    setStatus(els.transStatus, 'Nothing to copy yet', 'warn');
    return;
  }
  copyText(els.translation.textContent, els.copyTranslation);
});

els.transcript.addEventListener('input', () => autoGrow(els.transcript));

// ---------------------------------------------------------------------------
// Speech recognition (Web Speech API) + Gemini audio fallback
// ---------------------------------------------------------------------------
const SR = window.SpeechRecognition || window.webkitSpeechRecognition || null;
const SR_LANG = { fa: 'fa-IR', en: 'en-US', tr: 'tr-TR' };
const IS_IOS = detectIOS(navigator);

// iPhone Safari re-prompts for the microphone on every programmatic start() and ends a
// dictation session after a short pause, so on iOS each tap is one clean explicit session.
const IOS_PERMISSION_HINT = 'Microphone is blocked. In Safari tap the aA / ••• menu on this page → Website Settings → Microphone → Allow. Voice typing also needs Dictation on: Settings → General → Keyboard → Enable Dictation. Then tap the mic again.';
const PERMISSION_HINT = 'Microphone permission was denied. Allow microphone access for this site, then tap the mic again — or type below.';
const IOS_NO_TEXT_HINT = 'Nothing was heard. Check that Dictation is on in Settings → General → Keyboard and that Microphone is allowed for this site, then tap the mic and speak after “Listening…” appears.';
const IOS_GEMINI_HINT = 'Safari voice typing stops after a short pause. Add a free Gemini key in Settings → Gemini API key and Nava records your voice instead — more reliable for long Persian speech.';
const IOS_CONTINUE_HINT = 'Tap the mic again to keep speaking.';

let listening = false;
let listenMode = null; // 'speech' | 'gemini'
let recognizer = null;
let currentSrLang = 'en-US';
let listenStartedAt = 0;
let listenTimer = null;
let restartTimer = null;
let restartWindowStart = 0;
let restartCount = 0;
let baseText = '';
let finalText = '';
let interimText = '';
let transcribing = false;
let mediaRecorder = null;
let mediaStream = null;
let mediaChunks = [];
let recordMime = '';
let speechSessionError = '';

function deviceSpeechLang(code) {
  if (SR_LANG[code]) return SR_LANG[code];
  const nav = (navigator.language || 'en-US').toLowerCase();
  if (nav.startsWith('fa')) return 'fa-IR';
  if (nav.startsWith('tr')) return 'tr-TR';
  return 'en-US';
}

function showMicHint(text) {
  els.micHint.hidden = !text;
  els.micHint.textContent = text || '';
}

function micPermissionHint() {
  return IS_IOS ? IOS_PERMISSION_HINT : PERMISSION_HINT;
}

function currentSpeechEngine() {
  return chooseSpeechEngine({
    isIOS: IS_IOS,
    hasSR: !!SR,
    hasGeminiKey: !!state.settings.geminiKey,
    hasLocal: true,
    preference: state.prefs.speechEngine
  });
}

function updateMicEngineUI() {
  if (!els.micEngine) return;
  // Nava Local is always the default; the switch only appears when a Gemini key is saved.
  const hasKey = !!state.settings.geminiKey;
  els.micEngine.hidden = !hasKey;
  if (!hasKey) return;
  const engine = currentSpeechEngine();
  els.micEngine.textContent = engine === 'gemini'
    ? 'Engine: Gemini · switch to Nava Local'
    : 'Engine: Nava Local · switch to Gemini';
  els.micEngine.classList.toggle('is-gemini', engine === 'gemini');
}

function updateMicHintForCapabilities() {
  updateMicEngineUI();
  if (listening || transcribing) return;
  // Keep the idle screen clean; hints appear only after the user actually tries.
  showMicHint('');
}

function setListeningUI(on) {
  els.micCard.classList.toggle('is-listening', on);
  els.micBtn.setAttribute('aria-pressed', on ? 'true' : 'false');
  els.micBtn.setAttribute('aria-label', on ? 'Stop listening' : 'Start listening');
}

function setBusyUI(on) {
  els.micCard.classList.toggle('is-busy', on);
}

function joinParts(...parts) {
  return parts.map((p) => String(p || '').trim()).filter(Boolean).join(' ');
}

function renderLiveTranscript() {
  els.transcript.value = joinParts(baseText, finalText, interimText);
  autoGrow(els.transcript);
}

function makeRecognizer(lang) {
  const r = new SR();
  r.lang = lang;
  // iOS Safari ignores continuous mode and re-prompts for the mic on every automatic
  // start(); there, one clean explicit session per tap is all we ever run.
  r.continuous = !IS_IOS;
  r.interimResults = true;
  r.maxAlternatives = 1;

  r.onresult = (event) => {
    if (!listening || recognizer !== r) return;
    if (!IS_IOS) restartCount = 0;
    let interim = '';
    for (let i = event.resultIndex; i < event.results.length; i++) {
      const result = event.results[i];
      const piece = result && result[0] ? result[0].transcript : '';
      if (result && result.isFinal) {
        if (piece && piece.trim()) finalText = joinParts(finalText, piece);
      } else if (piece) {
        interim = joinParts(interim, piece);
      }
    }
    interimText = interim;
    renderLiveTranscript();
  };

  r.onerror = (event) => {
    const err = (event && event.error) || '';
    if (!listening || recognizer !== r) return;
    speechSessionError = err;
    // Silence and aborts just end the session; onend decides whether a restart is allowed.
    if (err === 'no-speech' || err === 'aborted') return;
    const kind = classifySpeechError(err);
    stopListening({ discard: true });
    if (kind === 'permission') {
      showMicHint(micPermissionHint());
    } else if (kind === 'network') {
      showMicHint('Speech recognition is unreachable right now. Check your connection or type below.');
    } else {
      showMicHint(`Speech recognition stopped (${err}). Type or paste text below instead.`);
    }
  };

  r.onend = () => {
    if (recognizer !== r) return;
    if (!listening || listenMode !== 'speech') return;
    const err = speechSessionError;
    speechSessionError = '';
    recognizer = null; // the session has already ended — nothing left to abort
    if (!shouldAutoRestartSpeech({ isIOS: IS_IOS, listening, mode: 'speech', error: err })) {
      if (IS_IOS) {
        // One explicit session per tap on iPhone: commit what was heard and stop.
        const hadText = !!(finalText.trim() || interimText.trim());
        stopListening({ note: hadText ? 'Tap to speak again' : 'Tap to speak' });
        if (!hadText) showMicHint(IOS_NO_TEXT_HINT);
        else if (!state.settings.geminiKey) showMicHint(IOS_GEMINI_HINT);
        else showMicHint(IOS_CONTINUE_HINT);
        return;
      }
      // Permission errors were already reported in onerror; anything else ends cleanly.
      stopListening({ note: 'Tap to speak' });
      return;
    }
    restartRecognition();
  };

  return r;
}

function restartRecognition() {
  if (!listening || listenMode !== 'speech' || IS_IOS) return;
  if (Date.now() - listenStartedAt >= MAX_RECORD_MS) {
    stopListening({ note: 'Stopped at 10:00' });
    return;
  }
  const now = Date.now();
  if (now - restartWindowStart > 4000) {
    restartWindowStart = now;
    restartCount = 0;
  }
  restartCount++;
  if (restartCount > 10) {
    stopListening({ note: 'Tap to speak' });
    showMicHint('Speech recognition kept stopping. Tap the mic to try again, or type below.');
    return;
  }
  clearTimeout(restartTimer);
  restartTimer = setTimeout(() => {
    if (!listening || listenMode !== 'speech' || IS_IOS) return;
    try {
      recognizer = makeRecognizer(currentSrLang);
      recognizer.start();
    } catch (e) {
      stopListening({ note: 'Tap to speak' });
      showMicHint('Speech recognition could not restart. Tap the mic to try again.');
    }
  }, 200);
}

function startSpeech() {
  const mode = els.inLang.value;
  currentSrLang = deviceSpeechLang(mode);
  baseText = els.transcript.value.trim();
  finalText = '';
  interimText = '';
  speechSessionError = '';
  listenStartedAt = Date.now();
  restartWindowStart = listenStartedAt;
  restartCount = 0;
  showMicHint('');
  listening = true;
  listenMode = 'speech';
  setListeningUI(true);
  els.micStatus.textContent = 'Listening… 0:00';
  listenTimer = setInterval(tick, 250);
  try {
    recognizer = makeRecognizer(currentSrLang);
    recognizer.start();
  } catch (e) {
    stopListening({ discard: true });
    showMicHint('Speech recognition could not start. Tap the mic to try again.');
  }
}

function tick() {
  if (!listening) return;
  const elapsed = Date.now() - listenStartedAt;
  if (elapsed >= MAX_RECORD_MS) {
    if (listenMode === 'local') stopLocalRecording();
    else stopListening({ note: 'Stopped at 10:00' });
    return;
  }
  if (listenMode === 'local') {
    const label = localRec && !localRec.ready ? 'Loading model' : 'Listening';
    els.micStatus.textContent = `${label}… ${formatElapsed(elapsed / 1000)}`;
    return;
  }
  els.micStatus.textContent = `Listening… ${formatElapsed(elapsed / 1000)}`;
}

function stopListening({ discard = false, note = '' } = {}) {
  if (!listening) return;
  const mode = listenMode;
  listening = false;
  listenMode = null;
  clearInterval(listenTimer);
  listenTimer = null;
  clearTimeout(restartTimer);
  restartTimer = null;
  setListeningUI(false);

  if (mode === 'speech') {
    const r = recognizer;
    recognizer = null;
    try { if (r) r.abort(); } catch { /* ignore */ }
    if (discard) {
      els.transcript.value = baseText;
      autoGrow(els.transcript);
      els.micStatus.textContent = note || 'Tap to speak';
      return;
    }
    const captured = joinParts(finalText, interimText);
    if (captured) {
      commitTranscript(joinParts(baseText, captured), els.inLang.value);
    } else {
      els.transcript.value = baseText;
    }
    els.micStatus.textContent = note || 'Tap to speak';
    return;
  }

  if (mode === 'gemini') {
    if (discard) {
      if (mediaRecorder && mediaRecorder.state !== 'inactive') {
        mediaRecorder.onstop = () => stopMediaStream();
        try { mediaRecorder.stop(); } catch { /* ignore */ }
      } else {
        stopMediaStream();
      }
      mediaChunks = [];
      els.micStatus.textContent = note || 'Tap to speak';
      return;
    }
    els.micStatus.textContent = 'Transcribing…';
    try {
      if (mediaRecorder && mediaRecorder.state !== 'inactive') mediaRecorder.stop();
      else finalizeGeminiRecording();
    } catch (e) {
      stopMediaStream();
      els.micStatus.textContent = 'Tap to speak';
    }
  }
}

function stopMediaStream() {
  if (mediaStream) {
    try { mediaStream.getTracks().forEach((t) => t.stop()); } catch { /* ignore */ }
  }
  mediaStream = null;
}

async function startGeminiRecording() {
  if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia || typeof MediaRecorder === 'undefined') {
    showMicHint('Audio recording is not available in this browser. Type or paste text below.');
    return;
  }
  let stream;
  try {
    stream = await navigator.mediaDevices.getUserMedia({ audio: true });
  } catch (e) {
    const name = e && e.name;
    if (name === 'NotAllowedError' || name === 'SecurityError') showMicHint(micPermissionHint());
    else if (name === 'NotFoundError') showMicHint('No microphone was found on this device. Type or paste text below.');
    else showMicHint('Could not open the microphone. Type or paste text below.');
    return;
  }
  const candidates = ['audio/mp4', 'audio/webm;codecs=opus', 'audio/webm', 'audio/ogg;codecs=opus'];
  let chosen = '';
  for (const m of candidates) {
    if (typeof MediaRecorder.isTypeSupported === 'function' && MediaRecorder.isTypeSupported(m)) { chosen = m; break; }
  }
  try {
    mediaRecorder = chosen ? new MediaRecorder(stream, { mimeType: chosen }) : new MediaRecorder(stream);
  } catch (e) {
    try { stream.getTracks().forEach((t) => t.stop()); } catch { /* ignore */ }
    showMicHint('Could not start recording in this browser. Type or paste text below.');
    return;
  }
  mediaStream = stream;
  recordMime = mediaRecorder.mimeType || chosen || 'audio/webm';
  mediaChunks = [];
  baseText = els.transcript.value.trim();
  finalText = '';
  interimText = '';
  listenStartedAt = Date.now();
  showMicHint('');
  mediaRecorder.ondataavailable = (ev) => {
    if (ev.data && ev.data.size) mediaChunks.push(ev.data);
  };
  mediaRecorder.onstop = () => {
    stopMediaStream();
    finalizeGeminiRecording();
  };
  mediaRecorder.onerror = () => {
    stopMediaStream();
    listening = false;
    listenMode = null;
    clearInterval(listenTimer);
    listenTimer = null;
    setListeningUI(false);
    els.micStatus.textContent = 'Tap to speak';
    showMicHint('Recording stopped unexpectedly. Tap the mic to try again.');
  };
  listening = true;
  listenMode = 'gemini';
  setListeningUI(true);
  els.micStatus.textContent = 'Listening… 0:00';
  listenTimer = setInterval(tick, 250);
  mediaRecorder.start(1000);
}

function blobToBase64(blob) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const s = String(reader.result || '');
      const comma = s.indexOf(',');
      resolve(comma >= 0 ? s.slice(comma + 1) : s);
    };
    reader.onerror = () => reject(new Error('could not read audio'));
    reader.readAsDataURL(blob);
  });
}

async function finalizeGeminiRecording() {
  if (!mediaChunks.length) {
    els.micStatus.textContent = 'Tap to speak';
    return;
  }
  const blob = new Blob(mediaChunks, { type: recordMime || 'audio/webm' });
  mediaChunks = [];
  if (blob.size > 18 * 1024 * 1024) {
    els.micStatus.textContent = 'Tap to speak';
    showMicHint('This recording is too large for Gemini transcription. Try a shorter clip.');
    return;
  }
  transcribing = true;
  setBusyUI(true);
  els.micStatus.textContent = 'Transcribing…';
  try {
    const b64 = await blobToBase64(blob);
    const hintLang = normalizeLang(els.inLang.value) || '';
    const out = await transcribeWithGemini(fetch.bind(window), state.settings.geminiKey, b64, recordMime || 'audio/webm', { hintLang });
    transcribing = false;
    setBusyUI(false);
    els.micStatus.textContent = 'Tap to speak';
    if (out) commitTranscript(joinParts(baseText, out), els.inLang.value);
  } catch (e) {
    transcribing = false;
    setBusyUI(false);
    els.micStatus.textContent = 'Tap to speak';
    showMicHint(`Gemini transcription failed: ${e && e.message ? e.message : e}. Tap the mic to try again or type below.`);
  }
}

// ---------------------------------------------------------------------------
// Local speech recognition — tinyasr in WebAssembly (getUserMedia → 16 kHz PCM)
// ---------------------------------------------------------------------------
let localRec = null;

function captureStop(rec) {
  if (!rec) return;
  try { if (rec.processor) { rec.processor.onaudioprocess = null; rec.processor.disconnect(); } } catch { /* ignore */ }
  try { if (rec.source) rec.source.disconnect(); } catch { /* ignore */ }
  try { if (rec.ctx && rec.ctx.state !== 'closed') rec.ctx.close(); } catch { /* ignore */ }
  try { if (rec.stream) rec.stream.getTracks().forEach((t) => t.stop()); } catch { /* ignore */ }
}

function resetLocalUI() {
  localRec = null;
  transcribing = false;
  setBusyUI(false);
  els.micStatus.textContent = 'Tap to speak';
}

function sendLocalChunk(rec, pcm) {
  if (!pcm || !pcm.length) return;
  localEngines.client.call('asr', 'asr.recordPush', { pcm }, [pcm.buffer])
    .catch((e) => { rec.pushError = e; });
}

function appendLocalPcm(rec, samples) {
  let off = 0;
  while (off < samples.length) {
    const take = Math.min(rec.staging.length - rec.stagingLen, samples.length - off);
    rec.staging.set(samples.subarray(off, off + take), rec.stagingLen);
    rec.stagingLen += take;
    off += take;
    if (rec.stagingLen >= rec.staging.length) {
      const full = rec.staging;
      rec.staging = new Float32Array(16000);
      rec.stagingLen = 0;
      sendLocalChunk(rec, full);
    }
  }
}

async function startLocalRecording() {
  const lang = resolveSpeechLang(els.inLang.value, navigator.language || 'en-US');
  const packId = speechPackForLang(lang);
  if (!localEngines.isReady(packId)) {
    showMicPrompt(packId);
    return;
  }
  micPromptPack = '';
  els.micPrompt.hidden = true;
  showMicHint('');
  if (!navigator.mediaDevices || typeof navigator.mediaDevices.getUserMedia !== 'function') {
    showMicHint('This browser cannot record the microphone. Type or paste text below.');
    return;
  }
  const AudioCtx = window.AudioContext || window.webkitAudioContext;
  if (!AudioCtx) {
    showMicHint('Audio recording is not available in this browser. Type or paste text below.');
    return;
  }
  // iOS Safari: create and resume the AudioContext synchronously inside the tap gesture.
  // Use the device's own rate (44.1/48 kHz on phones); StreamResampler converts it to 16 kHz.
  let ctx;
  try {
    ctx = new AudioCtx();
    if (ctx.state === 'suspended') ctx.resume().catch(() => {});
  } catch (e) {
    showMicHint('Could not start audio on this device. Type or paste text below.');
    return;
  }
  let stream;
  try {
    stream = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true, channelCount: 1 } });
  } catch (e) {
    try { ctx.close(); } catch { /* ignore */ }
    const name = e && e.name;
    if (name === 'NotAllowedError' || name === 'SecurityError') showMicHint(micPermissionHint());
    else if (name === 'NotFoundError') showMicHint('No microphone was found on this device. Type or paste text below.');
    else showMicHint('Could not open the microphone. Type or paste text below.');
    return;
  }
  if (ctx.state === 'suspended') {
    try { await ctx.resume(); } catch { /* ignore */ }
  }
  const rec = {
    stream, ctx, lang, packId,
    resampler: new StreamResampler(ctx.sampleRate || 48000, 16000),
    processor: null, source: null,
    queue: [],
    staging: new Float32Array(16000), stagingLen: 0,
    ready: false, finished: false, discard: false, samples: 0,
    pushError: null, startError: null, startPromise: null
  };
  localRec = rec;
  baseText = els.transcript.value.trim();
  finalText = '';
  interimText = '';
  try {
    rec.source = ctx.createMediaStreamSource(stream);
    // 4096-frame ScriptProcessor works on iOS Safari; it is pulled because it reaches the destination.
    rec.processor = ctx.createScriptProcessor(4096, 1, 1);
    rec.processor.onaudioprocess = (ev) => {
      if (localRec !== rec || rec.finished) return;
      const input = ev.inputBuffer.getChannelData(0);
      const out = rec.resampler.feed(input);
      if (!out.length) return;
      rec.samples += out.length;
      if (!rec.ready) { rec.queue.push(out.slice()); return; }
      appendLocalPcm(rec, out);
    };
    rec.source.connect(rec.processor);
    rec.processor.connect(ctx.destination); // pulled by the audio graph; output stays silent (zeros)
  } catch (e) {
    captureStop(rec);
    localRec = null;
    showMicHint('Could not start recording on this device. Type or paste text below.');
    return;
  }

  listening = true;
  listenMode = 'local';
  listenStartedAt = Date.now();
  restartWindowStart = listenStartedAt;
  restartCount = 0;
  setListeningUI(true);
  els.micStatus.textContent = 'Loading model… 0:00';
  listenTimer = setInterval(tick, 250);

  rec.startPromise = (async () => {
    try {
      const ok = await localEngines.ensureSpeech(packId);
      if (!ok) throw new Error('the speech model is not on this device');
      await localEngines.client.call('asr', 'asr.recordStart', { lang, beam: 0 });
      rec.ready = true;
      if (rec.finished) return; // stopLocalRecording() is waiting for this promise
      for (const chunk of rec.queue) appendLocalPcm(rec, chunk);
      rec.queue = [];
      if (localRec === rec) els.micStatus.textContent = `Listening… ${formatElapsed((Date.now() - listenStartedAt) / 1000)}`;
    } catch (e) {
      rec.startError = e;
      if (localRec === rec && !rec.finished) {
        rec.finished = true;
        listening = false;
        listenMode = null;
        clearInterval(listenTimer);
        listenTimer = null;
        setListeningUI(false);
        captureStop(rec);
        resetLocalUI();
        showMicHint(`Could not load the speech model: ${e && e.message ? e.message : e}. Tap the mic to try again.`);
      }
    }
  })();
}

async function finalizeLocalRecording(rec) {
  try {
    await rec.startPromise;
    if (!rec.ready) {
      resetLocalUI();
      const why = rec.startError && rec.startError.message ? rec.startError.message : rec.startError;
      showMicHint(`Could not load the speech model: ${why}. Tap the mic to try again.`);
      return;
    }
    if (rec.discard) {
      rec.queue = [];
      try { await localEngines.client.call('asr', 'asr.recordAbort'); } catch { /* ignore */ }
      resetLocalUI();
      return;
    }
    for (const chunk of rec.queue) sendLocalChunk(rec, chunk);
    rec.queue = [];
    if (rec.stagingLen > 0) {
      const last = rec.staging.slice(0, rec.stagingLen);
      rec.stagingLen = 0;
      sendLocalChunk(rec, last);
    }
    if (!rec.samples) {
      resetLocalUI();
      showMicHint('Nothing was recorded. Check the microphone and tap again.');
      return;
    }
    const res = await localEngines.client.call('asr', 'asr.recordFinish');
    const text = res && typeof res.text === 'string' ? res.text.trim() : '';
    resetLocalUI();
    if (!text) {
      showMicHint('Nothing was heard — try speaking a little louder, closer to the microphone.');
      return;
    }
    commitTranscript(joinParts(baseText, text), rec.lang);
  } catch (e) {
    resetLocalUI();
    showMicHint(`Local transcription failed: ${e && e.message ? e.message : e}. Tap the mic to try again.`);
  }
}

function stopLocalRecording({ discard = false } = {}) {
  const rec = localRec;
  if (!rec || rec.finished) return;
  rec.finished = true;
  rec.discard = discard;
  listening = false;
  listenMode = null;
  clearInterval(listenTimer);
  listenTimer = null;
  setListeningUI(false);
  captureStop(rec);
  transcribing = true;
  setBusyUI(true);
  els.micStatus.textContent = 'Transcribing…';
  finalizeLocalRecording(rec);
}

async function onMicClick() {
  if (listening) {
    if (listenMode === 'local') stopLocalRecording();
    else stopListening();
    return;
  }
  if (transcribing) return;
  const engine = currentSpeechEngine();
  if (engine === 'local') {
    await startLocalRecording();
    return;
  }
  if (engine === 'gemini') {
    await startGeminiRecording();
    return;
  }
  if (engine === 'speech') {
    startSpeech();
    return;
  }
  showMicHint("Speech recognition isn't available in this browser. Type or paste text below — or add a Gemini key in Settings for audio transcription.");
}

els.micBtn.addEventListener('click', onMicClick);

if (els.micEngine) {
  els.micEngine.addEventListener('click', () => {
    if (listening || transcribing) return;
    const current = currentSpeechEngine();
    state.prefs.speechEngine = current === 'gemini' ? 'local' : 'gemini';
    savePrefs();
    updateMicEngineUI();
    showMicHint('');
  });
}

// ---------------------------------------------------------------------------
// Subtitles tab — YouTube
// ---------------------------------------------------------------------------
let ytOpToken = 0;
let ytCues = [];
let ytTrLang = 'fa';
let ytVideoId = '';
let ytPlayer = null;
let ytWatchTimer = null;
let ytCaptionIdx = -2;
let ytApiPromise = null;
let ytTranscriptEls = [];
let ytTranscriptActive = -1;
let ytPlayerReady = false;
let ytEmbedError = false;

function updateProxyBadge() {
  const active = state.settings.proxyUrl;
  const ready = !!active;
  const custom = ready && !isDefaultProxyUrl(active);
  els.proxyBadge.textContent = ready ? (custom ? 'Custom proxy' : 'Ready') : 'No proxy';
  els.proxyBadge.title = custom
    ? 'YouTube proxy: your custom URL — tap to change in Settings'
    : 'YouTube proxy: built-in — tap to change in Settings';
  els.proxyBadge.classList.toggle('is-ok', ready && !custom);
  els.proxyBadge.classList.toggle('is-amber', ready && custom);
  els.proxyBadge.classList.toggle('is-muted', !ready);
  els.ytHint.hidden = false;
  els.ytHint.textContent = custom
    ? 'YouTube is ready — using your custom proxy.'
    : (ready ? 'YouTube works out of the box — the built-in proxy is ready.'
      : 'YouTube needs a proxy — open Settings to reset it to the built-in default.');
  if (els.proxyTag) {
    els.proxyTag.textContent = custom ? 'Custom' : 'Built-in';
    els.proxyTag.classList.toggle('is-ok', !custom);
    els.proxyTag.classList.toggle('is-amber', custom);
  }
}

els.proxyBadge.addEventListener('click', () => {
  switchTab('settings');
  setTimeout(() => els.proxyUrl.focus(), 60);
});

function setYtMessage(text, kind = '') {
  els.ytMessage.hidden = !text;
  els.ytMessage.textContent = text || '';
  els.ytMessage.className = 'status-line' + (kind ? ' ' + kind : '');
}

function setYtProgress(show, pct = 0, text = '') {
  els.ytProgress.hidden = !show;
  if (show) {
    els.ytProgressFill.style.width = `${Math.max(0, Math.min(100, pct))}%`;
    if (text != null) els.ytProgressText.textContent = text;
  }
}

async function proxyRequest(target, options = {}) {
  const proxy = state.settings.proxyUrl;
  if (!proxy) {
    const err = new Error('NO_PROXY');
    err.code = 'NO_PROXY';
    throw err;
  }
  const url = applyProxy(proxy, target);
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), 25000);
  try {
    const res = await fetch(url, {
      method: options.method || 'GET',
      headers: options.headers,
      body: options.body,
      signal: ctrl.signal,
      credentials: 'omit',
      cache: 'no-store'
    });
    return { status: res.status, ok: res.ok, text: await res.text() };
  } finally {
    clearTimeout(timer);
  }
}

async function proxyFetchText(target) {
  const res = await proxyRequest(target);
  if (!res.ok) {
    const err = new Error(`Proxy returned HTTP ${res.status}`);
    err.status = res.status;
    throw err;
  }
  return res.text;
}

function renderYtResults(results) {
  els.ytResults.innerHTML = '';
  for (const item of results) {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'yt-item';
    if (item.thumbnail) {
      const img = document.createElement('img');
      img.className = 'yt-thumb';
      img.src = item.thumbnail;
      img.alt = '';
      img.loading = 'lazy';
      img.referrerPolicy = 'no-referrer';
      img.addEventListener('error', () => { img.style.visibility = 'hidden'; });
      btn.appendChild(img);
    }
    const info = document.createElement('span');
    info.className = 'yt-info';
    const title = document.createElement('span');
    title.className = 'yt-title';
    title.textContent = item.title;
    const sub = document.createElement('span');
    sub.className = 'yt-sub';
    sub.textContent = [item.channel, item.duration, item.views].filter(Boolean).join(' · ');
    info.appendChild(title);
    info.appendChild(sub);
    btn.appendChild(info);
    btn.addEventListener('click', () => {
      els.ytInput.value = `https://www.youtube.com/watch?v=${item.videoId}`;
      els.ytResults.hidden = true;
      startYtVideo(item.videoId);
    });
    els.ytResults.appendChild(btn);
  }
  els.ytResults.hidden = results.length === 0;
}

async function onYtGo() {
  const raw = els.ytInput.value.trim();
  const cls = classifyYouTubeInput(raw);
  if (cls.type === 'empty') return;
  setYtMessage('');
  els.ytResults.hidden = true;
  setYtProgress(false);

  if (!state.settings.proxyUrl) {
    setYtMessage('The YouTube proxy is not set — open Settings and tap Reset to default.', 'warn');
    return;
  }
  if (cls.type === 'invalid-url') {
    setYtMessage('That link is not a YouTube video. Paste a YouTube link or type a search query.', 'warn');
    return;
  }
  if (cls.type === 'search') {
    await runYtSearch(cls.query);
    return;
  }
  await startYtVideo(cls.videoId);
}

async function runYtSearch(query) {
  const token = ++ytOpToken;
  setYtMessage('');
  setYtProgress(true, 30, 'Searching YouTube…');
  try {
    const html = await proxyFetchText(buildSearchUrl(query));
    if (token !== ytOpToken) return;
    const results = parseYouTubeSearchResults(html);
    setYtProgress(false);
    if (!results.length) {
      setYtMessage('No results found for that search.', 'warn');
      return;
    }
    renderYtResults(results);
  } catch (e) {
    if (token !== ytOpToken) return;
    setYtProgress(false);
    handleYtError(e);
  }
}

function handleYtError(e) {
  if (e && e.code === 'NO_PROXY') {
    setYtMessage('The YouTube proxy is not set — open Settings and tap Reset to default.', 'warn');
  } else if (e && e.name === 'AbortError') {
    setYtMessage('The request timed out — check the proxy URL in Settings and try again.', 'err');
  } else if (e && e.code && ['NO_CAPTIONS', 'NOT_PLAYABLE', 'CAPTIONS_EMPTY', 'PROXY_UPDATE_REQUIRED', 'PLAYER_FAILED'].includes(e.code)) {
    setYtMessage(e.message, 'err');
  } else {
    setYtMessage(`YouTube request failed: ${e && e.message ? e.message : e}. Check the proxy URL in Settings.`, 'err');
  }
}

function destroyYtPlayer() {
  clearInterval(ytWatchTimer);
  ytWatchTimer = null;
  ytPlayer = null;
  ytPlayerReady = false;
  ytEmbedError = false;
  ytCaptionIdx = -2;
  ytTranscriptEls = [];
  ytTranscriptActive = -1;
  els.ytCaption.hidden = true;
  els.ytCaption.textContent = '';
  els.ytEmbedNotice.hidden = true;
  els.ytEmbedNotice.textContent = '';
  els.ytOpen.classList.remove('is-emphasis');
  els.ytPlayer.innerHTML = '';
}

async function startYtVideo(videoId) {
  const token = ++ytOpToken;
  setYtMessage('');
  els.ytResults.hidden = true;
  els.ytPlayerWrap.hidden = true;
  els.ytCopy.disabled = true;
  els.ytDownload.disabled = true;
  destroyYtPlayer();
  ytCues = [];
  ytVideoId = videoId;
  setYtProgress(true, 8, 'Fetching captions…');
  try {
    const target = els.subTarget.value;
    const found = await fetchYoutubeCaptions(videoId, {
      target,
      get: (url) => proxyRequest(url),
      post: (url, body) => proxyRequest(url, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(body)
      })
    });
    if (token !== ytOpToken) return;
    const title = found.title || videoId;
    const cues = found.cues;
    if (!cues.length) throw new Error('no readable captions found');

    let providers = [];
    let failures = 0;
    const alreadyTarget = found.alreadyTarget;
    if (alreadyTarget) {
      for (const cue of cues) cue.translation = null;
    } else {
      const lines = cues.map((c) => cleanCueText(c.text));
      const from = normalizeLang(found.track.lang) || 'auto';
      setYtProgress(true, 12, `Translating 0% (0 / ${lines.length} lines)…`);
      const res = await translateLines(chain, lines, {
        from,
        to: target,
        onProgress: (p) => {
          if (token !== ytOpToken) return;
          const pct = p.total ? Math.round((p.done / p.total) * 100) : 0;
          setYtProgress(true, 12 + Math.round(pct * 0.88), `Translating ${pct}% (${p.done} / ${p.total} lines)…`);
        },
        shouldCancel: () => token !== ytOpToken
      });
      if (token !== ytOpToken) return;
      providers = res.providers;
      failures = res.failures.length;
      const trLang = target;
      cues.forEach((cue, i) => {
        if (res.completed[i]) {
          cue.translation = res.results[i];
          cue.trLang = trLang;
        }
      });
    }
    if (token !== ytOpToken) return;

    ytCues = cues;
    ytTrLang = target;
    ytVideoId = videoId;
    els.ytTitle.textContent = title;
    els.ytOpen.href = `https://www.youtube.com/watch?v=${videoId}`;
    setYtProgress(false);
    els.ytPlayerWrap.hidden = false;
    els.ytCopy.disabled = false;
    els.ytDownload.disabled = false;
    const ready = `Ready! ${cueLabel(cues.length)}` +
      (alreadyTarget ? ` · already in ${LANG_NAMES[target] || target}` : (providers.length ? ` · via ${providers.join(', ')}` : '')) +
      (failures ? ` · ${failures} kept original` : '');
    setYtMessage(ready, failures ? 'warn' : 'ok');
    // mountYtPlayer resets the old player first; the transcript list is built after that.
    mountYtPlayer(videoId, token);
    renderYtTranscript();
  } catch (e) {
    if (token !== ytOpToken) return;
    setYtProgress(false);
    els.ytPlayerWrap.hidden = true;
    handleYtError(e);
  }
}

function loadYouTubeApi() {
  if (window.YT && typeof window.YT.Player === 'function') return Promise.resolve(window.YT);
  if (ytApiPromise) return ytApiPromise;
  ytApiPromise = new Promise((resolve, reject) => {
    let done = false;
    const finish = (fn, arg) => { if (done) return; done = true; fn(arg); };
    const prev = window.onYouTubeIframeAPIReady;
    window.onYouTubeIframeAPIReady = () => {
      if (typeof prev === 'function') { try { prev(); } catch { /* ignore */ } }
      finish(resolve, window.YT);
    };
    const script = document.createElement('script');
    script.src = 'https://www.youtube.com/iframe_api';
    script.async = true;
    script.onerror = () => finish(reject, new Error('YouTube player script blocked'));
    document.head.appendChild(script);
    setTimeout(() => {
      if (window.YT && typeof window.YT.Player === 'function') finish(resolve, window.YT);
      else finish(reject, new Error('YouTube player timed out'));
    }, 8000);
  }).catch((e) => {
    ytApiPromise = null;
    throw e;
  });
  return ytApiPromise;
}

function createPlainYtIframe(videoId) {
  const frame = document.createElement('iframe');
  frame.src = buildYtEmbedUrl(videoId, { origin: window.location.origin });
  frame.setAttribute('allow', YT_IFRAME_ALLOW);
  frame.setAttribute('referrerpolicy', YT_REFERRER_POLICY);
  frame.allowFullscreen = true;
  frame.title = 'YouTube player';
  els.ytPlayer.appendChild(frame);
}

/** The IFrame API writes its own iframe; pin the privacy/referrer attributes on it too. */
function applyYtIframeAttrs(scope = els.ytPlayer) {
  const frame = scope && scope.querySelector ? scope.querySelector('iframe') : null;
  if (!frame) return;
  frame.setAttribute('allow', YT_IFRAME_ALLOW);
  frame.setAttribute('referrerpolicy', YT_REFERRER_POLICY);
  frame.setAttribute('allowfullscreen', '');
  frame.title = 'YouTube player';
}

function mountYtPlayer(videoId, token) {
  destroyYtPlayer();
  const mount = document.createElement('div');
  mount.id = 'ytMount';
  els.ytPlayer.appendChild(mount);
  // Plain iframe plays immediately; the IFrame API takes over when it loads so the
  // translated caption overlay and the transcript list can follow the playhead.
  loadYouTubeApi().then((YT) => {
    if (token !== ytOpToken || ytVideoId !== videoId) return;
    els.ytPlayer.innerHTML = '';
    const holder = document.createElement('div');
    holder.id = 'ytMount';
    els.ytPlayer.appendChild(holder);
    try {
      ytPlayer = new YT.Player(holder, {
        videoId,
        host: 'https://www.youtube-nocookie.com',
        playerVars: { playsinline: 1, rel: 0, origin: window.location.origin },
        events: {
          onReady: () => {
            if (token !== ytOpToken || ytVideoId !== videoId) return;
            ytPlayerReady = true;
            applyYtIframeAttrs();
            startYtCaptionWatch();
          },
          onStateChange: () => startYtCaptionWatch(),
          onError: (ev) => {
            if (token !== ytOpToken || ytVideoId !== videoId) return;
            showYtEmbedError(ev && ev.data);
          }
        }
      });
      applyYtIframeAttrs();
    } catch (e) {
      createPlainYtIframe(videoId);
    }
  }).catch(() => {
    if (token !== ytOpToken || ytVideoId !== videoId) return;
    els.ytPlayer.innerHTML = '';
    createPlainYtIframe(videoId);
  });
}

function showYtEmbedError(code) {
  ytEmbedError = true;
  ytPlayerReady = false;
  clearInterval(ytWatchTimer);
  ytWatchTimer = null;
  els.ytCaption.hidden = true;
  els.ytCaption.textContent = '';
  setYtTranscriptActive(-1);
  const notice = ytEmbedErrorMessage(code);
  if (!notice) return;
  els.ytEmbedNotice.textContent = notice;
  els.ytEmbedNotice.hidden = false;
  els.ytOpen.classList.add('is-emphasis');
}

function renderYtTranscript() {
  const box = els.ytTranscript;
  box.innerHTML = '';
  ytTranscriptEls = [];
  ytTranscriptActive = -1;
  const entries = buildTranscriptEntries(ytCues, { lang: ytTrLang });
  if (els.ytTranscriptMeta) {
    els.ytTranscriptMeta.textContent = entries.length ? `${cueLabel(entries.length)} · tap a line to jump` : '';
  }
  if (!entries.length) {
    const empty = document.createElement('div');
    empty.className = 'empty';
    empty.textContent = 'No translated transcript lines for this video.';
    box.appendChild(empty);
    return;
  }
  for (const entry of entries) {
    const row = document.createElement('button');
    row.type = 'button';
    row.className = 'yt-cue' + (entry.rtl ? ' is-rtl' : '');
    row.dataset.idx = String(entry.index);
    row.dataset.seconds = String(entry.seconds);
    row.setAttribute('aria-label', `${entry.time} ${entry.text}`);

    const head = document.createElement('span');
    head.className = 'yt-cue-head';
    const time = document.createElement('span');
    time.className = 'yt-cue-time';
    time.textContent = entry.time;
    time.dir = 'ltr';
    head.appendChild(time);

    const text = document.createElement('span');
    text.className = 'yt-cue-text';
    text.textContent = entry.text;
    text.dir = 'auto';

    row.appendChild(head);
    row.appendChild(text);
    if (entry.original) {
      const orig = document.createElement('span');
      orig.className = 'yt-cue-orig';
      orig.textContent = entry.original;
      orig.dir = 'auto';
      row.appendChild(orig);
    }
    row.addEventListener('click', () => seekYtCue(entry.seconds, entry.index));
    box.appendChild(row);
    ytTranscriptEls.push(row);
  }
  box.scrollTop = 0;
}

function seekYtCue(seconds, idx) {
  if (!ytPlayer || typeof ytPlayer.seekTo !== 'function' || ytEmbedError) return;
  try {
    ytPlayer.seekTo(seconds, true);
  } catch {
    return;
  }
  ytCaptionIdx = -2;
  setYtTranscriptActive(idx);
}

function setYtTranscriptActive(idx) {
  if (idx === ytTranscriptActive) return;
  const prev = ytTranscriptEls[ytTranscriptActive];
  if (prev) prev.classList.remove('is-active');
  ytTranscriptActive = idx;
  const row = ytTranscriptEls[idx];
  if (!row) return;
  row.classList.add('is-active');
  scrollTranscriptToRow(row);
}

function scrollTranscriptToRow(row) {
  const box = els.ytTranscript;
  if (!box || !row) return;
  const boxRect = box.getBoundingClientRect();
  const rowRect = row.getBoundingClientRect();
  const pad = 8;
  if (rowRect.top < boxRect.top + pad) {
    box.scrollTop -= (boxRect.top + pad) - rowRect.top;
  } else if (rowRect.bottom > boxRect.bottom - pad) {
    box.scrollTop += rowRect.bottom - (boxRect.bottom - pad);
  }
}

function startYtCaptionWatch() {
  if (ytWatchTimer) return;
  ytWatchTimer = setInterval(() => {
    if (!ytPlayer || typeof ytPlayer.getCurrentTime !== 'function') return;
    let t = 0;
    try { t = ytPlayer.getCurrentTime() || 0; } catch { return; }
    updateYtCaptionOverlay(t);
  }, 250);
}

function updateYtCaptionOverlay(t) {
  if (ytEmbedError) return;
  const idx = findActiveCue(ytCues, t);
  if (idx === ytCaptionIdx) return;
  ytCaptionIdx = idx;
  setYtTranscriptActive(idx);
  if (idx < 0) {
    els.ytCaption.hidden = true;
    els.ytCaption.textContent = '';
    return;
  }
  const cue = ytCues[idx];
  const text = cue.translation || cleanCueText(cue.text);
  els.ytCaption.textContent = text;
  els.ytCaption.dir = ytTrLang === 'fa' && cue.translation ? 'rtl' : 'auto';
  els.ytCaption.hidden = !text;
}

els.ytGo.addEventListener('click', onYtGo);
els.ytInput.addEventListener('keydown', (ev) => {
  if (ev.key === 'Enter') { ev.preventDefault(); onYtGo(); }
});
els.ytCopy.addEventListener('click', () => {
  if (!ytCues.length) return;
  copyText(serializeSrt(ytCues), els.ytCopy);
});
els.ytDownload.addEventListener('click', () => {
  if (!ytCues.length) return;
  downloadTextFile(serializeSrt(ytCues), `youtube-${ytVideoId}.${ytTrLang}.srt`);
});

// ---------------------------------------------------------------------------
// Subtitles tab — SRT / VTT files
// ---------------------------------------------------------------------------
let subCues = [];
let subFileName = '';
let subTranslating = false;
let subCancelFlag = false;
let subMatches = [];
let subMatchIdx = -1;

function setSubProgress(show, pct = 0, text = '') {
  els.subProgress.hidden = !show;
  if (show) {
    els.subProgressFill.style.width = `${Math.max(0, Math.min(100, pct))}%`;
    if (text != null) els.subProgressText.textContent = text;
  }
}

function cueLabel(n) {
  return `${n} ${n === 1 ? 'cue' : 'cues'}`;
}

function updateSubMeta() {
  if (!subCues.length) {
    els.subMeta.textContent = 'SRT / VTT';
    els.subMeta.className = 'tag';
    return;
  }
  const translated = subCues.some((c) => c.translation);
  els.subMeta.textContent = `${cueLabel(subCues.length)}${translated ? ' · translated' : ''}`;
  els.subMeta.className = 'tag' + (translated ? ' is-amber' : '');
}

function loadSubtitleText(text, name = '') {
  const parsed = parseSubtitles(text, name);
  if (!parsed.cues.length) {
    setSubProgress(false);
    els.subMeta.textContent = 'No cues';
    els.subMeta.className = 'tag is-muted';
    els.cueBox.innerHTML = '';
    const empty = document.createElement('div');
    empty.className = 'empty';
    empty.textContent = 'No cues found — check the SRT/VTT format';
    els.cueBox.appendChild(empty);
    els.subSearchRow.hidden = true;
    els.subCopy.disabled = true;
    els.subDownload.disabled = true;
    els.subTranslate.disabled = true;
    return;
  }
  subCues = parsed.cues;
  subFileName = (name || 'subtitles').replace(/\.[^.]+$/, '').replace(/[^\w\u0600-\u06FF.-]+/g, '-').slice(0, 48) || 'subtitles';
  subMatches = [];
  subMatchIdx = -1;
  els.subSearch.value = '';
  els.subSearchRow.hidden = false;
  els.subTranslate.disabled = false;
  els.subCopy.disabled = true;
  els.subDownload.disabled = true;
  setSubProgress(false);
  updateSubMeta();
  renderCueBox();
}

function renderCueBox() {
  const box = els.cueBox;
  box.innerHTML = '';
  if (!subCues.length) {
    const empty = document.createElement('div');
    empty.className = 'empty';
    empty.textContent = 'Load a subtitle file to preview cues';
    box.appendChild(empty);
    return;
  }
  subCues.forEach((cue, i) => {
    const el = document.createElement('div');
    el.className = 'cue';
    el.dataset.idx = String(i);

    const head = document.createElement('div');
    head.className = 'cue-head';
    const idx = document.createElement('span');
    idx.className = 'cue-index';
    idx.textContent = `#${i + 1}`;
    const time = document.createElement('span');
    time.textContent = `${cue.startRaw || formatSrtTime(cue.startMs)} → ${cue.endRaw || formatSrtTime(cue.endMs)}`;
    head.appendChild(idx);
    head.appendChild(time);

    const orig = document.createElement('div');
    orig.className = 'cue-orig';
    orig.textContent = cleanCueText(cue.text);
    orig.dir = 'auto';

    el.appendChild(head);
    el.appendChild(orig);

    if (cue.translation) {
      const tr = document.createElement('div');
      tr.className = 'cue-tr';
      tr.textContent = cue.translation;
      tr.dir = cue.trLang === 'fa' ? 'rtl' : 'ltr';
      el.appendChild(tr);
    }
    box.appendChild(el);
  });
  applySubSearch();
}

function updateSubCount(q) {
  if (!subCues.length) { els.subCount.textContent = ''; return; }
  if (!q) {
    els.subCount.textContent = cueLabel(subCues.length);
  } else if (subMatches.length) {
    els.subCount.textContent = `${subMatchIdx + 1} / ${subMatches.length}`;
  } else {
    els.subCount.textContent = `0 / ${subCues.length}`;
  }
}

function focusSubMatch(idx, scroll = true) {
  if (!subMatches.length) return;
  subMatchIdx = ((idx % subMatches.length) + subMatches.length) % subMatches.length;
  const nodes = els.cueBox.querySelectorAll('.cue');
  nodes.forEach((n) => n.classList.remove('is-active-match'));
  const el = nodes[subMatches[subMatchIdx]];
  if (el) {
    el.classList.add('is-active-match');
    if (scroll && el.scrollIntoView) el.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  }
  updateSubCount(els.subSearch.value.trim());
}

function applySubSearch() {
  const q = els.subSearch.value.trim().toLowerCase();
  const nodes = els.cueBox.querySelectorAll('.cue');
  subMatches = [];
  nodes.forEach((el, i) => {
    const cue = subCues[i];
    if (!cue) return;
    const hay = `${cleanCueText(cue.text)} ${cue.translation || ''}`.toLowerCase();
    const match = !q || hay.includes(q);
    el.classList.toggle('is-hidden', !match);
    el.classList.toggle('is-match', !!q && match);
    el.classList.remove('is-active-match');
    if (q && match) subMatches.push(i);
  });
  subMatchIdx = subMatches.length ? 0 : -1;
  updateSubCount(q);
  if (subMatchIdx >= 0) focusSubMatch(0, true);
}

els.subSearch.addEventListener('input', applySubSearch);
els.subPrev.addEventListener('click', () => focusSubMatch(subMatchIdx - 1));
els.subNext.addEventListener('click', () => focusSubMatch(subMatchIdx + 1));

els.subFile.addEventListener('change', async () => {
  const file = els.subFile.files && els.subFile.files[0];
  if (!file) return;
  try {
    const text = await file.text();
    loadSubtitleText(text, file.name || 'subtitles.srt');
  } catch (e) {
    els.subMeta.textContent = 'Read failed';
    els.subMeta.className = 'tag is-muted';
  }
  els.subFile.value = '';
});

els.subLoadPaste.addEventListener('click', () => {
  const raw = els.subPaste.value;
  if (!raw.trim()) return;
  loadSubtitleText(raw, 'subtitles.srt');
});

// Drag & drop
['dragenter', 'dragover'].forEach((evt) => {
  els.dropZone.addEventListener(evt, (e) => {
    e.preventDefault();
    els.dropZone.classList.add('drag');
  });
});
['dragleave', 'drop'].forEach((evt) => {
  els.dropZone.addEventListener(evt, (e) => {
    e.preventDefault();
    els.dropZone.classList.remove('drag');
  });
});
els.dropZone.addEventListener('drop', async (e) => {
  const file = e.dataTransfer && e.dataTransfer.files ? e.dataTransfer.files[0] : null;
  if (!file) return;
  try {
    const text = await file.text();
    loadSubtitleText(text, file.name || 'subtitles.srt');
  } catch (err) {
    els.subMeta.textContent = 'Read failed';
    els.subMeta.className = 'tag is-muted';
  }
});

els.subCancel.addEventListener('click', () => {
  if (subTranslating) {
    subCancelFlag = true;
    els.subProgressText.textContent = 'Cancelling…';
  }
});

async function translateSubtitles() {
  if (subTranslating || !subCues.length) return;
  const to = els.subTarget.value;
  subTranslating = true;
  subCancelFlag = false;
  els.subTranslate.disabled = true;
  els.subCancel.hidden = false;
  setSubProgress(true, 0, `Translating 0% (0 / ${subCues.length} lines)…`);
  const lines = subCues.map((c) => cleanCueText(c.text));
  try {
    const res = await translateLines(chain, lines, {
      from: 'auto',
      to,
      onProgress: (p) => {
        const pct = p.total ? Math.round((p.done / p.total) * 100) : 0;
        setSubProgress(true, pct, `Translating ${pct}% (${p.done} / ${p.total} lines)…`);
      },
      shouldCancel: () => subCancelFlag
    });
    let applied = 0;
    res.results.forEach((text, i) => {
      if (res.completed[i] && text.trim()) {
        subCues[i].translation = text;
        subCues[i].trLang = to;
        applied++;
      }
    });
    renderCueBox();
    updateSubMeta();
    const anyTranslation = applied > 0;
    els.subCopy.disabled = !anyTranslation;
    els.subDownload.disabled = !anyTranslation;
    if (res.cancelled) {
      setSubProgress(true, subCues.length ? Math.round((applied / subCues.length) * 100) : 0,
        `Cancelled — ${applied} / ${subCues.length} translated`);
      setStatus(els.subProgressText, els.subProgressText.textContent, 'warn');
      els.subProgressText.classList.add('warn');
      els.subCancel.hidden = true;
    } else {
      els.subProgressFill.style.width = '100%';
      const parts = [`Ready! ${cueLabel(subCues.length)}`];
      if (res.providers.length) parts.push(`via ${res.providers.join(', ')}`);
      if (res.failures.length) parts.push(`${res.failures.length} kept original`);
      els.subProgressText.textContent = parts.join(' · ');
      els.subProgressText.className = 'status-text' + (res.failures.length ? ' warn' : ' ok');
      els.subCancel.hidden = true;
    }
  } catch (e) {
    setSubProgress(true, 0, `Translation failed: ${e && e.message ? e.message : e}`);
    els.subProgressText.className = 'status-text err';
    els.subCancel.hidden = true;
  } finally {
    subTranslating = false;
    els.subTranslate.disabled = false;
  }
}

els.subTranslate.addEventListener('click', translateSubtitles);

els.subCopy.addEventListener('click', () => {
  if (!subCues.length) return;
  copyText(serializeSrt(subCues), els.subCopy);
});

els.subDownload.addEventListener('click', () => {
  if (!subCues.length) return;
  downloadTextFile(serializeSrt(subCues), `${subFileName}.${els.subTarget.value}.srt`);
});

// ---------------------------------------------------------------------------
// Settings tab handlers
// ---------------------------------------------------------------------------
els.geminiToggle.addEventListener('click', () => {
  const hidden = els.geminiKey.type === 'password';
  els.geminiKey.type = hidden ? 'text' : 'password';
  els.geminiToggle.textContent = hidden ? 'Hide' : 'Show';
});

els.geminiSave.addEventListener('click', () => {
  const value = els.geminiKey.value.trim();
  state.settings.geminiKey = value;
  if (value) store.set(K.gemini, value);
  else store.remove(K.gemini);
  chain.setGeminiKey(value);
  updateMicHintForCapabilities();
  setStatus(els.geminiStatus, value ? 'Saved ✓' : 'Key cleared', value ? 'ok' : '');
});

els.geminiClear.addEventListener('click', () => {
  els.geminiKey.value = '';
  state.settings.geminiKey = '';
  store.remove(K.gemini);
  chain.setGeminiKey('');
  updateMicHintForCapabilities();
  setStatus(els.geminiStatus, 'Key cleared');
});

els.geminiTest.addEventListener('click', async () => {
  const key = (els.geminiKey.value.trim() || state.settings.geminiKey).trim();
  if (!key) {
    setStatus(els.geminiStatus, 'Enter a Gemini key first.', 'warn');
    return;
  }
  els.geminiTest.disabled = true;
  setStatus(els.geminiStatus, 'Testing Gemini…');
  try {
    const out = await translateWithGemini(fetch.bind(window), key, 'Hello', { from: 'en', to: 'fa', timeoutMs: 15000 });
    const preview = out.length > 32 ? out.slice(0, 32) + '…' : out;
    setStatus(els.geminiStatus, `Working ✓ — Gemini replied: ${preview}`, 'ok');
  } catch (e) {
    const code = e && e.status;
    if (code === 400 || code === 401 || code === 403 || code === 404) {
      setStatus(els.geminiStatus, `Key rejected (HTTP ${code}). Check the key and try again.`, 'err');
    } else if (code === 429) {
      setStatus(els.geminiStatus, 'Gemini rate limit reached (HTTP 429). Try again in a minute.', 'warn');
    } else {
      setStatus(els.geminiStatus, `Test failed: ${e && e.message ? e.message : e}`, 'err');
    }
  } finally {
    els.geminiTest.disabled = false;
  }
});

els.proxySave.addEventListener('click', () => {
  const res = normalizeProxySetting(els.proxyUrl.value);
  if (!res.ok) {
    setStatus(els.proxyStatus, res.error + '.', 'err');
    return;
  }
  state.settings.proxyUrl = res.value;
  els.proxyUrl.value = res.value;
  if (res.stored) store.set(K.proxy, res.stored);
  else store.remove(K.proxy);
  updateProxyBadge();
  setStatus(els.proxyStatus, res.custom ? 'Saved ✓ — using your custom proxy.' : 'Saved ✓ — using the built-in default proxy.', 'ok');
});

els.proxyClear.addEventListener('click', () => {
  const res = normalizeProxySetting('');
  state.settings.proxyUrl = res.value;
  els.proxyUrl.value = res.value;
  store.remove(K.proxy);
  updateProxyBadge();
  setStatus(els.proxyStatus, 'Reset to the built-in default proxy ✓', 'ok');
});

els.proxyTest.addEventListener('click', async () => {
  const norm = normalizeProxyUrl(els.proxyUrl.value || state.settings.proxyUrl);
  if (!norm.ok) {
    setStatus(els.proxyStatus, norm.error + '.', 'err');
    return;
  }
  if (!norm.value) {
    setStatus(els.proxyStatus, 'Enter a proxy URL first.', 'warn');
    return;
  }
  els.proxyTest.disabled = true;
  setStatus(els.proxyStatus, 'Testing proxy…');
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), 15000);
  try {
    const res = await fetch(applyProxy(norm.value, 'https://www.youtube.com/robots.txt'), {
      method: 'GET', signal: ctrl.signal, credentials: 'omit', cache: 'no-store'
    });
    if (!res.ok) {
      setStatus(els.proxyStatus, `Proxy answered with HTTP ${res.status} — YouTube may be blocking this proxy.`, 'err');
    } else {
      const text = await res.text();
      if (/user-agent/i.test(text)) {
        setStatus(els.proxyStatus, 'Reachable ✓ — YouTube responded through the proxy.', 'ok');
      } else {
        setStatus(els.proxyStatus, 'Reachable, but the reply did not look like YouTube. Check the proxy format.', 'warn');
      }
    }
  } catch (e) {
    if (e && e.name === 'AbortError') setStatus(els.proxyStatus, 'Test timed out — no response from the proxy.', 'err');
    else setStatus(els.proxyStatus, `Test failed: ${e && e.message ? e.message : e} (check CORS and the proxy URL)`, 'err');
  } finally {
    clearTimeout(timer);
    els.proxyTest.disabled = false;
  }
});

els.installBtn.addEventListener('click', async () => {
  if (!state.deferredInstall) return;
  state.deferredInstall.prompt();
  try { await state.deferredInstall.userChoice; } catch { /* ignore */ }
  state.deferredInstall = null;
  els.installBtn.hidden = true;
});

// ---------------------------------------------------------------------------
// Online/offline chip, install prompt, service worker
// ---------------------------------------------------------------------------
function updateOnline() {
  els.offlineChip.hidden = navigator.onLine !== false;
}
window.addEventListener('online', updateOnline);
window.addEventListener('offline', updateOnline);

window.addEventListener('beforeinstallprompt', (e) => {
  e.preventDefault();
  state.deferredInstall = e;
  els.installBtn.hidden = false;
});

window.addEventListener('hashchange', () => {
  const name = window.location.hash.replace('#', '');
  if (TAB_NAMES.includes(name) && name !== state.tab) switchTab(name, { writeHash: false });
});

// ---------------------------------------------------------------------------
// Init
// ---------------------------------------------------------------------------
function init() {
  els.transcript.dir = 'auto';
  els.subPaste.dir = 'auto';
  els.versionBadge.textContent = APP_VERSION;
  loadSettings();
  loadHistory();
  renderHistory();
  clearTranslationPanel();
  renderCueBox();
  updateSubMeta();
  updateOnline();
  renderModelLists();
  localEngines.init().then(() => {
    renderModelLists();
    updateMicEngineUI();
  }).catch(() => { /* Cache Storage unavailable: packs simply stay "Not downloaded" */ });

  const fromHash = window.location.hash.replace('#', '');
  switchTab(TAB_NAMES.includes(fromHash) ? fromHash : 'main', { writeHash: false });

  if ('serviceWorker' in navigator && (location.protocol === 'https:' || location.hostname === 'localhost' || location.hostname === '127.0.0.1')) {
    navigator.serviceWorker.register('./sw.js').catch(() => { /* offline shell simply unavailable */ });
  }
}

init();
