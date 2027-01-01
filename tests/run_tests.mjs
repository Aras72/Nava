#!/usr/bin/env node
/*
 * Nava web test suite — zero dependencies, runs under Node 18+.
 *   node web/tests/run_tests.mjs
 */
import assert from 'node:assert/strict';
import { readFileSync, existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import * as core from '../js/nava-core.js';
import * as worker from '../cloudflare-worker.js';
import * as proto from '../js/engine-protocol.js';
import { ModelStore, LocalEngines } from '../js/local-engines.js';
import { gzipSync } from 'node:zlib';

const __dirname = dirname(fileURLToPath(import.meta.url));
const webRoot = join(__dirname, '..');

let passed = 0;
let failed = 0;
const failures = [];

async function test(name, fn) {
  try {
    await fn();
    passed++;
    console.log(`  ok   ${name}`);
  } catch (e) {
    failed++;
    failures.push({ name, error: e });
    console.log(`  FAIL ${name}`);
    console.log(`       ${e && e.stack ? e.stack.split('\n').slice(0, 3).join('\n       ') : e}`);
  }
}

function group(title) {
  console.log(`\n${title}`);
}

function jsonResponse(obj, status = 200) {
  return {
    ok: status >= 200 && status < 300,
    status,
    json: async () => obj,
    text: async () => JSON.stringify(obj)
  };
}

function textResponse(text, status = 200) {
  return {
    ok: status >= 200 && status < 300,
    status,
    text: async () => text,
    json: async () => JSON.parse(text)
  };
}

// ---------------------------------------------------------------------------
group('Timestamps & SRT/VTT parsing');

await test('parseTimestamp handles SRT, VTT and hour-less forms', () => {
  assert.equal(core.parseTimestamp('00:00:01,000'), 1000);
  assert.equal(core.parseTimestamp('01:02:03,456'), 3723456);
  assert.equal(core.parseTimestamp('00:01.500'), 1500);
  assert.equal(core.parseTimestamp('1:02:03.5'), 3723500);
  assert.equal(core.parseTimestamp('00:00:01,05'), 1050);
  assert.equal(core.parseTimestamp('99:99:99,000'), null);
  assert.equal(core.parseTimestamp('nonsense'), null);
});

await test('formatSrtTime formats and round-trips', () => {
  assert.equal(core.formatSrtTime(0), '00:00:00,000');
  assert.equal(core.formatSrtTime(3723456), '01:02:03,456');
  assert.equal(core.formatSrtTime(-5), '00:00:00,000');
  assert.equal(core.parseTimestamp(core.formatSrtTime(98765432)), 98765432);
});

await test('parseSrt parses indices, multiline text, CRLF and BOM', () => {
  const srt = '\uFEFF1\r\n00:00:01,000 --> 00:00:04,000\r\nHello <i>world</i>\r\n\r\n2\r\n00:00:05,000 --> 00:00:07,500\r\nLine one\r\nLine two\r\n\r\n';
  const res = core.parseSrt(srt);
  assert.equal(res.format, 'srt');
  assert.equal(res.cues.length, 2);
  assert.equal(res.cues[0].index, 1);
  assert.equal(res.cues[0].startMs, 1000);
  assert.equal(res.cues[0].endMs, 4000);
  assert.equal(res.cues[0].text, 'Hello <i>world</i>');
  assert.equal(res.cues[1].text, 'Line one\nLine two');
  assert.equal(res.cues[1].endMs, 7500);
  assert.equal(core.cleanCueText(res.cues[0].text), 'Hello world');
});

await test('parseSrt keeps original timestamps for lossless output', () => {
  const srt = '7\n00:00:01,000 --> 00:00:04,250\nText\n';
  const res = core.parseSrt(srt);
  assert.equal(res.cues.length, 1);
  assert.equal(res.cues[0].startRaw, '00:00:01,000');
  assert.equal(res.cues[0].endRaw, '00:00:04,250');
  const out = core.serializeSrt(res.cues, { useTranslation: false });
  assert.match(out, /00:00:01,000 --> 00:00:04,250/);
  assert.match(out, /^1\n/);
  const odd = core.parseSrt('3\n0:00:01,000 --> 0:00:04,250\nText\n');
  assert.match(core.serializeSrt(odd.cues, { useTranslation: false }), /00:00:01,000 --> 00:00:04,250/);
});

await test('parseSrt skips malformed blocks without crashing', () => {
  const srt = 'garbage block\n\n1\n00:00:01,000 --> 00:00:02,000\nGood\n\n2\nbad timing\nNope\n';
  const res = core.parseSrt(srt);
  assert.equal(res.cues.length, 1);
  assert.equal(res.cues[0].text, 'Good');
  assert.ok(res.skipped >= 2);
  assert.deepEqual(core.parseSrt('').cues, []);
});

await test('parseSrt preserves cue text lines with a blank line inside? (split safeguard)', () => {
  const srt = '1\n00:00:01,000 --> 00:00:02,000\nOnly first\n';
  assert.equal(core.parseSrt(srt).cues[0].text, 'Only first');
});

await test('parseVtt handles header, NOTE/STYLE blocks, identifiers, mm:ss and normalizes to SRT times', () => {
  const vtt = `WEBVTT - Demo

STYLE
::cue { color: white; }

NOTE this is a comment
spanning lines

intro
00:01.500 --> 00:04.000 align:center
Hello <b>there</b>

00:00:05.000 --> 00:00:07.250 line:90%
Second &amp; last
`;
  const res = core.parseVtt(vtt);
  assert.equal(res.format, 'vtt');
  assert.equal(res.cues.length, 2);
  assert.equal(res.cues[0].startMs, 1500);
  assert.equal(res.cues[0].endMs, 4000);
  assert.equal(res.cues[0].startRaw, '00:00:01,500');
  assert.equal(res.cues[1].startMs, 5000);
  assert.equal(res.cues[1].endMs, 7250);
  assert.equal(core.cleanCueText(res.cues[1].text), 'Second & last');
  const out = core.serializeSrt(res.cues, { useTranslation: false });
  assert.match(out, /00:00:01,500 --> 00:00:04,000\nHello there/);
  assert.match(out, /00:00:05,000 --> 00:00:07,250\nSecond & last/);
});

await test('parseSubtitles auto-detects VTT and SRT (and .vtt hint)', () => {
  assert.equal(core.parseSubtitles('WEBVTT\n\n00:01.000 --> 00:02.000\nA\n').format, 'vtt');
  assert.equal(core.parseSubtitles('1\n00:00:01,000 --> 00:00:02,000\nA\n').format, 'srt');
  assert.equal(core.parseSubtitles('00:01.000 --> 00:02.000\nA\n', 'clip.vtt').format, 'vtt');
});

await test('cleanCueText removes tags, VTT timestamps, ASS tags and decodes entities', () => {
  assert.equal(core.cleanCueText('{\\an8}<i>Hi</i> <00:00:01.200>there &amp; <font color="x">you</font>'), 'Hi there & you');
  assert.equal(core.decodeEntities('&#65;&#x42;&nbsp;&hellip;'), 'AB …');
  assert.equal(core.decodeEntities('no entities'), 'no entities');
});

await test('serializeSrt uses translations, cleans originals when missing and numbers sequentially', () => {
  const cues = [
    { index: 5, startMs: 1000, endMs: 2000, startRaw: '00:00:01,000', endRaw: '00:00:02,000', text: '<i>Hello</i>', translation: 'سلام' },
    { index: 9, startMs: 2000, endMs: 3000, startRaw: '00:00:02,000', endRaw: '00:00:03,000', text: 'World', translation: null }
  ];
  const out = core.serializeSrt(cues);
  assert.equal(out, '1\n00:00:01,000 --> 00:00:02,000\nسلام\n\n2\n00:00:02,000 --> 00:00:03,000\nWorld\n');
  const orig = core.serializeSrt(cues, { useTranslation: false });
  assert.match(orig, /\nHello\n/);
  assert.deepEqual(core.serializeSrt([]), '');
});

// ---------------------------------------------------------------------------
group('Batching & line translation');

await test('batchCues respects maxCues and maxChars and covers every index once', () => {
  const cues = Array.from({ length: 10 }, (_, i) => ({ text: `line ${i}` }));
  const all = core.batchCues(cues, { maxCues: 100, maxChars: 10000 });
  assert.deepEqual(all, [[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]]);
  const byCount = core.batchCues(cues, { maxCues: 3, maxChars: 10000 });
  assert.deepEqual(byCount, [[0, 1, 2], [3, 4, 5], [6, 7, 8], [9]]);
  const long = [{ text: 'a'.repeat(30) }, { text: 'b'.repeat(30) }, { text: 'c'.repeat(5) }];
  const byChars = core.batchCues(long, { maxCues: 10, maxChars: 40 });
  assert.deepEqual(byChars, [[0], [1, 2]]);
  assert.deepEqual(core.batchCues([], {}), []);
});

await test('splitTranslatedBlock returns lines only when the count matches', () => {
  assert.deepEqual(core.splitTranslatedBlock('a\nb\nc\n', 3), ['a', 'b', 'c']);
  assert.deepEqual(core.splitTranslatedBlock('\n a \n b \n', 2), ['a', 'b']);
  assert.equal(core.splitTranslatedBlock('a\nb', 3), null);
  assert.deepEqual(core.splitTranslatedBlock('only', 1), ['only']);
  assert.deepEqual(core.splitTranslatedBlock('x', 0), []);
});

await test('translateLines translates batches and reports progress', async () => {
  const calls = [];
  const chain = {
    translate: async (text, opts) => {
      calls.push({ text, opts });
      return { text: text.split('\n').map((l) => `[${l}]`).join('\n'), provider: 'Mock' };
    }
  };
  const lines = ['one', 'two', 'three', 'four', 'five'];
  const progress = [];
  const res = await core.translateLines(chain, lines, {
    from: 'en', to: 'fa', maxCues: 2, onProgress: (p) => progress.push(p)
  });
  assert.deepEqual(res.results, ['[one]', '[two]', '[three]', '[four]', '[five]']);
  assert.deepEqual(res.failures, []);
  assert.deepEqual(res.providers, ['Mock']);
  assert.equal(calls.length, 3);
  assert.equal(calls[0].text, 'one\ntwo');
  assert.equal(calls[0].opts.to, 'fa');
  assert.equal(progress[progress.length - 1].done, 5);
  assert.equal(progress[progress.length - 1].total, 5);
  assert.equal(res.cancelled, false);
});

await test('translateLines falls back to per-line when batch line count mismatches', async () => {
  let call = 0;
  const chain = {
    translate: async (text) => {
      call++;
      if (call === 1) return { text: 'merged into one line', provider: 'Mock' };
      return { text: `T(${text})`, provider: 'Mock' };
    }
  };
  const res = await core.translateLines(chain, ['a', 'b'], { to: 'fa', maxCues: 10 });
  assert.deepEqual(res.results, ['T(a)', 'T(b)']);
  assert.equal(call, 3);
});

await test('translateLines keeps original text on per-line failures and records them', async () => {
  const chain = {
    translate: async (text) => {
      if (text.includes('bad')) throw new Error('offline');
      return { text: `ok:${text}`, provider: 'Mock' };
    }
  };
  const res = await core.translateLines(chain, ['good', 'bad'], { to: 'fa', maxCues: 1 });
  assert.deepEqual(res.results, ['ok:good', 'bad']);
  assert.equal(res.failures.length, 1);
  assert.equal(res.failures[0].index, 1);
});

await test('translateLines supports cancellation between batches and keeps blanks', async () => {
  let n = 0;
  const chain = {
    translate: async (t) => { n++; return { text: t.toUpperCase(), provider: 'Mock' }; }
  };
  const res = await core.translateLines(chain, ['a', 'b', 'c'], {
    to: 'fa', maxCues: 1, shouldCancel: () => n >= 1
  });
  assert.equal(res.cancelled, true);
  assert.equal(res.results[0], 'A');
  assert.equal(res.results[1], 'b');
  const blanks = await core.translateLines(chain, ['', 'x'], { to: 'fa' });
  assert.deepEqual(blanks.results, ['', 'X']);
});

// ---------------------------------------------------------------------------
group('Provider parsers');

await test('parseGtx joins segments', () => {
  assert.equal(core.parseGtx([[['Hello ', 'سلام', null], ['world', 'دنیا', null]]]), 'Hello world');
  assert.equal(core.parseGtx([[['only', 'x']]]), 'only');
  assert.equal(core.parseGtx([]), null);
  assert.equal(core.parseGtx(null), null);
  assert.equal(core.parseGtx([['not nested']]), null);
});

await test('parseDict handles string, string[] and sentence objects', () => {
  assert.equal(core.parseDict(['hello']), 'hello');
  assert.equal(core.parseDict('hi'), 'hi');
  assert.equal(core.parseDict([['bonjour', 'x']]), 'bonjour');
  assert.equal(core.parseDict({ sentences: [{ trans: 'a' }, { trans: 'b' }] }), 'ab');
  assert.equal(core.parseDict([]), null);
  assert.equal(core.parseDict({}), null);
});

await test('parseMyMemory validates status and rejects quota messages', () => {
  assert.equal(core.parseMyMemory({ responseStatus: 200, responseData: { translatedText: 'hello &amp; bye' } }), 'hello & bye');
  assert.equal(core.parseMyMemory({ responseStatus: 403, responseData: { translatedText: 'x' } }), null);
  assert.equal(core.parseMyMemory({ responseStatus: 200, responseData: { translatedText: 'MYMEMORY WARNING: YOU USED ALL AVAILABLE FREE TRANSLATIONS' } }), null);
  assert.equal(core.parseMyMemory({}), null);
});

await test('extractGeminiText joins text parts', () => {
  assert.equal(core.extractGeminiText({ candidates: [{ content: { parts: [{ text: 'hel' }, { text: ' lo ' }] } }] }), 'hel lo');
  assert.equal(core.extractGeminiText({ candidates: [] }), null);
  assert.equal(core.extractGeminiText(null), null);
});

// ---------------------------------------------------------------------------
group('Provider requests (mock fetch)');

await test('translateWithGoogleGtx builds the right URL and parses the reply', async () => {
  let seenUrl = '';
  const mock = async (url) => { seenUrl = url; return jsonResponse([[['Hello', 'سلام', null]]]); };
  const out = await core.translateWithGoogleGtx(mock, 'سلام', { from: 'fa', to: 'en' });
  assert.equal(out, 'Hello');
  assert.match(seenUrl, /translate\.googleapis\.com\/translate_a\/single\?client=gtx&sl=fa&tl=en&dt=t&q=%D8%B3%D9%84%D8%A7%D9%85/);
});

await test('translateWithGoogleGtx throws on HTTP errors', async () => {
  const mock = async () => jsonResponse({}, 429);
  await assert.rejects(() => core.translateWithGoogleGtx(mock, 'x', { to: 'en' }), /HTTP 429/);
});

await test('translateWithMyMemory uses autodetect for auto and skips same language', async () => {
  let seenUrl = '';
  const mock = async (url) => {
    seenUrl = url;
    return jsonResponse({ responseStatus: 200, responseData: { translatedText: 'hi' } });
  };
  assert.equal(await core.translateWithMyMemory(mock, 'سلام', { from: 'auto', to: 'en' }), 'hi');
  assert.match(seenUrl, /langpair=autodetect%7Cen/);
  assert.equal(await core.translateWithMyMemory(mock, 'same', { from: 'en', to: 'en' }), 'same');
});

await test('translateWithLingva tries instances until one answers', async () => {
  const seen = [];
  const mock = async (url) => {
    seen.push(url);
    if (url.includes('lingva.ml')) return jsonResponse({}, 403);
    return jsonResponse({ translation: 'Bonjour' });
  };
  const out = await core.translateWithLingva(mock, 'Hello', { to: 'fr', instances: ['lingva.ml', 'mirror.test'] });
  assert.equal(out, 'Bonjour');
  assert.equal(seen.length, 2);
  assert.match(seen[1], /mirror\.test\/api\/v1\/auto\/fr\/Hello/);
});

await test('translateWithLingva throws after all instances fail', async () => {
  const mock = async () => jsonResponse({}, 500);
  await assert.rejects(() => core.translateWithLingva(mock, 'x', { to: 'en', instances: ['a.test', 'b.test'] }), /Lingva/);
});

await test('translateWithGemini posts prompt + text and parses the candidates', async () => {
  let seen = null;
  const mock = async (url, opts) => {
    seen = { url, opts };
    return jsonResponse({ candidates: [{ content: { parts: [{ text: 'سلام' }] } }] });
  };
  const out = await core.translateWithGemini(mock, 'AIzaTEST', 'Hello', { from: 'en', to: 'fa', context: 'prev line' });
  assert.equal(out, 'سلام');
  assert.match(seen.url, /models\/gemini-3\.5-flash-lite:generateContent\?key=AIzaTEST$/);
  assert.equal(seen.opts.method, 'POST');
  const body = JSON.parse(seen.opts.body);
  assert.match(body.contents[0].parts[0].text, /Persian/);
  assert.match(body.contents[0].parts[0].text, /Hello/);
  assert.match(body.contents[0].parts[0].text, /prev line/);
  assert.ok(seen.opts.signal, 'uses an AbortSignal for timeout');
});

await test('translateWithGemini surfaces HTTP status for cooldown decisions', async () => {
  const mock = async () => jsonResponse({}, 429);
  await assert.rejects(() => core.translateWithGemini(mock, 'k', 'x', { to: 'fa' }), (e) => e.status === 429);
});

await test('transcribeWithGemini sends inline audio with mime type', async () => {
  let body = null;
  const mock = async (url, opts) => {
    body = JSON.parse(opts.body);
    return jsonResponse({ candidates: [{ content: { parts: [{ text: 'سلام دنیا' }] } }] });
  };
  const out = await core.transcribeWithGemini(mock, 'k', 'QUJD', 'audio/mp4', { hintLang: 'fa' });
  assert.equal(out, 'سلام دنیا');
  const parts = body.contents[0].parts;
  assert.equal(parts[1].inline_data.mime_type, 'audio/mp4');
  assert.equal(parts[1].inline_data.data, 'QUJD');
  assert.match(parts[0].text, /Persian/);
});

await test('TranslationChain prefers Gemini when a key is set', async () => {
  const urls = [];
  const mock = async (url) => {
    urls.push(url);
    if (url.includes('generativelanguage')) return jsonResponse({ candidates: [{ content: { parts: [{ text: 'G' }] } }] });
    return jsonResponse([[['FREE', 'x']]]);
  };
  const chain = new core.TranslationChain({ geminiKey: 'k', fetchImpl: mock });
  const res = await chain.translate('hi', { from: 'en', to: 'fa' });
  assert.equal(res.provider, 'Gemini');
  assert.equal(res.text, 'G');
  assert.equal(urls.length, 1);
});

await test('TranslationChain falls back to free providers on Gemini 429 and cools down', async () => {
  let geminiCalls = 0;
  let now = 1_000_000;
  const mock = async (url) => {
    if (url.includes('generativelanguage')) { geminiCalls++; return jsonResponse({}, 429); }
    return jsonResponse([[['Hello', 'سلام', null]]]);
  };
  const chain = new core.TranslationChain({ geminiKey: 'k', fetchImpl: mock, now: () => now });
  const r1 = await chain.translate('سلام', { from: 'fa', to: 'en' });
  assert.equal(r1.provider, 'Google');
  assert.equal(r1.text, 'Hello');
  assert.equal(geminiCalls, 1);
  now += 30_000;
  const r2 = await chain.translate('سلام', { from: 'fa', to: 'en' });
  assert.equal(r2.provider, 'Google');
  assert.equal(geminiCalls, 1, 'Gemini is skipped during cooldown');
  now += 31_000;
  await chain.translate('سلام', { from: 'fa', to: 'en' });
  assert.equal(geminiCalls, 2, 'Gemini retried after cooldown');
  chain.setGeminiKey('k2');
  await chain.translate('سلام', { from: 'fa', to: 'en' });
  assert.equal(geminiCalls, 3, 'saving a new key resets cooldown');
});

await test('TranslationChain walks the free chain, remembers the working provider', async () => {
  const order = [];
  const mock = async (url) => {
    if (url.includes('translate.googleapis')) { order.push('gtx'); return jsonResponse({}, 500); }
    if (url.includes('clients5.google')) { order.push('dict'); return jsonResponse(['Bonjour']); }
    order.push('other');
    return jsonResponse({}, 500);
  };
  const chain = new core.TranslationChain({ fetchImpl: mock });
  const r1 = await chain.translate('Hello', { from: 'en', to: 'fr' });
  assert.equal(r1.provider, 'Google dict');
  assert.equal(r1.text, 'Bonjour');
  assert.deepEqual(order, ['gtx', 'dict']);
  order.length = 0;
  const r2 = await chain.translate('Hello', { from: 'en', to: 'fr' });
  assert.equal(r2.provider, 'Google dict');
  assert.deepEqual(order, ['dict']);
});

await test('TranslationChain throws with attempts when every provider fails', async () => {
  const mock = async () => jsonResponse({}, 503);
  const chain = new core.TranslationChain({ fetchImpl: mock, timeoutMs: 50 });
  await assert.rejects(
    () => chain.translate('Hello', { from: 'en', to: 'fa' }),
    (e) => e.attempts && e.attempts.length === 4 && /Google/.test(e.message) && /Lingva/.test(e.message)
  );
});

await test('TranslationChain short-circuits same language and empty text', async () => {
  let calls = 0;
  const chain = new core.TranslationChain({ fetchImpl: async () => { calls++; return jsonResponse([]); } });
  assert.deepEqual(await chain.translate('Hello', { from: 'en', to: 'en' }), { text: 'Hello', provider: 'same-language' });
  assert.deepEqual(await chain.translate('   ', { from: 'en', to: 'fa' }), { text: '', provider: 'none' });
  assert.equal(calls, 0);
  await assert.rejects(() => chain.translate('x', {}), /target language/);
});

// ---------------------------------------------------------------------------
group('YouTube links, proxy & pages');

await test('extractVideoId handles every common link shape', () => {
  const id = 'dQw4w9WgXcQ';
  assert.equal(core.extractVideoId(id), id);
  assert.equal(core.extractVideoId(`https://www.youtube.com/watch?v=${id}`), id);
  assert.equal(core.extractVideoId(`https://www.youtube.com/watch?feature=share&v=${id}&t=42`), id);
  assert.equal(core.extractVideoId(`https://youtu.be/${id}?si=abc`), id);
  assert.equal(core.extractVideoId(`https://m.youtube.com/watch?v=${id}`), id);
  assert.equal(core.extractVideoId(`https://music.youtube.com/watch?v=${id}`), id);
  assert.equal(core.extractVideoId(`https://www.youtube-nocookie.com/embed/${id}`), id);
  assert.equal(core.extractVideoId(`https://www.youtube.com/shorts/${id}`), id);
  assert.equal(core.extractVideoId(`https://www.youtube.com/live/${id}?feature=share`), id);
  assert.equal(core.extractVideoId(`https://www.youtube.com/v/${id}`), id);
  assert.equal(core.extractVideoId(`watch this: https://youtu.be/${id} lol`), id);
  assert.equal(core.extractVideoId('https://example.com/watch?v=dQw4w9WgXcQ'), null);
  assert.equal(core.extractVideoId('https://www.youtube.com/watch?v=short'), null);
  assert.equal(core.extractVideoId('not a link'), null);
  assert.equal(core.extractVideoId(''), null);
  assert.equal(core.extractVideoId(`https://youtube.com/watch?v=${id}&list=PL123`), id);
});

await test('extractVideoIdFromText finds a YouTube link inside shared text', () => {
  const id = 'abcDEF12345';
  assert.equal(core.extractVideoIdFromText(`Look at example.com/x then https://youtu.be/${id} !`), id);
  assert.equal(core.extractVideoIdFromText('no links here'), null);
});

await test('classifyYouTubeInput separates links, searches and invalid URLs', () => {
  assert.deepEqual(core.classifyYouTubeInput('  '), { type: 'empty' });
  assert.deepEqual(core.classifyYouTubeInput('dQw4w9WgXcQ'), { type: 'video', videoId: 'dQw4w9WgXcQ' });
  assert.deepEqual(core.classifyYouTubeInput('https://youtu.be/dQw4w9WgXcQ'), { type: 'video', videoId: 'dQw4w9WgXcQ' });
  assert.deepEqual(core.classifyYouTubeInput('nava app tutorial'), { type: 'search', query: 'nava app tutorial' });
  assert.deepEqual(core.classifyYouTubeInput('example.com/watch?v=dQw4w9WgXcQ'), { type: 'invalid-url' });
  assert.deepEqual(core.classifyYouTubeInput('https://vimeo.com/12345'), { type: 'invalid-url' });
});

await test('applyProxy supports template, prefix and query forms', () => {
  const target = 'https://www.youtube.com/watch?v=abc&x=1';
  const enc = encodeURIComponent(target);
  assert.equal(core.applyProxy('', target), target);
  assert.equal(core.applyProxy('https://p.example/?url={url}', target), `https://p.example/?url=${enc}`);
  assert.equal(core.applyProxy('https://p.example/fetch?raw={raw}', target), `https://p.example/fetch?raw=${target}`);
  assert.equal(core.applyProxy('https://p.example/fetch?u=', target), `https://p.example/fetch?u=${enc}`);
  assert.equal(core.applyProxy('https://p.example/', target), `https://p.example/${enc}`);
  assert.equal(core.applyProxy('https://p.example/api?key=1', target), `https://p.example/api?key=1&url=${enc}`);
  assert.equal(core.applyProxy('https://p.example/api', target), `https://p.example/api?url=${enc}`);
});

await test('normalizeProxyUrl accepts http(s) and rejects junk', () => {
  assert.deepEqual(core.normalizeProxyUrl(''), { ok: true, value: '' });
  assert.deepEqual(core.normalizeProxyUrl('  https://p.example/?url={url} '), { ok: true, value: 'https://p.example/?url={url}' });
  assert.equal(core.normalizeProxyUrl('http://localhost:8080/').ok, true);
  assert.equal(core.normalizeProxyUrl('ftp://p.example').ok, false);
  assert.equal(core.normalizeProxyUrl('not a url').ok, false);
});

await test('DEFAULT_PROXY_URL points at the locked-down Worker and builds proxied URLs', () => {
  assert.equal(core.DEFAULT_PROXY_URL, 'https://nava.arasshafiei72.workers.dev/?url=');
  assert.deepEqual(core.normalizeProxyUrl(core.DEFAULT_PROXY_URL), { ok: true, value: core.DEFAULT_PROXY_URL });
  const target = 'https://www.youtube.com/watch?v=dQw4w9WgXcQ';
  assert.equal(core.applyProxy(core.DEFAULT_PROXY_URL, target), core.DEFAULT_PROXY_URL + encodeURIComponent(target));
  assert.equal(core.isDefaultProxyUrl(core.DEFAULT_PROXY_URL), true);
  assert.equal(core.isDefaultProxyUrl('  ' + core.DEFAULT_PROXY_URL + ' '), true);
  assert.equal(core.isDefaultProxyUrl('https://custom.example/?url='), false);
  assert.equal(core.isDefaultProxyUrl(''), false);
});

await test('resolveProxyUrl defaults to the built-in proxy for fresh visitors and keeps custom overrides', () => {
  assert.equal(core.resolveProxyUrl(''), core.DEFAULT_PROXY_URL);
  assert.equal(core.resolveProxyUrl('   '), core.DEFAULT_PROXY_URL);
  assert.equal(core.resolveProxyUrl(undefined), core.DEFAULT_PROXY_URL);
  assert.equal(core.resolveProxyUrl(null), core.DEFAULT_PROXY_URL);
  assert.equal(core.resolveProxyUrl(' https://custom.example/?url= '), 'https://custom.example/?url=');
  assert.notEqual(core.resolveProxyUrl('https://custom.example/?url='), core.DEFAULT_PROXY_URL);
});

await test('normalizeProxySetting implements save / custom override / reset to default', () => {
  // blank → reset to the built-in default, no override stored
  assert.deepEqual(core.normalizeProxySetting(''), { ok: true, stored: '', value: core.DEFAULT_PROXY_URL, custom: false });
  assert.deepEqual(core.normalizeProxySetting('   '), { ok: true, stored: '', value: core.DEFAULT_PROXY_URL, custom: false });
  // pasting the built-in URL itself also means "use the default" (no pointless override)
  assert.deepEqual(core.normalizeProxySetting(' ' + core.DEFAULT_PROXY_URL + ' '), { ok: true, stored: '', value: core.DEFAULT_PROXY_URL, custom: false });
  // custom override is normalized, stored and active
  assert.deepEqual(core.normalizeProxySetting('  https://my-worker.example/?url= '), {
    ok: true, stored: 'https://my-worker.example/?url=', value: 'https://my-worker.example/?url=', custom: true
  });
  // invalid input is rejected and changes nothing
  const bad = core.normalizeProxySetting('not a url');
  assert.equal(bad.ok, false);
  assert.match(bad.error, /proxy|url/i);
});

await test('buildWatchUrl/buildSearchUrl/buildCaptionUrl are well formed', () => {
  assert.match(core.buildWatchUrl('dQw4w9WgXcQ'), /youtube\.com\/watch\?v=dQw4w9WgXcQ/);
  assert.match(core.buildSearchUrl('hello world'), /search_query=hello%20world/);
  assert.equal(core.buildCaptionUrl('https://www.youtube.com/api/timedtext?v=x'), 'https://www.youtube.com/api/timedtext?v=x&fmt=json3');
  assert.equal(core.buildCaptionUrl('https://www.youtube.com/api/timedtext?v=x&fmt=json3'), 'https://www.youtube.com/api/timedtext?v=x&fmt=json3');
  assert.equal(core.buildCaptionUrl('//www.youtube.com/api/timedtext?v=x'), 'https://www.youtube.com/api/timedtext?v=x&fmt=json3');
  assert.equal(core.buildCaptionUrl(''), '');
});

await test('buildCaptionUrl resolves the site-relative /api/timedtext links the watch page returns', () => {
  assert.equal(core.buildCaptionUrl('/api/timedtext?v=dQw4w9WgXcQ&lang=en'), 'https://www.youtube.com/api/timedtext?v=dQw4w9WgXcQ&lang=en&fmt=json3');
  assert.equal(core.buildCaptionUrl('/api/timedtext?v=dQw4w9WgXcQ&exp=xpe&fmt=json3'), 'https://www.youtube.com/api/timedtext?v=dQw4w9WgXcQ&exp=xpe&fmt=json3');
});

await test('isPoTokenGated spots exp=xpe / exp=xpv caption links only', () => {
  assert.equal(core.isPoTokenGated('/api/timedtext?v=x&exp=xpe&lang=en'), true);
  assert.equal(core.isPoTokenGated('https://www.youtube.com/api/timedtext?v=x&exp=xpv'), true);
  assert.equal(core.isPoTokenGated('https://www.youtube.com/api/timedtext?v=x&expire=1798841793&lang=en'), false);
  assert.equal(core.isPoTokenGated('https://www.youtube.com/api/timedtext?v=x&lang=en'), false);
  assert.equal(core.isPoTokenGated(''), false);
  assert.equal(core.isPoTokenGated(null), false);
});

await test('buildInnertubePlayerBody mirrors the ANDROID app player request', () => {
  const body = core.buildInnertubePlayerBody('dQw4w9WgXcQ');
  assert.equal(body.videoId, 'dQw4w9WgXcQ');
  assert.equal(body.context.client.clientName, 'ANDROID');
  assert.equal(body.context.client.clientVersion, '20.10.38');
  assert.equal(body.context.client.androidSdkVersion, 30);
  assert.equal(body.context.client.osName, 'Android');
  assert.equal(body.context.client.hl, 'en');
  assert.equal(body.contentCheckOk, true);
  assert.equal(body.racyCheckOk, true);
  const web = core.buildInnertubePlayerBody('x', { clientName: 'WEB', clientVersion: '2.20241202.01.00' });
  assert.equal(web.context.client.clientName, 'WEB');
  assert.equal(web.context.client.androidSdkVersion, undefined);
  assert.equal(core.INNERTUBE_PLAYER_URL, 'https://www.youtube.com/youtubei/v1/player?prettyPrint=false');
});

await test('orderCaptionCandidates tries the picked track, same language, then un-gated tracks', () => {
  const gated = (lang, extra = {}) => ({ lang, baseUrl: `/api/timedtext?v=x&lang=${lang}&exp=xpe`, isAuto: false, name: lang, ...extra });
  const free = (lang, extra = {}) => ({ lang, baseUrl: `https://www.youtube.com/api/timedtext?v=x&lang=${lang}`, isAuto: false, name: lang, ...extra });
  const tracks = [gated('de'), gated('en', { isAuto: true }), free('fa'), free('en'), gated('fa')];
  const picked = tracks[2];
  const order = core.orderCaptionCandidates(tracks, picked);
  assert.equal(order[0], picked);
  assert.equal(order[1], tracks[4], 'same-language track comes right after the picked one');
  assert.equal(order[2], tracks[3], 'un-gated English comes before the gated/other tracks');
  assert.equal(order.length, 5);
  assert.equal(core.orderCaptionCandidates([], null).length, 0);
});

await test('extractAssignedJson parses raw object assignment and escaped JS string form', () => {
  const html1 = '<html><script>var ytInitialPlayerResponse = {"videoDetails":{"title":"Hi } \\"quoted\\""},"playabilityStatus":{"status":"OK"}};</script></html>';
  const j1 = core.extractAssignedJson(html1, 'ytInitialPlayerResponse');
  assert.equal(j1.videoDetails.title, 'Hi } "quoted"');
  assert.equal(j1.playabilityStatus.status, 'OK');

  const payload = JSON.stringify({ videoDetails: { title: 'Escaped', videoId: 'dQw4w9WgXcQ' }, playabilityStatus: { status: 'OK' } });
  const escaped = payload.replace(/[{}":,]/g, (c) => '\\x' + c.charCodeAt(0).toString(16).padStart(2, '0'));
  const html2 = `<script>var ytInitialData = '${escaped}'; var x=1;</script>`;
  const j2 = core.extractAssignedJson(html2, 'ytInitialData');
  assert.equal(j2.videoDetails.title, 'Escaped');
  assert.equal(core.extractAssignedJson('<html>nothing</html>', 'ytInitialData'), null);
  assert.equal(core.extractAssignedJson('', 'x'), null);
});

await test('extractYtInitialPlayerResponse accepts raw JSON or a watch page', () => {
  const raw = { videoDetails: { title: 'T', videoId: 'dQw4w9WgXcQ' }, playabilityStatus: { status: 'OK' } };
  assert.equal(core.extractYtInitialPlayerResponse(JSON.stringify(raw)).videoDetails.title, 'T');
  const html = `<script>ytInitialPlayerResponse = ${JSON.stringify(raw)};</script>`;
  assert.equal(core.extractYtInitialPlayerResponse(html).videoDetails.title, 'T');
  assert.equal(core.extractYtInitialPlayerResponse('<html></html>'), null);
});

await test('parsePlayerInfo builds tracks and pickCaptionTrack prefers target → English → any', () => {
  const player = {
    videoDetails: { videoId: 'dQw4w9WgXcQ', title: 'Demo' },
    playabilityStatus: { status: 'OK' },
    captions: {
      playerCaptionsTracklistRenderer: {
        captionTracks: [
          { baseUrl: 'https://yt/tt?lang=fa', languageCode: 'fa', kind: 'asr', vssId: 'a.fa', name: { simpleText: 'Persian (auto)' } },
          { baseUrl: 'https://yt/tt?lang=en', languageCode: 'en', kind: 'asr', vssId: 'a.en', name: { runs: [{ text: 'English (auto)' }] } },
          { baseUrl: 'https://yt/tt?lang=en-US', languageCode: 'en-US', vssId: '.en', name: { simpleText: 'English' } },
          { baseUrl: '', languageCode: 'xx', name: { simpleText: 'Broken' } },
          { baseUrl: 'https://yt/tt?lang=tr', languageCode: 'tr', vssId: '.tr', name: { simpleText: 'Turkish' } }
        ]
      }
    }
  };
  const info = core.parsePlayerInfo(player);
  assert.equal(info.videoId, 'dQw4w9WgXcQ');
  assert.equal(info.title, 'Demo');
  assert.equal(info.tracks.length, 4, 'track without baseUrl is dropped');
  assert.equal(info.tracks[0].isAuto, true);
  assert.equal(info.tracks[1].name, 'English (auto)');

  const fa = core.pickCaptionTrack(info.tracks, 'fa');
  assert.equal(fa.track.lang, 'fa');
  assert.equal(fa.alreadyTarget, true);
  const tr = core.pickCaptionTrack(info.tracks, 'tr');
  assert.equal(tr.track.lang, 'tr');
  assert.equal(tr.alreadyTarget, true);
  // Target French is missing → manual English wins over auto.
  const fr = core.pickCaptionTrack(info.tracks, 'fr');
  assert.equal(fr.track.lang, 'en-US');
  assert.equal(fr.alreadyTarget, false);
  // Only auto tracks left → picks auto English.
  const onlyAuto = core.pickCaptionTrack([info.tracks[0], info.tracks[1]], 'fr');
  assert.equal(onlyAuto.track.lang, 'en');
  // Other languages only → first non-auto.
  const other = core.pickCaptionTrack([info.tracks[0], info.tracks[2]], 'fr');
  assert.equal(other.track.lang, 'en-US');
  assert.equal(core.pickCaptionTrack([], 'fa'), null);
  assert.equal(core.parsePlayerInfo(null), null);
});

await test('parseJson3 joins segs, decodes entities, defaults duration and sorts', () => {
  const json3 = {
    events: [
      { tStartMs: 5000, dDurationMs: 1200, segs: [{ utf8: 'world' }, { utf8: ' &amp;' }, { utf8: ' more' }] },
      { tStartMs: 1000, dDurationMs: 0, segs: [{ utf8: ' Hello' }] },
      { tStartMs: 2000, dDurationMs: 500, segs: [{ utf8: '  ' }] },
      { tStartMs: 3000, utf8: 'utf8 fallback' }
    ]
  };
  const cues = core.parseJson3(JSON.stringify(json3));
  assert.equal(cues.length, 3);
  assert.equal(cues[0].startMs, 1000);
  assert.equal(cues[0].endMs, 2500, 'zero duration defaults to 1500ms');
  assert.equal(cues[0].text, 'Hello');
  assert.equal(cues[1].text, 'utf8 fallback');
  assert.equal(cues[2].text, 'world & more');
  assert.deepEqual(core.parseJson3('not json'), []);
  assert.deepEqual(core.parseJson3('{"events":[]}'), []);
});

await test('parseCaptionsXml handles timedtext <text> and srv3 <p> bodies', () => {
  const xml = '<?xml version="1.0"?><transcript><text start="1.5" dur="2.0">Hi &amp; <b>bye</b></text><text start="4" dur="1">Next</text></transcript>';
  const cues = core.parseCaptionsXml(xml);
  assert.equal(cues.length, 2);
  assert.equal(cues[0].startMs, 1500);
  assert.equal(cues[0].endMs, 3500);
  assert.equal(cues[0].text, 'Hi & bye');
  const srv3 = '<timedtext><body><p t="2000" d="1500"><s>Hello</s><s> there</s></p></body></timedtext>';
  const c2 = core.parseCaptionsXml(srv3);
  assert.equal(c2.length, 1);
  assert.equal(c2[0].startMs, 2000);
  assert.equal(c2[0].text, 'Hello there');
  assert.deepEqual(core.parseCaptionsBody('{"events":[{"tStartMs":0,"dDurationMs":1000,"segs":[{"utf8":"x"}]}]}').map((c) => c.text), ['x']);
  assert.deepEqual(core.parseCaptionsBody('<text start="0" dur="1">y</text>').map((c) => c.text), ['y']);
  assert.deepEqual(core.parseCaptionsBody('garbage'), []);
});

// ---- fetchYoutubeCaptions fallback chain (injected transports) --------------

const captionSrv3 = '<timedtext><body><p t="1000" d="2000"><s>Hello</s><s> world</s></p><p t="4000" d="1500">Second line</p></body></timedtext>';
const playerResponse = (tracks, { status = 'OK', reason = '', title = 'Demo Video' } = {}) => JSON.stringify({
  playabilityStatus: { status, reason },
  videoDetails: { videoId: 'dQw4w9WgXcQ', title },
  captions: tracks ? { playerCaptionsTracklistRenderer: { captionTracks: tracks } } : undefined
});
const watchPage = (json) => `<html><script>var ytInitialPlayerResponse = ${json};</script></html>`;

await test('fetchYoutubeCaptions asks InnerTube as ANDROID, skips PO-gated tracks and returns un-gated captions', async () => {
  const calls = [];
  const freeUrl = 'https://www.youtube.com/api/timedtext?v=dQw4w9WgXcQ&lang=en';
  const out = await core.fetchYoutubeCaptions('dQw4w9WgXcQ', {
    target: 'fa',
    post: async (url, body) => {
      calls.push({ type: 'post', url, body });
      assert.equal(url, core.INNERTUBE_PLAYER_URL);
      assert.equal(body.context.client.clientName, 'ANDROID');
      assert.equal(body.videoId, 'dQw4w9WgXcQ');
      return { status: 200, text: playerResponse([
        { baseUrl: '/api/timedtext?v=dQw4w9WgXcQ&lang=fa&exp=xpe', languageCode: 'fa', name: { simpleText: 'Persian' }, vssId: '.fa' },
        { baseUrl: freeUrl, languageCode: 'en', kind: 'asr', name: { runs: [{ text: 'English (auto)' }] }, vssId: 'a.en' }
      ]) };
    },
    get: async (url) => {
      calls.push({ type: 'get', url });
      // Simulate the PO-token gate: exp=xpe links answer 200 with an empty body.
      if (url.includes('exp=xpe')) return { status: 200, text: '' };
      if (url.startsWith(freeUrl)) return { status: 200, text: captionSrv3 };
      return { status: 404, text: '' };
    }
  });
  assert.equal(calls[0].type, 'post');
  assert.ok(calls.some((c) => c.type === 'get' && c.url.startsWith('https://www.youtube.com/api/timedtext')), 'relative caption URL resolved to www.youtube.com');
  assert.equal(calls.filter((c) => c.type === 'get' && c.url.includes('/watch')).length, 0, 'watch page not fetched when InnerTube answered');
  assert.equal(out.source, 'innertube');
  assert.equal(out.title, 'Demo Video');
  assert.equal(out.track.lang, 'en');
  assert.equal(out.alreadyTarget, false);
  assert.equal(out.cues.length, 2);
  assert.equal(out.cues[0].text, 'Hello world');
});

await test('fetchYoutubeCaptions returns target-language captions as alreadyTarget when the track is not gated', async () => {
  const faUrl = 'https://www.youtube.com/api/timedtext?v=dQw4w9WgXcQ&lang=fa';
  const out = await core.fetchYoutubeCaptions('dQw4w9WgXcQ', {
    target: 'fa',
    post: async () => ({ status: 200, text: playerResponse([{ baseUrl: faUrl, languageCode: 'fa', name: { simpleText: 'Persian' }, vssId: '.fa' }]) }),
    get: async (url) => {
      assert.ok(url.startsWith(faUrl), 'only the Persian track is fetched');
      return { status: 200, text: captionSrv3 };
    }
  });
  assert.equal(out.track.lang, 'fa');
  assert.equal(out.alreadyTarget, true);
  assert.equal(out.cues.length, 2);
});

await test('fetchYoutubeCaptions falls back to the watch page when the proxy cannot POST (network error)', async () => {
  const freeUrl = 'https://www.youtube.com/api/timedtext?v=dQw4w9WgXcQ&lang=en';
  const out = await core.fetchYoutubeCaptions('dQw4w9WgXcQ', {
    target: 'fa',
    post: async () => { throw new TypeError('Load failed'); },
    get: async (url) => {
      if (url.includes('/watch')) {
        return { status: 200, text: watchPage(playerResponse([{ baseUrl: freeUrl, languageCode: 'en', name: { simpleText: 'English' }, vssId: '.en' }])) };
      }
      if (url.startsWith(freeUrl)) return { status: 200, text: captionSrv3 };
      return { status: 404, text: '' };
    }
  });
  assert.equal(out.source, 'watch');
  assert.equal(out.cues.length, 2);
  assert.ok(out.attempts.some((a) => a.startsWith('innerTube:')));
});

await test('fetchYoutubeCaptions explains an outdated GET-only Worker when gated tracks come back empty', async () => {
  const gatedUrl = '/api/timedtext?v=dQw4w9WgXcQ&lang=en&exp=xpe';
  await assert.rejects(
    core.fetchYoutubeCaptions('dQw4w9WgXcQ', {
      target: 'fa',
      post: async () => ({ status: 405, text: '{"error":"Method not allowed"}' }),
      get: async (url) => {
        if (url.includes('/watch')) {
          return { status: 200, text: watchPage(playerResponse([{ baseUrl: gatedUrl, languageCode: 'en', name: { simpleText: 'English (auto)' }, kind: 'asr', vssId: 'a.en' }])) };
        }
        return { status: 200, text: '' };
      }
    }),
    (err) => err.code === 'PROXY_UPDATE_REQUIRED' && /cloudflare-worker\.js/.test(err.message)
  );
});

await test('fetchYoutubeCaptions reports a truly caption-less video, not a fetch error', async () => {
  await assert.rejects(
    core.fetchYoutubeCaptions('dQw4w9WgXcQ', {
      target: 'fa',
      post: async () => ({ status: 200, text: playerResponse([], {}) }),
      get: async () => { throw new Error('should not be called'); }
    }),
    (err) => err.code === 'NO_CAPTIONS'
  );
  await assert.rejects(
    core.fetchYoutubeCaptions('dQw4w9WgXcQ', {
      target: 'fa',
      post: async () => ({ status: 200, text: playerResponse(null, { status: 'UNPLAYABLE', reason: 'Private video' }) }),
      get: async () => { throw new Error('should not be called'); }
    }),
    (err) => err.code === 'NOT_PLAYABLE' && /Private video/.test(err.message)
  );
  await assert.rejects(
    core.fetchYoutubeCaptions('dQw4w9WgXcQ', {
      target: 'fa',
      post: async () => ({ status: 502, text: 'bad gateway' }),
      get: async () => ({ status: 502, text: 'bad gateway' })
    }),
    (err) => err.code === 'PLAYER_FAILED'
  );
});

await test('mergeCaptionCues merges short fragments, respects limits and never overlaps', () => {
  const raw = [
    { startMs: 0, endMs: 700, text: 'Hello' },
    { startMs: 700, endMs: 1400, text: 'world.' },
    { startMs: 1500, endMs: 2200, text: 'A new' },
    { startMs: 2200, endMs: 2900, text: 'sentence' },
    { startMs: 6000, endMs: 7000, text: 'Far away' },
    { startMs: 6500, endMs: 8000, text: 'overlap' }
  ];
  const cues = core.mergeCaptionCues(raw);
  assert.equal(cues[0].text, 'Hello world.');
  assert.equal(cues[0].startMs, 0);
  assert.equal(cues[0].endMs, 1400);
  assert.ok(cues[1].text.startsWith('A new'));
  // "sentence" has no sentence punctuation → merges with "A new", then breaks at gap 3100ms.
  assert.equal(cues[1].endMs, 2900);
  assert.ok(cues[2].startMs === 6000);
  for (let i = 0; i < cues.length - 1; i++) {
    assert.ok(cues[i].endMs <= cues[i + 1].startMs, 'no overlap between merged cues');
  }
  assert.deepEqual(cues.map((c, i) => c.index), cues.map((_, i) => i + 1));
  assert.match(cues[0].startRaw, /^00:00:00,000$/);
  assert.equal(core.mergeCaptionCues([]).length, 0);
});

await test('mergeCaptionCues breaks long runs at sentence end and at 6s', () => {
  const raw = [];
  let t = 0;
  for (let i = 0; i < 8; i++) {
    raw.push({ startMs: t, endMs: t + 1000, text: 'word' });
    t += 1000;
  }
  const cues = core.mergeCaptionCues(raw);
  assert.ok(cues.every((c) => c.endMs - c.startMs <= 6000), 'no merged cue over 6s');
  assert.equal(cues.length >= 2, true);
  const dot = core.mergeCaptionCues([
    { startMs: 0, endMs: 800, text: 'One.' },
    { startMs: 800, endMs: 1600, text: 'Two' }
  ]);
  assert.equal(dot[0].text, 'One.');
  assert.equal(dot[1].text, 'Two');
});

await test('parseYouTubeSearchResults parses desktop videoRenderer markup', () => {
  const data = {
    contents: {
      twoColumnSearchResultsRenderer: {
        primaryContents: {
          sectionListRenderer: {
            contents: [{
              itemSectionRenderer: {
                contents: [
                  {
                    videoRenderer: {
                      videoId: 'dQw4w9WgXcQ',
                      title: { runs: [{ text: 'First ' }, { text: 'video' }] },
                      ownerText: { runs: [{ text: 'Channel One' }] },
                      lengthText: { simpleText: '3:32' },
                      viewCountText: { simpleText: '1,234 views' },
                      thumbnail: { thumbnails: [{ url: 'https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg' }] }
                    }
                  },
                  { videoRenderer: { videoId: 'dQw4w9WgXcQ', title: { simpleText: 'Duplicate' } } },
                  { videoRenderer: { videoId: 'bad', title: { simpleText: 'Invalid id dropped' } } },
                  {
                    videoRenderer: {
                      videoId: 'abcDEF12345',
                      title: { simpleText: 'Second' },
                      longBylineText: { runs: [{ text: 'Channel Two' }] },
                      lengthText: { simpleText: '1:02:03' },
                      shortViewCountText: { simpleText: '42 views' }
                    }
                  }
                ]
              }
            }]
          }
        }
      }
    }
  };
  const html = `<html><script>var ytInitialData = ${JSON.stringify(data)};</script></html>`;
  const results = core.parseYouTubeSearchResults(html);
  assert.equal(results.length, 2);
  assert.equal(results[0].title, 'First video');
  assert.equal(results[0].channel, 'Channel One');
  assert.equal(results[0].duration, '3:32');
  assert.equal(results[0].views, '1,234 views');
  assert.equal(results[0].thumbnail, 'https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg');
  assert.equal(results[1].title, 'Second');
  assert.equal(results[1].channel, 'Channel Two');
  assert.equal(core.parseYouTubeSearchResults(html, { limit: 1 }).length, 1);
  assert.deepEqual(core.parseYouTubeSearchResults('<html>no data</html>'), []);
  assert.deepEqual(core.parseYouTubeSearchResults(''), []);
});

await test('parseYouTubeSearchResults parses mobile videoWithContextRenderer and escaped ytInitialData', () => {
  const data = {
    contents: {
      singleColumnSearchResultsRenderer: {
        primaryContents: {
          sectionListRenderer: {
            contents: [{
              itemSectionRenderer: {
                contents: [{
                  videoWithContextRenderer: {
                    headline: { runs: [{ text: 'Mobile result' }] },
                    thumbnail: { thumbnails: [{ url: 'https://i.ytimg.com/vi/OvYG0py03h0/mqdefault.jpg' }] },
                    shortBylineText: { runs: [{ text: 'Mobile Channel' }] },
                    lengthText: { runs: [{ text: '4:56' }] },
                    shortViewCountText: { runs: [{ text: '88 views' }] },
                    navigationEndpoint: { watchEndpoint: { videoId: 'OvYG0py03h0' } }
                  }
                }]
              }
            }]
          }
        }
      }
    }
  };
  const payload = JSON.stringify(data).replace(/[{}":,]/g, (c) => '\\x' + c.charCodeAt(0).toString(16).padStart(2, '0'));
  const html = `<script>var ytInitialData = '${payload}';</script>`;
  const results = core.parseYouTubeSearchResults(html);
  assert.equal(results.length, 1);
  assert.deepEqual(results[0], {
    videoId: 'OvYG0py03h0',
    title: 'Mobile result',
    channel: 'Mobile Channel',
    duration: '4:56',
    views: '88 views',
    thumbnail: 'https://i.ytimg.com/vi/OvYG0py03h0/mqdefault.jpg'
  });
});

await test('parseYouTubeSearchResults handles raw ytInitialData JSON input', () => {
  const data = { a: { videoRenderer: { videoId: 'dQw4w9WgXcQ', title: { simpleText: 'Raw JSON' } } } };
  const results = core.parseYouTubeSearchResults(JSON.stringify(data));
  assert.equal(results.length, 1);
  assert.equal(results[0].title, 'Raw JSON');
});

await test('findActiveCue finds the right cue and gaps return -1', () => {
  const cues = [
    { startMs: 0, endMs: 1000, text: 'a' },
    { startMs: 2000, endMs: 3000, text: 'b' },
    { startMs: 3000, endMs: 4500, text: 'c' }
  ];
  assert.equal(core.findActiveCue(cues, 0.5), 0);
  assert.equal(core.findActiveCue(cues, 1.5), -1);
  assert.equal(core.findActiveCue(cues, 2.9), 1);
  assert.equal(core.findActiveCue(cues, 3.0), 2);
  assert.equal(core.findActiveCue(cues, 9), -1);
  assert.equal(core.findActiveCue([], 1), -1);
});

await test('formatElapsed, formatDurationMs and isValidVideoId', () => {
  assert.equal(core.formatElapsed(0), '0:00');
  assert.equal(core.formatElapsed(12), '0:12');
  assert.equal(core.formatElapsed(600), '10:00');
  assert.equal(core.formatDurationMs(62000), '1:02');
  assert.equal(core.formatDurationMs(3723000), '1:02:03');
  assert.equal(core.isValidVideoId('dQw4w9WgXcQ'), true);
  assert.equal(core.isValidVideoId('short'), false);
  assert.equal(core.isValidVideoId('dQw4w9WgXc!'), false);
});

// ---------------------------------------------------------------------------
group('YouTube nocookie embed + translated transcript panel helpers');

await test('formatTranscriptTime prints MM:SS (and H:MM:SS past an hour)', () => {
  assert.equal(core.formatTranscriptTime(0), '00:00');
  assert.equal(core.formatTranscriptTime(4999), '00:04');
  assert.equal(core.formatTranscriptTime(5000), '00:05');
  assert.equal(core.formatTranscriptTime(65000), '01:05');
  assert.equal(core.formatTranscriptTime(600000), '10:00');
  assert.equal(core.formatTranscriptTime(3723000), '1:02:03');
  assert.equal(core.formatTranscriptTime(-50), '00:00');
  assert.equal(core.formatTranscriptTime(NaN), '00:00');
});

await test('buildYtEmbedUrl uses youtube-nocookie.com with playsinline, rel and origin', () => {
  assert.equal(core.YT_EMBED_HOST, 'https://www.youtube-nocookie.com');
  assert.equal(core.YT_REFERRER_POLICY, 'strict-origin-when-cross-origin');
  assert.match(core.YT_IFRAME_ALLOW, /autoplay/);
  assert.match(core.YT_IFRAME_ALLOW, /encrypted-media/);
  assert.match(core.YT_IFRAME_ALLOW, /web-share/);
  const url = core.buildYtEmbedUrl('dQw4w9WgXcQ', { origin: 'https://aras72.github.io' });
  assert.ok(url.startsWith('https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ?'));
  assert.doesNotMatch(url, /youtube\.com\/embed/);
  const parsed = new URL(url);
  assert.equal(parsed.origin, 'https://www.youtube-nocookie.com');
  assert.equal(parsed.searchParams.get('playsinline'), '1');
  assert.equal(parsed.searchParams.get('rel'), '0');
  assert.equal(parsed.searchParams.get('origin'), 'https://aras72.github.io');
  const bare = new URL(core.buildYtEmbedUrl('dQw4w9WgXcQ'));
  assert.equal(bare.searchParams.has('origin'), false);
  assert.equal(core.buildYtEmbedUrl('short'), '');
  assert.equal(core.buildYtEmbedUrl(''), '');
  assert.equal(core.buildYtEmbedUrl('dQw4w9WgXc!'), '');
});

await test('buildTranscriptEntries formats timestamps, translation and subtle original lines', () => {
  const cues = [
    { startMs: 1500, endMs: 3000, text: 'Hello <i>there</i>', translation: 'سلام' },
    { startMs: 61000, endMs: 63000, text: 'Untranslated &amp; line', translation: null },
    { startMs: 125000, endMs: 127000, text: 'Same', translation: 'Same' }
  ];
  const fa = core.buildTranscriptEntries(cues, { lang: 'fa' });
  assert.equal(fa.length, 3);
  assert.deepEqual(fa[0], {
    index: 0, seconds: 1.5, time: '00:01', text: 'سلام', original: 'Hello there', translated: true, rtl: true
  });
  assert.deepEqual(fa[1], {
    index: 1, seconds: 61, time: '01:01', text: 'Untranslated & line', original: '', translated: false, rtl: false
  });
  assert.equal(fa[2].text, 'Same');
  assert.equal(fa[2].original, '');
  assert.equal(fa[2].translated, false);
  const en = core.buildTranscriptEntries(cues, { lang: 'en' });
  assert.equal(en[0].rtl, false);
  assert.deepEqual(core.buildTranscriptEntries(null), []);
});

await test('ytEmbedErrorMessage explains embed blocks calmly and points to the transcript + Open in YouTube', () => {
  for (const code of [101, 150, 152, 153, 100, 2, 5, '150']) {
    const msg = core.ytEmbedErrorMessage(code);
    assert.match(msg, /Open in YouTube/);
    assert.match(msg, /translated transcript is right below/);
  }
  assert.match(core.ytEmbedErrorMessage(101), /does not allow/i);
  assert.match(core.ytEmbedErrorMessage(150), /does not allow/i);
  assert.match(core.ytEmbedErrorMessage(152), /VPN/i);
  assert.match(core.ytEmbedErrorMessage(153), /VPN/i);
  assert.equal(core.ytEmbedErrorMessage(0), '');
  assert.equal(core.ytEmbedErrorMessage(NaN), '');
});

// ---------------------------------------------------------------------------
group('iOS-safe speech recognition');

await test('detectIOS recognizes iPhone, iPad, iPod and iPadOS desktop-mode UA', () => {
  assert.equal(core.detectIOS({ userAgent: 'Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Mobile/15E148 Safari/604.1', platform: 'iPhone', maxTouchPoints: 5 }), true);
  assert.equal(core.detectIOS({ userAgent: 'Mozilla/5.0 (iPad; CPU OS 16_6 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/16.6 Mobile/15E148 Safari/604.1', platform: 'iPad', maxTouchPoints: 5 }), true);
  assert.equal(core.detectIOS({ userAgent: 'Mozilla/5.0 (iPod touch; CPU iPhone OS 15_0 like Mac OS X)', platform: 'iPod', maxTouchPoints: 5 }), true);
  assert.equal(core.detectIOS({ userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Safari/605.1.15', platform: 'MacIntel', maxTouchPoints: 5 }), true);
  assert.equal(core.detectIOS({ userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Safari/537.36', platform: 'Win32', maxTouchPoints: 0 }), false);
  assert.equal(core.detectIOS({ userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Safari/605.1.15', platform: 'MacIntel', maxTouchPoints: 0 }), false);
  assert.equal(core.detectIOS({}), false);
});

await test('shouldAutoRestartSpeech never restarts on iOS and never after permission errors', () => {
  assert.equal(core.shouldAutoRestartSpeech({ isIOS: true, listening: true, mode: 'speech', error: '' }), false);
  assert.equal(core.shouldAutoRestartSpeech({ isIOS: true, listening: true, mode: 'speech', error: 'no-speech' }), false);
  assert.equal(core.shouldAutoRestartSpeech({ isIOS: true, listening: true, mode: 'speech', error: 'aborted' }), false);
  assert.equal(core.shouldAutoRestartSpeech({ isIOS: true, listening: true, mode: 'speech', error: 'not-allowed' }), false);
  assert.equal(core.shouldAutoRestartSpeech({ isIOS: true, listening: true, mode: 'speech', error: 'service-not-allowed' }), false);
  assert.equal(core.shouldAutoRestartSpeech({ isIOS: false, listening: true, mode: 'speech', error: 'not-allowed' }), false);
  assert.equal(core.shouldAutoRestartSpeech({ isIOS: false, listening: true, mode: 'speech', error: 'service-not-allowed' }), false);
  assert.equal(core.shouldAutoRestartSpeech({ isIOS: false, listening: true, mode: 'speech', error: 'aborted' }), false);
  // Desktop continuous dictation still restarts across ordinary pauses:
  assert.equal(core.shouldAutoRestartSpeech({ isIOS: false, listening: true, mode: 'speech', error: '' }), true);
  assert.equal(core.shouldAutoRestartSpeech({ isIOS: false, listening: true, mode: 'speech', error: 'no-speech' }), true);
  // Stopped sessions and the Gemini recorder never restart speech recognition:
  assert.equal(core.shouldAutoRestartSpeech({ isIOS: false, listening: false, mode: 'speech', error: '' }), false);
  assert.equal(core.shouldAutoRestartSpeech({ isIOS: false, listening: true, mode: 'gemini', error: '' }), false);
});

await test('classifySpeechError distinguishes permission, network and silence', () => {
  assert.equal(core.classifySpeechError('not-allowed'), 'permission');
  assert.equal(core.classifySpeechError('service-not-allowed'), 'permission');
  assert.equal(core.classifySpeechError('network'), 'network');
  assert.equal(core.classifySpeechError('no-speech'), 'silent');
  assert.equal(core.classifySpeechError('aborted'), 'silent');
  assert.equal(core.classifySpeechError('language-not-supported'), 'other');
  assert.equal(core.classifySpeechError(''), 'other');
});

await test('chooseSpeechEngine prefers Gemini on iOS when a key is saved', () => {
  assert.equal(core.chooseSpeechEngine({ isIOS: true, hasSR: true, hasGeminiKey: true }), 'gemini');
  assert.equal(core.chooseSpeechEngine({ isIOS: true, hasSR: true, hasGeminiKey: false }), 'speech');
  assert.equal(core.chooseSpeechEngine({ isIOS: true, hasSR: false, hasGeminiKey: true }), 'gemini');
  assert.equal(core.chooseSpeechEngine({ isIOS: true, hasSR: false, hasGeminiKey: false }), '');
  assert.equal(core.chooseSpeechEngine({ isIOS: false, hasSR: true, hasGeminiKey: true }), 'speech');
  assert.equal(core.chooseSpeechEngine({ isIOS: false, hasSR: false, hasGeminiKey: true }), 'gemini');
  // Explicit one-tap switch wins when that engine is available:
  assert.equal(core.chooseSpeechEngine({ isIOS: true, hasSR: true, hasGeminiKey: true, preference: 'speech' }), 'speech');
  assert.equal(core.chooseSpeechEngine({ isIOS: false, hasSR: true, hasGeminiKey: true, preference: 'gemini' }), 'gemini');
  // A preference for an unavailable engine falls back to automatic choice:
  assert.equal(core.chooseSpeechEngine({ isIOS: true, hasSR: true, hasGeminiKey: false, preference: 'gemini' }), 'speech');
  assert.equal(core.chooseSpeechEngine({ isIOS: false, hasSR: false, hasGeminiKey: true, preference: 'speech' }), 'gemini');
});

await test('app.js wires the iOS-safe speech rules and permission wording', () => {
  const app = readFileSync(join(webRoot, 'js', 'app.js'), 'utf8');
  assert.match(app, /const IS_IOS = detectIOS\(navigator\)/);
  assert.match(app, /r\.continuous = !IS_IOS;/);
  assert.match(app, /shouldAutoRestartSpeech\(\{ isIOS: IS_IOS/);
  assert.match(app, /Website Settings → Microphone → Allow/);
  assert.match(app, /General → Keyboard → Enable Dictation/);
  assert.match(app, /chooseSpeechEngine\(/);
  // The old unconditional restart loop must be gone:
  assert.doesNotMatch(app, /r\.onend = \(\) => \{\s*if \(!listening \|\| listenMode !== 'speech'\) return;\s*restartRecognition\(\);/);
  // restartRecognition itself is guarded against iOS:
  assert.match(app, /function restartRecognition\(\) \{\s*if \(!listening \|\| listenMode !== 'speech' \|\| IS_IOS\) return;/);
  // Silence / abort just end the session; permission errors stop in onerror:
  assert.match(app, /if \(err === 'no-speech' \|\| err === 'aborted'\) return;/);
  assert.match(app, /if \(kind === 'permission'\)/);
});

// ---------------------------------------------------------------------------
group('Cloudflare YouTube proxy worker');

await test('validateTarget allows only exact YouTube hosts over http(s)', () => {
  for (const host of worker.ALLOWED_HOSTS) {
    const res = worker.validateTarget(`https://${host}/watch?v=dQw4w9WgXcQ`);
    assert.equal(res.ok, true, `should allow ${host}`);
    assert.equal(res.target.hostname, host);
  }
  for (const host of ['youtube.com', 'www.youtube.com', 'm.youtube.com', 'music.youtube.com', 'youtu.be', 'i.ytimg.com']) {
    assert.equal(worker.validateTarget(`https://${host}/`).ok, true, `allowlisted host ${host}`);
  }
  const http = worker.validateTarget('http://www.youtube.com/results?search_query=test');
  assert.equal(http.ok, true);
  assert.equal(http.target.protocol, 'https:');
});

await test('validateTarget rejects foreign hosts, loopback, lookalikes, credentials and bad URLs', () => {
  for (const url of [
    'https://example.com/',
    'http://localhost:8080/',
    'http://127.0.0.1/',
    'https://evil-youtube.com/',
    'https://youtube.com.evil.com/',
    'https://sub.youtube.com/',
    'https://www.youtube.com@evil.com/',
    'https://www.youtube.com:8443/',
    'ftp://www.youtube.com/',
    'javascript:alert(1)',
    'not a url'
  ]) {
    assert.equal(worker.validateTarget(url).ok, false, `should reject ${url}`);
  }
  assert.equal(worker.validateTarget('https://example.com/').status, 403);
  assert.equal(worker.validateTarget('http://localhost/').status, 403);
  assert.equal(worker.validateTarget('http://127.0.0.1/').status, 403);
  assert.equal(worker.validateTarget('').status, 400);
  assert.equal(worker.validateTarget('not a url').status, 400);
  assert.equal(worker.validateTarget('ftp://www.youtube.com/').status, 400);
});

await test('OPTIONS preflight answers 204 with CORS locked to https://aras72.github.io', async () => {
  const req = new Request('https://nava-yt.example.workers.dev/?url=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3DdQw4w9WgXcQ', {
    method: 'OPTIONS',
    headers: { Origin: 'https://aras72.github.io', 'Access-Control-Request-Method': 'GET' }
  });
  let calls = 0;
  const res = await worker.handleRequest(req, {}, { fetchImpl: () => { calls++; return new Response('x'); } });
  assert.equal(res.status, 204);
  assert.equal(calls, 0);
  assert.equal(res.headers.get('access-control-allow-origin'), 'https://aras72.github.io');
  assert.match(res.headers.get('access-control-allow-methods'), /GET/);
  assert.match(res.headers.get('access-control-allow-methods'), /OPTIONS/);
  assert.match(res.headers.get('access-control-allow-headers'), /Range/);
  assert.equal(res.headers.get('vary'), 'Origin');
  assert.equal(res.body, null);
});

await test('CORS never grants an unknown origin; ALLOWED_ORIGIN env can override', async () => {
  const fetchImpl = () => { throw new Error('must not fetch'); };
  const evil = new Request('https://nava-yt.example.workers.dev/?url=https%3A%2F%2Fexample.com%2F', { headers: { Origin: 'https://evil.example' } });
  const res = await worker.handleRequest(evil, {}, { fetchImpl });
  assert.equal(res.status, 403);
  assert.notEqual(res.headers.get('access-control-allow-origin'), 'https://evil.example');
  assert.equal(res.headers.get('access-control-allow-origin'), 'https://aras72.github.io');

  const local = new Request('https://nava-yt.example.workers.dev/?url=https%3A%2F%2Fexample.com%2F', { headers: { Origin: 'http://localhost:8080' } });
  const res2 = await worker.handleRequest(local, { ALLOWED_ORIGIN: 'http://localhost:8080, https://aras72.github.io' }, { fetchImpl });
  assert.equal(res2.status, 403);
  assert.equal(res2.headers.get('access-control-allow-origin'), 'http://localhost:8080');
});

await test('GET proxies an allowed YouTube target with browser-like headers and clean response headers', async () => {
  const calls = [];
  const target = 'https://www.youtube.com/watch?v=dQw4w9WgXcQ&hl=en';
  const req = new Request(`https://nava-yt.example.workers.dev/?url=${encodeURIComponent(target)}`, {
    headers: {
      Origin: 'https://aras72.github.io',
      Range: 'bytes=0-99',
      Cookie: 'secret=1',
      Authorization: 'Bearer nope',
      'X-Forwarded-For': '1.2.3.4'
    }
  });
  const fetchImpl = async (url, init) => {
    calls.push({ url, init });
    return new Response('<!doctype html><html>ytInitialPlayerResponse</html>', {
      status: 200,
      headers: {
        'content-type': 'text/html; charset=utf-8',
        'content-length': '999',
        'content-encoding': 'gzip',
        'connection': 'keep-alive',
        'set-cookie': 'PREF=abc; Path=/',
        'access-control-allow-origin': '*',
        'cache-control': 'private, max-age=0',
        'x-yt-extra': 'keep-me'
      }
    });
  };
  const res = await worker.handleRequest(req, {}, { fetchImpl });
  assert.equal(res.status, 200);
  assert.equal(calls.length, 1);
  assert.equal(calls[0].url, target);
  assert.equal(calls[0].init.method, 'GET');
  assert.equal(calls[0].init.redirect, 'follow');
  const sent = calls[0].init.headers;
  assert.match(sent.get('user-agent'), /Mozilla\/5\.0 .*iPhone.*Safari/);
  assert.match(sent.get('accept-language'), /en-US/);
  assert.equal(sent.get('range'), 'bytes=0-99');
  assert.equal(sent.get('cookie'), null);
  assert.equal(sent.get('authorization'), null);
  assert.equal(sent.get('x-forwarded-for'), null);

  assert.equal(res.headers.get('content-type'), 'text/html; charset=utf-8');
  assert.equal(res.headers.get('access-control-allow-origin'), 'https://aras72.github.io');
  assert.equal(res.headers.get('cache-control'), 'private, max-age=0');
  assert.equal(res.headers.get('x-yt-extra'), 'keep-me');
  // Hop-by-hop headers, cookies and stale encoding/length headers are stripped:
  assert.equal(res.headers.get('connection'), null);
  assert.equal(res.headers.get('set-cookie'), null);
  assert.equal(res.headers.get('content-encoding'), null);
  assert.equal(res.headers.get('content-length'), null);
  assert.equal(await res.text(), '<!doctype html><html>ytInitialPlayerResponse</html>');
});

await test('disallowed hosts are 403 and never fetched; missing url 400; POST 405', async () => {
  let called = 0;
  const fetchImpl = () => { called++; return new Response('x'); };
  for (const target of ['https://example.com/', 'http://localhost/', 'http://127.0.0.1/', 'https://evil.com/youtube.com']) {
    const req = new Request(`https://nava-yt.example.workers.dev/?url=${encodeURIComponent(target)}`, { headers: { Origin: 'https://aras72.github.io' } });
    const res = await worker.handleRequest(req, {}, { fetchImpl });
    assert.equal(res.status, 403, target);
    assert.equal(res.headers.get('access-control-allow-origin'), 'https://aras72.github.io');
  }
  assert.equal(called, 0);

  const noUrl = await worker.handleRequest(new Request('https://nava-yt.example.workers.dev/'), {}, { fetchImpl });
  assert.equal(noUrl.status, 400);

  const post = await worker.handleRequest(new Request('https://nava-yt.example.workers.dev/?url=https%3A%2F%2Fwww.youtube.com%2F', { method: 'POST' }), {}, { fetchImpl });
  assert.equal(post.status, 405);
  assert.equal(post.headers.get('allow'), 'GET, HEAD, OPTIONS');
  assert.equal(called, 0);
});

await test('POST is relayed only to YouTube InnerTube player (JSON body, CORS POST, cookies stripped)', async () => {
  const calls = [];
  const fetchImpl = async (url, init) => {
    calls.push({ url, init });
    return new Response(JSON.stringify({ playabilityStatus: { status: 'OK' } }), {
      status: 200,
      headers: { 'content-type': 'application/json', 'set-cookie': 'a=b' }
    });
  };
  const target = 'https://www.youtube.com/youtubei/v1/player?prettyPrint=false';
  const body = JSON.stringify({ videoId: 'dQw4w9WgXcQ', context: { client: { clientName: 'ANDROID', clientVersion: '20.10.38' } } });
  const req = new Request(`https://nava-yt.example.workers.dev/?url=${encodeURIComponent(target)}`, {
    method: 'POST',
    headers: { Origin: 'https://aras72.github.io', 'Content-Type': 'text/plain' },
    body
  });
  const res = await worker.handleRequest(req, {}, { fetchImpl });
  assert.equal(res.status, 200);
  assert.equal(calls.length, 1);
  assert.equal(calls[0].url, target);
  assert.equal(calls[0].init.method, 'POST');
  assert.equal(calls[0].init.headers.get('content-type'), 'application/json');
  assert.equal(calls[0].init.body, body);
  assert.equal(res.headers.get('access-control-allow-origin'), 'https://aras72.github.io');
  assert.match(res.headers.get('access-control-allow-methods'), /POST/);
  assert.match(res.headers.get('access-control-allow-headers'), /Content-Type/);
  assert.equal(res.headers.get('set-cookie'), null, 'upstream cookies are stripped');

  for (const other of [
    'https://www.youtube.com/watch?v=x',
    'https://www.youtube.com/youtubei/v1/search',
    'https://i.ytimg.com/youtubei/v1/player'
  ]) {
    const r = await worker.handleRequest(new Request(`https://nava-yt.example.workers.dev/?url=${encodeURIComponent(other)}`, { method: 'POST', body: '{}' }), {}, { fetchImpl });
    assert.equal(r.status, 405, other);
  }
  const bad = await worker.handleRequest(new Request(`https://nava-yt.example.workers.dev/?url=${encodeURIComponent(target)}`, { method: 'POST', body: 'not json' }), {}, { fetchImpl });
  assert.equal(bad.status, 400);
  const arr = await worker.handleRequest(new Request(`https://nava-yt.example.workers.dev/?url=${encodeURIComponent(target)}`, { method: 'POST', body: '[1,2]' }), {}, { fetchImpl });
  assert.equal(arr.status, 400);
  const big = await worker.handleRequest(new Request(`https://nava-yt.example.workers.dev/?url=${encodeURIComponent(target)}`, { method: 'POST', body: JSON.stringify({ x: 'a'.repeat(worker.MAX_POST_BODY_BYTES + 10) }) }), {}, { fetchImpl });
  assert.equal(big.status, 413);
  assert.equal(calls.length, 1, 'rejected POSTs never reach upstream');
  assert.equal(worker.isPostAllowed(new URL(target)), true);
  assert.equal(worker.isPostAllowed(new URL('https://www.youtube.com/youtubei/v1/search')), false);
  assert.equal(worker.isPostAllowed(new URL('https://evil.com/youtubei/v1/player')), false);
  const pre = await worker.handleRequest(new Request('https://nava-yt.example.workers.dev/?url=x', { method: 'OPTIONS', headers: { Origin: 'https://aras72.github.io' } }), {}, {});
  assert.equal(pre.status, 204);
  assert.match(pre.headers.get('access-control-allow-methods'), /POST/);
});

await test('HEAD returns headers without a body; upstream failures become 502', async () => {
  const calls = [];
  const headReq = new Request('https://nava-yt.example.workers.dev/?url=https%3A%2F%2Fm.youtube.com%2F', { method: 'HEAD', headers: { Origin: 'https://aras72.github.io' } });
  const headRes = await worker.handleRequest(headReq, {}, {
    fetchImpl: async (url, init) => {
      calls.push({ url, init });
      return new Response('ignored', { status: 200, headers: { 'content-type': 'text/html' } });
    }
  });
  assert.equal(headRes.status, 200);
  assert.equal(calls[0].init.method, 'HEAD');
  assert.equal(headRes.body, null);
  assert.equal(headRes.headers.get('access-control-allow-origin'), 'https://aras72.github.io');

  const badReq = new Request('https://nava-yt.example.workers.dev/?url=https%3A%2F%2Fwww.youtube.com%2F', { headers: { Origin: 'https://aras72.github.io' } });
  const badRes = await worker.handleRequest(badReq, {}, { fetchImpl: async () => { throw new Error('network down'); } });
  assert.equal(badRes.status, 502);
  assert.equal(badRes.headers.get('access-control-allow-origin'), 'https://aras72.github.io');
});

await test('default export is a Cloudflare Worker fetch handler and applyProxy round-trips ?url=', async () => {
  assert.equal(typeof worker.default.fetch, 'function');
  const proxy = 'https://nava-yt.me.workers.dev/?url=';
  const target = 'https://www.youtube.com/results?search_query=poem&hl=en';
  const proxied = core.applyProxy(proxy, target);
  const parsed = new URL(proxied);
  assert.equal(parsed.origin, 'https://nava-yt.me.workers.dev');
  const check = worker.validateTarget(parsed.searchParams.get('url'));
  assert.equal(check.ok, true);
  assert.equal(check.target.toString(), new URL(target).toString());

  const calls = [];
  const originalFetch = globalThis.fetch;
  globalThis.fetch = async (url, init) => {
    calls.push({ url, init });
    return new Response('ok', { status: 200, headers: { 'content-type': 'text/html' } });
  };
  try {
    const res = await worker.default.fetch(new Request(proxied, { headers: { Origin: 'https://aras72.github.io' } }), {});
    assert.equal(res.status, 200);
    assert.equal(calls.length, 1);
    assert.equal(calls[0].url, target);
    assert.equal(res.headers.get('access-control-allow-origin'), 'https://aras72.github.io');
  } finally {
    globalThis.fetch = originalFetch;
  }
});

// ---------------------------------------------------------------------------
group('PWA assets');

await test('manifest.webmanifest is valid and points at existing icons', () => {
  const raw = readFileSync(join(webRoot, 'manifest.webmanifest'), 'utf8');
  const m = JSON.parse(raw);
  assert.match(m.name, /Nava/);
  assert.equal(m.short_name, 'Nava');
  assert.equal(m.display, 'standalone');
  assert.equal(m.background_color, '#0B0C0E');
  assert.equal(m.theme_color, '#0B0C0E');
  assert.ok(Array.isArray(m.icons) && m.icons.length >= 3);
  for (const icon of m.icons) {
    const p = join(webRoot, icon.src.replace(/^\.\//, '').split('?')[0]);
    assert.ok(existsSync(p), `icon exists: ${icon.src}`);
    assert.ok(icon.sizes && icon.type === 'image/png');
    assert.equal(icon.purpose, icon.purpose === 'maskable' ? 'maskable' : 'any', 'purpose is a single keyword, not "any maskable"');
  }
  assert.equal(m.start_url, './');
  assert.equal(m.scope, './');
});

await test('index.html wires manifest, apple meta tags, safe-area viewport and font', () => {
  const html = readFileSync(join(webRoot, 'index.html'), 'utf8');
  assert.match(html, /rel="manifest" href="\.\/manifest\.webmanifest(\?v=\d+)?"/);
  assert.match(html, /apple-mobile-web-app-capable" content="yes"/);
  assert.match(html, /apple-mobile-web-app-status-bar-style" content="black-translucent"/);
  assert.match(html, /viewport-fit=cover/);
  assert.match(html, /rel="apple-touch-icon" sizes="180x180" href="\.\/icons\/apple-touch-icon\.png\?v=\d+"/);
  assert.match(html, /Vazirmatn-Regular\.woff2/);
  assert.match(html, /theme-color" content="#0B0C0E"/);
});

await test('PWA icons are one opaque artwork set so the installed icon matches the browser icon', () => {
  const png = (name) => readFileSync(join(webRoot, 'icons', name));
  const ihdr = (buf) => ({ width: buf.readUInt32BE(16), height: buf.readUInt32BE(20), colorType: buf[25] });
  const apple = ihdr(png('apple-touch-icon.png'));
  assert.equal(apple.width, 180);
  assert.equal(apple.height, 180);
  assert.equal(apple.colorType, 2, 'apple-touch-icon is opaque RGB PNG with no alpha channel');
  for (const [file, size] of [['icon-192.png', 192], ['icon-512.png', 512], ['icon-maskable-192.png', 192], ['icon-maskable-512.png', 512]]) {
    const h = ihdr(png(file));
    assert.equal(h.width, size, file);
    assert.equal(h.height, size, file);
    assert.equal(h.colorType, 2, `${file} is opaque RGB (no transparency)`);
  }
  assert.ok(png('icon-512.png').equals(png('icon-maskable-512.png')), 'maskable 512 uses the same artwork as any 512');
  assert.ok(png('icon-192.png').equals(png('icon-maskable-192.png')), 'maskable 192 uses the same artwork as any 192');
  const manifest = JSON.parse(readFileSync(join(webRoot, 'manifest.webmanifest'), 'utf8'));
  assert.ok(manifest.icons.some((i) => i.purpose === 'any' && i.sizes === '512x512'));
  assert.ok(manifest.icons.some((i) => i.purpose === 'maskable' && i.sizes === '512x512'));
  assert.ok(manifest.icons.some((i) => i.purpose === 'maskable' && i.sizes === '192x192'));
  for (const icon of manifest.icons) assert.match(icon.src, /\?v=\d+$/, `cache-busted icon URL: ${icon.src}`);
});

await test('sw.js precaches the app shell and skips cross-origin requests', () => {
  const sw = readFileSync(join(webRoot, 'sw.js'), 'utf8');
  assert.match(sw, /CACHE_NAME/);
  for (const asset of ['./index.html', './app.css', './js/app.js', './js/nava-core.js', './manifest.webmanifest']) {
    assert.ok(sw.includes(asset), `sw precache includes ${asset}`);
  }
  assert.match(sw, /request\.method !== 'GET'/);
  assert.match(sw, /url\.origin !== self\.location\.origin/);
});

await test('all files referenced by index.html exist in web/', () => {
  const html = readFileSync(join(webRoot, 'index.html'), 'utf8');
  const refs = [...html.matchAll(/(?:href|src)="(\.\/[^"#?]+)(?:\?[^"#]*)?"/g)].map((m) => m[1]);
  assert.ok(refs.length >= 5);
  for (const ref of refs) {
    const p = join(webRoot, ref.replace(/^\.\//, ''));
    assert.ok(existsSync(p), `missing referenced file: ${ref}`);
  }
});

await test('web-v2.0.3 version is wired everywhere and the service worker cache is bumped', () => {
  assert.equal(core.APP_VERSION, 'web-v2.0.3');
  const pkg = JSON.parse(readFileSync(join(webRoot, 'package.json'), 'utf8'));
  assert.equal(pkg.version, '2.0.3');
  const sw = readFileSync(join(webRoot, 'sw.js'), 'utf8');
  assert.match(sw, /const CACHE_NAME = 'nava-web-v2\.0\.3';/);
  assert.doesNotMatch(sw, /nava-web-v2\.0\.2/);
  const html = readFileSync(join(webRoot, 'index.html'), 'utf8');
  assert.match(html, /id="versionBadge"[^>]*>web-v2\.0\.3</);
  const readme = readFileSync(join(webRoot, 'README.md'), 'utf8');
  assert.match(readme, /web-v2\.0\.3/);
  assert.match(readme, /cloudflare-worker\.js/);
  // index.html exposes the engine switch and the microphone note:
  assert.match(html, /id="micEngine"/);
  assert.match(html, /Website Settings/);
  assert.match(html, /Dictation/);
  assert.ok(existsSync(join(webRoot, 'cloudflare-worker.js')));
});

await test('app.js wires the built-in default proxy, custom override and reset to default', () => {
  const app = readFileSync(join(webRoot, 'js', 'app.js'), 'utf8');
  // fresh visitors (nothing stored) resolve to the built-in default; saved overrides are validated first
  assert.match(app, /const savedProxy = normalizeProxyUrl\(store\.get\(K\.proxy, ''\)\)/);
  assert.match(app, /state\.settings\.proxyUrl = resolveProxyUrl\(savedProxy\.ok \? savedProxy\.value : ''\)/);
  // Settings Save uses the pure default/override/reset logic and persists custom overrides
  assert.match(app, /const res = normalizeProxySetting\(els\.proxyUrl\.value\)/);
  assert.match(app, /if \(res\.stored\) store\.set\(K\.proxy, res\.stored\)/);
  assert.match(app, /else store\.remove\(K\.proxy\)/);
  // Reset to default clears the override and restores the built-in URL
  assert.match(app, /els\.proxyClear\.addEventListener\('click', \(\) => \{\s*const res = normalizeProxySetting\(''\);/);
  assert.match(app, /els\.proxyUrl\.value = state\.settings\.proxyUrl/);
  // the Subtitles badge reports Ready for the built-in proxy, not a scary No proxy
  assert.match(app, /els\.proxyBadge\.textContent = ready \? \(custom \? 'Custom proxy' : 'Ready'\) : 'No proxy'/);
});

await test('app.js mounts the privacy-enhanced nocookie player, wires onError and seeks from the transcript', () => {
  const app = readFileSync(join(webRoot, 'js', 'app.js'), 'utf8');
  assert.match(app, /host: 'https:\/\/www\.youtube-nocookie\.com'/);
  assert.match(app, /playerVars: \{ playsinline: 1, rel: 0, origin: window\.location\.origin \}/);
  assert.match(app, /frame\.setAttribute\('referrerpolicy', YT_REFERRER_POLICY\)/);
  assert.match(app, /frame\.setAttribute\('allow', YT_IFRAME_ALLOW\)/);
  assert.match(app, /frame\.src = buildYtEmbedUrl\(videoId, \{ origin: window\.location\.origin \}\)/);
  assert.match(app, /onError: \(ev\) =>/);
  assert.match(app, /showYtEmbedError\(ev && ev\.data\)/);
  assert.match(app, /ytEmbedErrorMessage\(code\)/);
  assert.match(app, /ytPlayer\.seekTo\(seconds, true\)/);
  assert.match(app, /buildTranscriptEntries\(ytCues, \{ lang: ytTrLang \}\)/);
  assert.match(app, /row\.className = 'yt-cue'/);
  assert.match(app, /text\.dir = 'auto'/);
  assert.match(app, /orig\.dir = 'auto'/);
  assert.match(app, /row\.classList\.add\('is-active'\)/);
  assert.match(app, /scrollTranscriptToRow\(row\)/);
});

await test('index.html + app.css provide the fixed-height translated transcript under the player', () => {
  const html = readFileSync(join(webRoot, 'index.html'), 'utf8');
  assert.match(html, /id="ytEmbedNotice" class="yt-embed-notice"/);
  assert.match(html, /id="ytOpen"[^>]*>Open in YouTube</);
  assert.match(html, /not a bot/);
  assert.match(html, /full translated transcript is right here below/);
  assert.match(html, /id="ytTranscriptMeta"/);
  assert.match(html, /id="ytTranscript" class="yt-transcript"/);
  assert.match(html, />Translated transcript</);
  // the actions stay in the same wrap, before the transcript
  const wrap = html.slice(html.indexOf('id="ytPlayerWrap"'), html.indexOf('id="ytMessage"'));
  assert.ok(wrap.indexOf('id="ytOpen"') < wrap.indexOf('id="ytTranscript"'));
  assert.ok(wrap.indexOf('id="ytCopy"') < wrap.indexOf('id="ytTranscript"'));
  assert.ok(wrap.indexOf('id="ytDownload"') < wrap.indexOf('id="ytTranscript"'));
  const css = readFileSync(join(webRoot, 'app.css'), 'utf8');
  const transcriptCss = (css.match(/\.yt-transcript\s*\{([^}]*)\}/) || [])[1] || '';
  assert.match(transcriptCss, /max-height: 252px/);
  assert.match(transcriptCss, /overflow-y: auto/);
  assert.doesNotMatch(transcriptCss, /overflow-y: visible/);
  assert.match(css, /\.yt-cue\.is-active\s*\{/);
  assert.match(css, /\.yt-embed-notice\s*\{/);
  assert.match(css, /\.player-note\s*\{/);
});

await test('index.html presents the proxy as built in (Ready badge, Reset to default, self-host link)', () => {
  const html = readFileSync(join(webRoot, 'index.html'), 'utf8');
  assert.match(html, /id="proxyBadge"[^>]*>Ready</);
  assert.match(html, /id="proxyClear"[^>]*>Reset to default</);
  assert.match(html, /id="proxyTag"[^>]*>Built-in</);
  assert.match(html, /built-in proxy is ready/i);
  assert.match(html, /web\/cloudflare-worker\.js/);
  assert.doesNotMatch(html, /add a Proxy URL in Settings/i);
  assert.doesNotMatch(html, /No proxy/);
});

await test('v2 local engine assets are precached, wired and models stay out of the shell cache', () => {
  const sw = readFileSync(join(webRoot, 'sw.js'), 'utf8');
  for (const asset of ['./js/engine-worker.js', './js/engine-protocol.js', './js/local-engines.js', './wasm/tinyasr.wasm', './wasm/tinytranslate.wasm', './icons/icon-maskable-192.png']) {
    assert.ok(sw.includes(asset), `sw precache includes ${asset}`);
    assert.ok(existsSync(join(webRoot, asset.replace(/^\.\//, ''))), `asset exists: ${asset}`);
  }
  assert.match(sw, /MODEL_CACHE_PREFIX/);
  assert.match(sw, /startsWith\(MODEL_CACHE_PREFIX\)/);
  assert.match(sw, /url\.pathname\.includes\('\/models\/'\)\) return;/);
  const html = readFileSync(join(webRoot, 'index.html'), 'utf8');
  for (const id of ['micPrompt', 'micPromptBtn', 'trPrompt', 'trPromptBtn', 'mainModelList', 'settingsModelList']) {
    assert.match(html, new RegExp(`id="${id}"`), `index has #${id}`);
  }
  const app = readFileSync(join(webRoot, 'js', 'app.js'), 'utf8');
  assert.match(app, /new LocalEngines\(\)/);
  assert.match(app, /chain\.setLocalProvider\(localEngines\.createTranslationProvider\(\)\)/);
  assert.match(app, /hasLocal: true/);
  assert.match(app, /new StreamResampler\(/);
  assert.match(app, /localEngines\.ensureSpeech\(/);
  assert.match(app, /asr', 'asr\.recordPush'/);
  assert.match(app, /ctx = new AudioCtx\(\)/);
  assert.match(app, /new StreamResampler\(ctx\.sampleRate \|\| 48000, 16000\)/);
});

// ---------------------------------------------------------------------------
group('Local engines v2 — model catalog, language routing and resampling');

await test('model catalog lists every pack with real sizes and needed files', () => {
  const ids = core.LOCAL_PACKS.map((p) => p.id);
  assert.deepEqual(ids, ['speech-en-fa', 'speech-tr-az', 'translate-core', 'translate-en', 'translate-fa', 'translate-tr']);
  for (const pack of core.LOCAL_PACKS) {
    assert.ok(pack.bytes > 1000000, `${pack.id} has a real byte size`);
    assert.ok(pack.files.length >= 1);
    for (const f of pack.files) assert.ok(core.MODEL_FILES[f] > 0, `catalog knows ${f}`);
    assert.match(pack.size, /^\d+ MB$/);
  }
  assert.equal(core.LOCAL_PACK_BY_ID['speech-en-fa'].bytes, 30111631 + 1936861);
  assert.equal(core.LOCAL_PACK_BY_ID['translate-core'].bytes, 25417297);
  assert.equal(core.LOCAL_PACK_BY_ID['translate-fa'].bytes, 3387800 + 6999241 + 7398815);
  assert.equal(core.formatModelSize(30111631), '29 MB');
  assert.equal(core.formatModelSize(25417297), '24 MB');
  // the exact files each direction needs (core first, emb shared per language)
  assert.deepEqual(core.translateFilesForPair('en', 'fa'), ['core.ttpack.gz', 'en.ttpack.gz', 'en_in.ttpack.gz', 'fa.ttpack.gz', 'fa_out.ttpack.gz']);
  assert.deepEqual(core.translateFilesForPair('fa', 'en'), ['core.ttpack.gz', 'fa.ttpack.gz', 'fa_in.ttpack.gz', 'en.ttpack.gz', 'en_out.ttpack.gz']);
  assert.deepEqual(core.translateFilesForPair('en', 'tr'), ['core.ttpack.gz', 'en.ttpack.gz', 'en_in.ttpack.gz', 'tr.ttpack.gz', 'tr_out.ttpack.gz']);
  assert.equal(core.translatePairSize('en', 'fa'), core.MODEL_FILES['core.ttpack.gz'] + core.MODEL_FILES['en.ttpack.gz'] + core.MODEL_FILES['en_in.ttpack.gz'] + core.MODEL_FILES['fa.ttpack.gz'] + core.MODEL_FILES['fa_out.ttpack.gz']);
  assert.deepEqual(core.translatePacksForPair('en', 'fa'), ['translate-core', 'translate-en', 'translate-fa']);
  assert.deepEqual(core.translatePacksForPair('fa', 'en'), ['translate-core', 'translate-fa', 'translate-en']);
});

await test('language routing picks speech packs, Translator sources and Auto language', () => {
  assert.equal(core.resolveSpeechLang('en', 'fa-IR'), 'en');
  assert.equal(core.resolveSpeechLang('fa', 'en-US'), 'fa');
  assert.equal(core.resolveSpeechLang('auto', 'fa-IR'), 'fa');
  assert.equal(core.resolveSpeechLang('auto', 'en-US'), 'en');
  assert.equal(core.resolveSpeechLang('auto', 'tr-TR'), 'tr');
  assert.equal(core.resolveSpeechLang('auto', 'de-DE'), 'en');
  assert.equal(core.speechPackForLang('fa'), 'speech-en-fa');
  assert.equal(core.speechPackForLang('en'), 'speech-en-fa');
  assert.equal(core.speechPackForLang('tr'), 'speech-tr-az');
  assert.equal(core.speechPackForLang('auto'), 'speech-en-fa');
  assert.equal(core.detectTextLang('سلام دنیا'), 'fa');
  assert.equal(core.detectTextLang('Günaydın dostum'), 'tr');
  assert.equal(core.detectTextLang('Good morning'), 'en');
  assert.deepEqual(core.resolveTranslatePair({ from: 'auto', to: 'fa', text: 'Good morning' }), { src: 'en', tgt: 'fa' });
  assert.deepEqual(core.resolveTranslatePair({ from: 'auto', to: 'en', text: 'صبح بخیر' }), { src: 'fa', tgt: 'en' });
  assert.deepEqual(core.resolveTranslatePair({ from: 'fa', to: 'tr', text: 'whatever' }), { src: 'fa', tgt: 'tr' });
  assert.equal(core.resolveTranslatePair({ from: 'auto', to: 'none', text: 'x' }), null);
});

await test('StreamResampler converts 48k and 44.1k microphone audio to continuous 16k PCM', () => {
  const rateHz = 440;
  function sine(rate, seconds, phase0 = 0) {
    const n = Math.round(rate * seconds);
    const out = new Float32Array(n);
    for (let i = 0; i < n; i++) out[i] = Math.sin(2 * Math.PI * rateHz * (i / rate) + phase0);
    return out;
  }
  // 48 kHz → 16 kHz, fed in 4096-sample chunks
  const input48 = sine(48000, 0.5);
  const r = new core.StreamResampler(48000, 16000);
  const parts = [];
  for (let i = 0; i < input48.length; i += 4096) parts.push(r.feed(input48.subarray(i, Math.min(input48.length, i + 4096))));
  const out = core.concatFloat32(parts);
  assert.ok(Math.abs(out.length - 8000) <= 3, `48k→16k length ${out.length}`);
  assert.ok(Math.abs(out[0]) < 0.01);
  assert.ok(Math.abs(out[10] - Math.sin(2 * Math.PI * rateHz * (10 / 16000))) < 0.02);
  // continuity across chunk boundaries (no clicks): every step stays close to the sine slope
  let maxDelta = 0;
  for (let i = 1; i < out.length; i++) maxDelta = Math.max(maxDelta, Math.abs(out[i] - out[i - 1]));
  assert.ok(maxDelta < 0.2, `48k max sample delta ${maxDelta}`);
  // 44.1 kHz → 16 kHz
  const input441 = sine(44100, 0.5);
  const r2 = new core.StreamResampler(44100, 16000);
  const out2 = r2.feed(input441);
  assert.ok(Math.abs(out2.length - 8000) <= 3, `44.1k→16k length ${out2.length}`);
  assert.ok(Math.abs(out2[4000] - Math.sin(2 * Math.PI * rateHz * (4000 / 16000))) < 0.03);
  // passthrough when already 16 kHz
  const input16 = sine(16000, 0.1);
  const r3 = new core.StreamResampler(16000, 16000);
  const out3 = r3.feed(input16);
  assert.equal(out3.length, input16.length);
  assert.notEqual(out3.buffer, input16.buffer);
  assert.equal(out3[123], input16[123]);
  // pure JS one-shot helper agrees, and pcmPeak measures silence/loudness
  assert.ok(core.resampleFloat32(input48, 48000).length >= 7997);
  assert.equal(core.pcmPeak(new Float32Array(100)), 0);
  assert.ok(Math.abs(core.pcmPeak(input16) - 1) < 0.01);
  assert.equal(core.concatFloat32([new Float32Array([1, 2]), new Float32Array(0), new Float32Array([3])]).length, 3);
});

await test('decompressGzip unpacks gzip data and rejects bad input', async () => {
  const payload = new TextEncoder().encode('Nava model pack payload — سلام ');
  const gz = new Uint8Array(gzipSync(Buffer.from(payload)));
  assert.equal(gz[0], 0x1f);
  assert.equal(gz[1], 0x8b);
  const out = await proto.decompressGzip(gz);
  assert.deepEqual(Array.from(out), Array.from(payload));
  // ArrayBuffer input works too
  const out2 = await proto.decompressGzip(gz.buffer.slice(0));
  assert.deepEqual(Array.from(out2), Array.from(payload));
  await assert.rejects(() => proto.decompressGzip(new Uint8Array([1, 2, 3, 4])), /not gzip/);
  await assert.rejects(() => proto.decompressGzip(new Uint8Array(0)), /empty gzip/);
});

group('Local engines v2 — wasm ABI, gzip cache and worker protocol');

const ASR_EXPORTS = ['memory', 'nava_alloc', 'nava_free', 'nava_result_ptr', 'nava_result_len', 'nava_error_ptr', 'nava_error_len', 'nava_clear',
  'asr_version', 'asr_load', 'asr_unload', 'asr_loaded', 'asr_langs', 'asr_record_start', 'asr_record_push', 'asr_record_finish', 'asr_record_abort', 'asr_transcribe'];
const TT_EXPORTS = ['memory', 'nava_alloc', 'nava_free', 'nava_result_ptr', 'nava_result_len', 'nava_error_ptr', 'nava_error_len', 'nava_clear',
  'tt_version', 'tt_core_load', 'tt_core_unload', 'tt_core_loaded', 'tt_translator_load', 'tt_translator_unload', 'tt_translator_loaded', 'tt_pair', 'tt_translate'];

await test('compiled wasm modules are valid and export the full C ABI', async () => {
  for (const [file, names] of [['tinyasr.wasm', ASR_EXPORTS], ['tinytranslate.wasm', TT_EXPORTS]]) {
    const bytes = readFileSync(join(webRoot, 'wasm', file));
    assert.deepEqual(Array.from(bytes.subarray(0, 4)), [0x00, 0x61, 0x73, 0x6d], `${file} wasm magic`);
    const mod = await WebAssembly.compile(bytes);
    const inst = await WebAssembly.instantiate(mod, {});
    for (const name of names) {
      if (name === 'memory') assert.ok(inst.exports.memory instanceof WebAssembly.Memory, `${file} exports memory`);
      else assert.equal(typeof inst.exports[name], 'function', `${file} exports ${name}`);
    }
  }
});

await test('WasmAsr binds the tinyasr ABI and reports load errors cleanly', async () => {
  const w = await proto.WasmAsr.instantiate(readFileSync(join(webRoot, 'wasm', 'tinyasr.wasm')));
  assert.deepEqual(w.version(), { lib: 10, abi: proto.WASM_ABI_VERSION });
  assert.equal(w.loaded(), false);
  assert.deepEqual(w.langs(), []);
  assert.throws(() => w.transcribe(new Float32Array([0, 0, 0]), 'en', 0), /no model loaded/);
  assert.throws(() => w.load(new Uint8Array([1, 2, 3, 4]), new Uint8Array([5, 6])), /./);
  assert.throws(() => w.load(new Uint8Array(0), new Uint8Array(0)), /missing model bytes/);
  assert.equal(w.loaded(), false);
  // allocating + freeing round-trips through wasm memory
  const ptr = w.writeBytes(new Uint8Array([1, 2, 3, 4, 5]));
  assert.ok(ptr > 0);
  assert.deepEqual(Array.from(new Uint8Array(w.exp.memory.buffer, ptr, 5)), [1, 2, 3, 4, 5]);
  w.freeWasm(ptr, 5);
});

await test('WasmTranslate binds the tinytranslate ABI and reports load errors cleanly', async () => {
  const w = await proto.WasmTranslate.instantiate(readFileSync(join(webRoot, 'wasm', 'tinytranslate.wasm')));
  assert.deepEqual(w.version(), { lib: 3, abi: proto.WASM_ABI_VERSION });
  assert.equal(w.coreLoaded(), false);
  assert.equal(w.translatorLoaded(), false);
  assert.equal(w.pair(), '');
  assert.throws(() => w.translate('hello'), /translator is not loaded/);
  assert.throws(() => w.loadCore(new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8, 9])), /./);
  assert.throws(() => w.loadTranslator({ srcEmb: new Uint8Array(0), srcIn: new Uint8Array(1), tgtEmb: new Uint8Array(1), tgtOut: new Uint8Array(1) }), /missing language pack/);
  assert.equal(w.coreLoaded(), false);
});

await test('ModelStore downloads with byte progress, verifies gzip + size, caches and deletes', async () => {
  const gz = new Uint8Array(gzipSync(Buffer.from('fake model file')));
  const cacheMap = new Map();
  const fakeCache = {
    async match(url) { return cacheMap.get(String(url)); },
    async put(url, res) { cacheMap.set(String(url), res); },
    async delete(url) { return cacheMap.delete(String(url)); }
  };
  const requests = [];
  const store = new ModelStore({
    cachesImpl: { open: async () => fakeCache },
    fetchImpl: async (url) => { requests.push(url); return new Response(gz, { status: 200, headers: { 'content-length': String(gz.length) } }); }
  });
  assert.equal(await store.hasFile('demo.gz'), false);
  const progress = [];
  const got = await store.downloadFile('demo.gz', { onProgress: (received, total) => progress.push([received, total]) });
  assert.equal(got, gz.length);
  assert.ok(progress.length >= 1);
  assert.deepEqual(progress[progress.length - 1], [gz.length, gz.length]);
  assert.equal(await store.hasFile('demo.gz'), true);
  assert.match(requests[0], /\/models\/demo\.gz$/);
  const back = await store.getGz('demo.gz');
  assert.deepEqual(Array.from(back), Array.from(gz));
  await store.deleteFile('demo.gz');
  assert.equal(await store.hasFile('demo.gz'), false);
  assert.equal(await store.getGz('demo.gz'), null);
  // a truncated catalog file and non-gzip bytes are rejected, nothing cached
  await assert.rejects(() => store.downloadFile('en-fa.tzf.gz', {}), /incomplete download/);
  const badStore = new ModelStore({
    cachesImpl: { open: async () => fakeCache },
    fetchImpl: async () => new Response(new Uint8Array([0, 1, 2, 3]), { status: 200 })
  });
  await assert.rejects(() => badStore.downloadFile('bad.gz'), /not gzip/);
  // missing Cache Storage gives a clear error
  const noCache = new ModelStore({ cachesImpl: null, fetchImpl: async () => new Response(gz) });
  await assert.rejects(() => noCache.downloadFile('demo.gz'), /not available/);
});

await test('LocalEngines tracks pack statuses, downloads, shares VAD and deletes packs', async () => {
  const files = new Map();
  const store = {
    files,
    async hasFile(n) { return files.has(n); },
    async getGz(n) { return files.get(n) || null; },
    async deleteFile(n) { files.delete(n); },
    async requestPersistence() {},
    async downloadFile(n, { onProgress } = {}) {
      const size = core.MODEL_FILES[n] || 100;
      if (onProgress) onProgress(Math.floor(size / 2), size);
      if (onProgress) onProgress(size, size);
      files.set(n, new Uint8Array(2));
      return size;
    }
  };
  const calls = [];
  const client = { call: async (...a) => { calls.push(a); return {}; }, terminate() {}, onReset: null };
  const engines = new LocalEngines({ store, client });
  await engines.init();
  assert.equal(engines.isReady('speech-en-fa'), false);
  const seen = [];
  engines.onChange((id, st) => seen.push([id, st.state]));
  await engines.downloadPack('speech-en-fa');
  assert.equal(engines.isReady('speech-en-fa'), true);
  assert.equal(files.has('en-fa.tzf.gz'), true);
  assert.equal(files.has('silero_vad.onnx.gz'), true);
  assert.ok(seen.some(([id, st]) => id === 'speech-en-fa' && st === 'downloading'));
  assert.ok(seen.some(([id, st]) => id === 'speech-en-fa' && st === 'ready'));
  // second speech pack shares VAD: delete keeps VAD while en-fa is ready
  await engines.downloadPack('speech-tr-az');
  await engines.deletePack('speech-tr-az');
  assert.equal(engines.isReady('speech-tr-az'), false);
  assert.equal(files.has('tr-az.tzf.gz'), false);
  assert.equal(files.has('silero_vad.onnx.gz'), true);
  assert.equal(engines.isReady('speech-en-fa'), true);
  await engines.deletePack('speech-en-fa');
  assert.equal(files.has('silero_vad.onnx.gz'), false);
  // translation pair readiness
  assert.equal(engines.hasTranslatePair('en', 'fa'), false);
  assert.deepEqual(engines.missingTranslatePacks('en', 'fa'), ['translate-core', 'translate-en', 'translate-fa']);
  await engines.downloadPack('translate-core');
  await engines.downloadPack('translate-en');
  assert.equal(engines.hasTranslatePair('en', 'fa'), false);
  assert.deepEqual(engines.missingTranslatePacks('en', 'fa'), ['translate-fa']);
  assert.deepEqual(engines.missingTranslatePacks('fa', 'tr'), ['translate-fa', 'translate-tr']);
  await engines.downloadPack('translate-fa');
  assert.equal(engines.hasTranslatePair('en', 'fa'), true);
  assert.equal(engines.hasTranslatePair('fa', 'en'), true);
  assert.equal(engines.hasTranslatePair('en', 'tr'), false);
  assert.deepEqual(engines.missingTranslatePacks('en', 'tr'), ['translate-tr']);
});

await test('worker protocol runtime answers in order, serializes work and reports errors', async () => {
  const replies = [];
  let loaded = 0;
  const runtime = proto.createWorkerRuntime({
    engine: 'asr',
    loadService: async () => {
      loaded++;
      return {
        async handle(cmd, args) {
          if (cmd === 'echo') return { echo: args.v };
          if (cmd === 'slow') { await new Promise((r) => setTimeout(r, 10)); return { slow: args.v }; }
          throw new Error('boom: ' + cmd);
        }
      };
    }
  });
  runtime.post({ id: 1, engine: 'asr', cmd: 'slow', args: { v: 'a' } }, (r) => replies.push(r));
  runtime.post({ id: 2, engine: 'asr', cmd: 'echo', args: { v: 'b' } }, (r) => replies.push(r));
  runtime.post({ id: 3, engine: 'asr', cmd: 'nope' }, (r) => replies.push(r));
  runtime.post({ id: 4, engine: 'asr', cmd: 'ping' }, (r) => replies.push(r));
  runtime.post({ cmd: 'echo', args: { v: 'no-id' } }, (r) => replies.push(r)); // ignored
  await runtime.idle();
  assert.deepEqual(replies.map((r) => r.id), [1, 2, 3, 4]);
  assert.equal(replies[0].ok, true);
  assert.deepEqual(replies[0].result, { slow: 'a' });
  assert.deepEqual(replies[1].result, { echo: 'b' });
  assert.equal(replies[2].ok, false);
  assert.match(replies[2].error, /boom: nope/);
  assert.deepEqual(replies[3].result, { engine: 'asr', pong: true });
  assert.equal(loaded, 1);
});

await test('AsrService reuses one loaded pack, streams chunks and finishes', async () => {
  const log = [];
  const fake = {
    _loaded: false,
    version: () => ({ lib: 10, abi: 1 }),
    memoryBytes: () => 4321,
    loaded() { return this._loaded; },
    load(a, v) { log.push(['load', a.length, v.length]); this._loaded = true; },
    unload() { this._loaded = false; log.push(['unload']); },
    recordStart(lang, beam) { log.push(['start', lang, beam]); },
    recordPush(pcm) { log.push(['push', pcm.length]); },
    recordFinish() { log.push(['finish']); return 'hello from tinyasr'; },
    recordAbort() { log.push(['abort']); }
  };
  let instantiated = 0;
  const svc = new proto.AsrService({
    instantiate: async () => { instantiated++; return fake; },
    decompress: async (b) => new Uint8Array(b.byteLength)
  });
  const r1 = await svc.handle('asr.load', { packId: 'speech-en-fa', asrGz: new Uint8Array([1, 2, 3]).buffer, vadGz: new Uint8Array([4, 5]).buffer });
  assert.equal(r1.loaded, true);
  assert.equal(r1.reused, false);
  assert.deepEqual(log[0], ['load', 3, 2]);
  const r2 = await svc.handle('asr.load', { packId: 'speech-en-fa', asrGz: new Uint8Array(1).buffer, vadGz: new Uint8Array(1).buffer });
  assert.equal(r2.reused, true);
  assert.equal(log.filter((l) => l[0] === 'load').length, 1);
  await assert.rejects(() => svc.handle('asr.recordPush', { pcm: new Float32Array(3) }), /no active recording/);
  await svc.handle('asr.recordStart', { lang: 'fa', beam: 0 });
  await svc.handle('asr.recordPush', { pcm: new Float32Array(16000) });
  await svc.handle('asr.recordPush', { pcm: new Float32Array(800) });
  const fin = await svc.handle('asr.recordFinish');
  assert.equal(fin.text, 'hello from tinyasr');
  assert.deepEqual(log.slice(-4), [['start', 'fa', 0], ['push', 16000], ['push', 800], ['finish']]);
  const st = await svc.handle('asr.status', {});
  assert.equal(st.loaded, true);
  assert.equal(st.packId, 'speech-en-fa');
  await svc.handle('asr.unload', {});
  assert.equal((await svc.handle('asr.status', {})).loaded, false);
  assert.equal(instantiated, 1);
  // a different pack reloads the wasm model
  await svc.handle('asr.load', { packId: 'speech-tr-az', asrGz: new Uint8Array(7).buffer, vadGz: new Uint8Array(2).buffer });
  assert.deepEqual(log.filter((l) => l[0] === 'load').pop(), ['load', 7, 2]);
});

await test('TranslateService loads core once, swaps directions and translates', async () => {
  const log = [];
  const fake = {
    _core: false,
    _tr: false,
    _pair: '',
    version: () => ({ lib: 3, abi: 1 }),
    memoryBytes: () => 9999,
    coreLoaded() { return this._core; },
    translatorLoaded() { return this._tr; },
    pair() { return this._pair; },
    loadCore(b) { log.push(['core', b.length]); this._core = true; },
    loadTranslator({ srcEmb, srcIn, tgtEmb, tgtOut }) {
      log.push(['tr', srcEmb.length, srcIn.length, tgtEmb.length, tgtOut.length]);
      this._tr = true;
      this._pair = `${srcEmb[0]}>${tgtOut[0]}`;
    },
    unloadTranslator() { log.push(['unloadTr']); this._tr = false; this._pair = ''; },
    unloadCore() { log.push(['unloadCore']); this._core = false; this._tr = false; this._pair = ''; },
    translate(text, opts) { log.push(['translate', text, opts.beam, opts.isHtml]); return 'ترجمه: ' + text; }
  };
  const svc = new proto.TranslateService({
    instantiate: async () => fake,
    decompress: async (b) => { const a = new Uint8Array(b.byteLength); if (a.length) a[0] = (b && b.byteLength) || 1; return a; }
  });
  const pack = (n) => new Uint8Array(n).fill(1).buffer;
  await assert.rejects(() => svc.handle('tt.translate', { text: 'x' }), /not loaded/);
  await assert.rejects(() => svc.handle('tt.loadTranslator', { src: 'en', tgt: 'fa' }), /core is not loaded/);
  const c1 = await svc.handle('tt.loadCore', { coreGz: pack(27) });
  assert.equal(c1.coreLoaded, true);
  assert.equal(c1.reused, false);
  const c2 = await svc.handle('tt.loadCore', { coreGz: pack(27) });
  assert.equal(c2.reused, true);
  assert.equal(log.filter((l) => l[0] === 'core').length, 1);
  const t1 = await svc.handle('tt.loadTranslator', { src: 'en', tgt: 'fa', srcEmbGz: pack(3), srcInGz: pack(7), tgtEmbGz: pack(3), tgtOutGz: pack(7) });
  assert.equal(t1.pair, 'en>fa');
  assert.equal(t1.reused, false);
  const t2 = await svc.handle('tt.loadTranslator', { src: 'en', tgt: 'fa', srcEmbGz: pack(3), srcInGz: pack(7), tgtEmbGz: pack(3), tgtOutGz: pack(7) });
  assert.equal(t2.reused, true);
  assert.equal(log.filter((l) => l[0] === 'tr').length, 1);
  const tr = await svc.handle('tt.translate', { text: 'Good morning', beam: 0, isHtml: false });
  assert.equal(tr.text, 'ترجمه: Good morning');
  assert.deepEqual(log.find((l) => l[0] === 'translate'), ['translate', 'Good morning', 0, false]);
  const t3 = await svc.handle('tt.loadTranslator', { src: 'fa', tgt: 'en', srcEmbGz: pack(3), srcInGz: pack(7), tgtEmbGz: pack(3), tgtOutGz: pack(7) });
  assert.equal(t3.pair, 'fa>en');
  // the first load and the direction swap each free the previous translator slot
  assert.equal(log.filter((l) => l[0] === 'unloadTr').length, 2);
  assert.equal(log.filter((l) => l[0] === 'tr').length, 2);
  const st = await svc.handle('tt.status', {});
  assert.equal(st.coreLoaded, true);
  await svc.handle('tt.unload', {});
  assert.equal((await svc.handle('tt.status', {})).coreLoaded, false);
});

// ---------------------------------------------------------------------------
// Real-model integration tests (optional): set NAVA_WEB_MODELS_DIR to a folder with
// the .gz packs from the models-backup-2026-12 release plus jfk.wav (16 kHz mono PCM WAV).
if (process.env.NAVA_WEB_MODELS_DIR) {
  const modelsDir = process.env.NAVA_WEB_MODELS_DIR;
  group('Local engines v2 — real models in wasm (NAVA_WEB_MODELS_DIR)');
  const gz = async (f) => proto.decompressGzip(new Uint8Array(readFileSync(join(modelsDir, f))));

  await test('real tinytranslate.wasm translates EN→FA, FA→EN, EN→TR and FA→TR', async () => {
    const w = await proto.WasmTranslate.instantiate(readFileSync(join(webRoot, 'wasm', 'tinytranslate.wasm')));
    assert.deepEqual(w.version(), { lib: 3, abi: 1 });
    w.loadCore(await gz('core.ttpack.gz'));
    assert.equal(w.coreLoaded(), true);
    w.loadTranslator({ srcEmb: await gz('en.ttpack.gz'), srcIn: await gz('en_in.ttpack.gz'), tgtEmb: await gz('fa.ttpack.gz'), tgtOut: await gz('fa_out.ttpack.gz') });
    assert.equal(w.pair(), 'en>fa');
    const en2fa = w.translate('Good morning');
    assert.equal(en2fa, 'صبح بخیر');
    assert.match(w.translate('How are you today?'), /[\u0600-\u06FF]/);
    assert.match(w.translate('Where is the nearest pharmacy?'), /[\u0600-\u06FF]/);
    w.loadTranslator({ srcEmb: await gz('fa.ttpack.gz'), srcIn: await gz('fa_in.ttpack.gz'), tgtEmb: await gz('en.ttpack.gz'), tgtOut: await gz('en_out.ttpack.gz') });
    assert.equal(w.pair(), 'fa>en');
    assert.match(w.translate('صبح بخیر'), /good morning/i);
    assert.match(w.translate('حال شما چطور است؟'), /how are you/i);
    w.loadTranslator({ srcEmb: await gz('en.ttpack.gz'), srcIn: await gz('en_in.ttpack.gz'), tgtEmb: await gz('tr.ttpack.gz'), tgtOut: await gz('tr_out.ttpack.gz') });
    assert.equal(w.pair(), 'en>tr');
    const en2tr = w.translate('Good morning, my friend');
    assert.match(en2tr, /g[üu]nayd[ıi]n/i);
    w.loadTranslator({ srcEmb: await gz('tr.ttpack.gz'), srcIn: await gz('tr_in.ttpack.gz'), tgtEmb: await gz('fa.ttpack.gz'), tgtOut: await gz('fa_out.ttpack.gz') });
    assert.equal(w.pair(), 'tr>fa');
    assert.match(w.translate('Günaydın dostum'), /[\u0600-\u06FF]/);
  });

  await test('real tinyasr.wasm loads en-fa + VAD and transcribes the JFK speech sample', async () => {
    const w = await proto.WasmAsr.instantiate(readFileSync(join(webRoot, 'wasm', 'tinyasr.wasm')));
    assert.deepEqual(w.version(), { lib: 10, abi: 1 });
    w.load(await gz('en-fa.tzf.gz'), await gz('silero_vad.onnx.gz'));
    assert.equal(w.loaded(), true);
    assert.deepEqual(w.langs(), ['en', 'fa']);
    const wav = readFileSync(join(modelsDir, 'jfk.wav'));
    let off = 12;
    let data = null;
    while (off + 8 <= wav.length) {
      const id = wav.toString('ascii', off, off + 4);
      const size = wav.readUInt32LE(off + 4);
      if (id === 'data') { data = wav.subarray(off + 8, off + 8 + size); break; }
      off += 8 + size + (size & 1);
    }
    assert.ok(data && data.length > 32000, 'jfk.wav has PCM data');
    const n = Math.floor(data.length / 2);
    const pcm = new Float32Array(n);
    for (let i = 0; i < n; i++) pcm[i] = data.readInt16LE(i * 2) / 32768;
    // streaming path, as the browser feeds microphone chunks
    w.recordStart('en', 0);
    for (let i = 0; i < pcm.length; i += 16000) w.recordPush(pcm.subarray(i, Math.min(pcm.length, i + 16000)));
    const text = w.recordFinish();
    assert.match(text, /my fellow americans/i);
    assert.match(text, /ask not what your country can do for you/i);
    assert.match(text, /what you can do for your country/i);
    // one-shot path
    const text2 = w.transcribe(pcm, 'en', 0);
    assert.match(text2, /my fellow americans/i);
    // abort leaves no active transcription
    w.recordStart('en', 0);
    w.recordPush(pcm.subarray(0, 3200));
    w.recordAbort();
    assert.throws(() => w.recordFinish(), /no active transcription/);
    w.unload();
    assert.equal(w.loaded(), false);
  });
}

// ---------------------------------------------------------------------------
console.log(`\n${passed} passed, ${failed} failed`);
if (failed > 0) {
  process.exitCode = 1;
}
