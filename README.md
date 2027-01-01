# Nava Web — iPhone PWA (`web-v2.0.0`)

A static, client-side Progressive Web App version of Nava — built for iPhone / Safari and any modern browser, with **Nava's own local engines running inside the browser**. No server and no build step for the app itself: pure HTML/CSS/JS, Vazirmatn font and the Nava dark matte + silver identity.

Live app: **https://aras72.github.io/Nava/** (GitHub Pages, branch `gh-pages`)

## What is new in v2.0.0 — 100% local speech & translation

`vendor/tinyasr` (speech-to-text) and `vendor/tinytranslate` (translation) — Nava's two pure-Rust, zero-dependency engines — are compiled to WebAssembly (`wasm32-unknown-unknown`, SIMD128) and run in dedicated Web Workers in the browser:

| Wasm module | Wrapper crate | Exports | Size |
|---|---|---|---|
| `wasm/tinyasr.wasm` | `web-wasm/asr` (`nava_asr`) | `asr_load`, `asr_record_start/push/finish/abort`, `asr_transcribe`, `asr_unload`, `asr_langs`, `nava_alloc/free`, `nava_result_*`, `nava_error_*` | ~0.67 MB |
| `wasm/tinytranslate.wasm` | `web-wasm/translate` (`nava_translate`) | `tt_core_load`, `tt_translator_load`, `tt_translate`, `tt_pair`, `tt_unload`, `nava_alloc/free`, `nava_result_*`, `nava_error_*` | ~0.59 MB |

- **No Gemini key, no `webkitSpeechRecognition`.** Speech uses `getUserMedia` + `AudioContext` (resumed inside the tap gesture for iOS Safari; `ScriptProcessorNode` pulled by the graph; a streaming linear resampler converts 44.1/48 kHz microphone audio to the 16 kHz mono PCM tinyasr expects) and streams 1-second chunks to the `tinyasr` worker. The legacy Web Speech / Gemini-recording code remains available as an optional fallback if a Gemini key is saved (one-tap engine switch under the mic) but Nava Local is always the default.
- **Translation:** local `tinytranslate` is tried first whenever the needed packs are on the device (label `via Nava Local`), then the optional Gemini key, then the free online chain Google gtx → Google dict → MyMemory → Lingva. Subtitles (SRT/VTT files and YouTube captions) use the same chain, so they translate locally and offline too once the packs are downloaded.
- **Traffic light on the model card:** the mic and the Translate button open a clean one-tap prompt (with byte progress) when the required pack isn't on the device yet.
- **Persistent models (Cache Storage `nava-models-v1`):** packs are downloaded from the same origin (`./models/*.gz` on `gh-pages`, copied from the `models-backup-2026-12` release) with a real MB progress bar, exact-size + gzip verification, and stay cached on the phone across reloads and app updates (`sw.js` never touches `/models/` and keeps `nava-models-*` caches when bumping the shell cache). `navigator.storage.persist()` is requested on the first download.
- **Lazy, RAM-aware loading:** nothing is downloaded on page load; workers are created only when first used. Only one speech pack (EN/FA or TR) is loaded at a time and only one translation direction at a time; switching frees the previous one inside wasm memory. (Measured wasm memory: ~82 MiB with a speech model loaded, ~80–88 MiB for translation core + one direction.)
- **Old browsers:** `DecompressionStream('gzip')` (iOS Safari 16.4+) and WebAssembly SIMD128 (iOS Safari 16.4+) are required for the local engines; on older browsers the app explains that the local models need a newer browser and translation still falls back to the online chain.

### Model packs (`./models/…`, sizes in bytes as served)

| Pack in the UI | Files | Download |
|---|---|---|
| Speech · EN / FA | `en-fa.tzf.gz` (30,111,631) + `silero_vad.onnx.gz` (1,936,861) | 29 MB + 2 MB |
| Speech · TR / AZ (optional) | `tr-az.tzf.gz` (31,313,496) + `silero_vad.onnx.gz` (shared) | 30 MB |
| Translate · Core | `core.ttpack.gz` (25,417,297) | 24 MB |
| Translate · EN | `en.ttpack.gz` (3,379,341) + `en_in.ttpack.gz` (7,045,355) + `en_out.ttpack.gz` (7,479,962) | 17 MB |
| Translate · FA | `fa.ttpack.gz` (3,387,800) + `fa_in.ttpack.gz` (6,999,241) + `fa_out.ttpack.gz` (7,398,815) | 17 MB |
| Translate · TR | `tr.ttpack.gz` (3,386,264) + `tr_in.ttpack.gz` (6,998,549) + `tr_out.ttpack.gz` (7,404,933) | 17 MB |

A translation direction needs Core + one pack per language (EN↔FA = Core + EN + FA ≈ 58 MB). The canonical copies of all `.gz` files live in the `models-backup-2026-12` GitHub release; the `gh-pages/models/` copies are what the app fetches (same-origin, HTTPS, zero CORS issues).

## Tabs

### Main — Voice to Text, Translate & History
- Circular mic button with live pulsing state and elapsed timer (`Loading model… 0:02` → `Listening… 0:12`). No 60-second cutoff — recording up to 10 minutes.
- **Speak** language: Auto (device language: fa → Persian, tr → Turkish, otherwise English), Persian, English, Turkish. `tr` uses the Speech · TR / AZ pack.
- On stop the recording is transcribed on-device by tinyasr (`Transcribing…`), committed to the transcript and saved to history; the translation runs immediately with the selected target (local tinytranslate when its packs are ready, otherwise the online chain).
- One-tap **Copy** for transcript and translation with "Copied ✓" feedback.
- **History** (localStorage, max 100 items): copy, re-translate, delete one, clear all (two-tap confirm).
- **Local models** card: each pack shows its real size, status (`Not downloaded` / `Downloading 42%` / `Ready on device` / `Failed — tap Retry`), one-tap **Download** and **Delete**.

### Subtitles
- Target language selector applies to both YouTube and subtitle files.
- **YouTube**: paste a YouTube link (or an 11-char video id) or type a search query. A CORS-enabled GET proxy must be configured in Settings — browser requests to YouTube are blocked by CORS. Through the proxy it fetches the watch page (`ytInitialPlayerResponse`), picks the target-language track (else manual English → auto English → any), merges rolling fragments into ~1.8–6 s cues, translates them (local tinytranslate when its packs are ready, else online chain), shows a synced player with a translated caption overlay, and offers **Copy all** / **Download .srt**.
- **Subtitle file**: upload / drop a `.srt` or `.vtt`, or paste raw text. Parses cues (timestamps preserved losslessly for SRT), translates in batches with a live progress bar (cancel supported), previews original + translation in a fixed-height internally scrollable box with search/jump between matches, and offers **Copy all** / **Download .srt**.

### Settings
- **Local models** card (same packs, statuses and Download/Delete buttons as Main).
- Optional **Gemini API key** (not needed — only an extra online fallback; stored only in this browser's localStorage; show/hide, Save, Test, Clear).
- Optional **YouTube proxy URL** (Save, Test against `youtube.com/robots.txt`, Clear). Supported forms:
  - `https://proxy.example/?url={url}` — `{url}` is replaced with `encodeURIComponent(target)`
  - `https://proxy.example/fetch?raw={raw}` — `{raw}` is replaced with the raw target URL
  - `https://proxy.example/fetch?u=` or `https://proxy.example/` — encoded target appended
  - `https://proxy.example` — `?url=<encoded target>` appended
  - `https://<worker>.<subdomain>.workers.dev/?url=` — the Cloudflare Worker below (ends with `=`)
- **Microphone on iPhone** note: first-tap Allow, Website Settings → Microphone → Allow (Dictation is not needed for the local engine).
- **Add to Home Screen** guide (Safari Share → Add to Home Screen → Add) and the install prompt when the browser offers it.
- Version badge `web-v2.0.0` and link to the [Nava repository](https://github.com/Aras72/Nava).

## Building the wasm modules

Requires Rust with the `wasm32-unknown-unknown` target (`rustup target add wasm32-unknown-unknown`).

```bash
bash web-wasm/build.sh
# → web/wasm/tinyasr.wasm and web/wasm/tinytranslate.wasm
```

The script builds the `web-wasm` cargo workspace (`asr` + `translate` wrapper crates, no wasm-bindgen, `-C target-feature=+simd128`, LTO, panic=abort, strip) and copies the two `.wasm` files into `web/wasm/`. The wrapper sources and ABI are documented at the top of `web-wasm/asr/src/lib.rs` and `web-wasm/translate/src/lib.rs`.

## Publishing the model packs to gh-pages

`gh-pages` mirrors the contents of `web/` (flat, plus the empty `.nojekyll`) and adds `models/*.gz`:

```bash
# from a clean checkout with the web/ files copied to the gh-pages root
mkdir -p models
cp <models-backup-2026-12>.gz files here   # core, en/en_in/en_out, fa/fa_in/fa_out, tr/tr_in/tr_out, en-fa.tzf, tr-az.tzf, silero_vad.onnx
```

## YouTube proxy — free Cloudflare Worker (2 minutes)

`cloudflare-worker.js` in this folder is a ready-to-deploy Cloudflare Worker that lets Nava Web read YouTube pages and captions from Safari on iPhone:

1. Open **https://dash.cloudflare.com** → **Workers & Pages** → **Create** → **Create Worker**, name it (e.g. `nava-yt`), and click **Deploy**.
2. Click **Edit code**, delete the sample, paste the **entire contents of `cloudflare-worker.js`**, and click **Deploy**.
3. Copy your Worker URL (`https://nava-yt.<your-subdomain>.workers.dev`) and open Nava → **Settings** → **YouTube proxy URL**. Paste the URL followed by `?url=` — e.g.
   `https://nava-yt.<your-subdomain>.workers.dev/?url=`
4. Tap **Save**, then **Test**: it should say “Reachable ✓ — YouTube responded through the proxy.” Now YouTube links and search work in the Subtitles tab.

The Worker is locked down, not an open proxy: it only fetches exact hosts `youtube.com`, `www.youtube.com`, `m.youtube.com`, `music.youtube.com`, `youtu.be` and `i.ytimg.com` (everything else → HTTP 403), only accepts `GET` / `HEAD` / `OPTIONS`, sends a realistic iPhone Safari `User-Agent` and `Accept-Language`, strips hop-by-hop headers, and grants CORS only to `https://aras72.github.io`. To test from another origin, add an `ALLOWED_ORIGIN` environment variable (comma-separated list) in the Worker's settings.

## PWA details
- `manifest.webmanifest` (standalone, `#0B0C0E` theme, 192/512 icons + maskable 512), `apple-touch-icon` (180), `apple-mobile-web-app-capable`, `black-translucent` status bar, `viewport-fit=cover` with `env(safe-area-inset-*)` insets.
- `sw.js` caches the app shell, the wasm modules and the worker scripts (`nava-web-v2.0.0` cache — bumping the version is what makes an installed iPhone PWA pick up an update); navigations are network-first with offline fallback to the cached shell. Cross-origin requests (translations, proxy, thumbnails) are never cached, `/models/` requests are left to `ModelStore`, and old `nava-models-*` caches survive app updates.
- Layout is locked to `100dvh` with a fixed bottom tab bar; every tab scrolls internally and never stretches the page.
- Vazirmatn (Regular/Medium/SemiBold) is bundled locally as WOFF2 (~50 KB each).

## Tests

```bash
# Node 18+ — zero dependencies (DecompressionStream + WebAssembly are built into Node)
node web/tests/run_tests.mjs

# With real model packs (extra integration group): a folder holding the .gz packs
# from models-backup-2026-12 plus jfk.wav (16 kHz mono PCM sample)
NAVA_WEB_MODELS_DIR=/path/to/models node web/tests/run_tests.mjs
```

The suite covers SRT/VTT parsing and serialization, timestamp preservation, cue batching, line-splitting fallback, all provider parsers and the translation chain (Gemini cooldown, provider fallback/remembering, local provider first), Gemini audio requests, YouTube link classification, proxy URL forms, watch-page/search-page JSON extraction, caption parsing/merging, active-cue lookup, iOS-safe speech rules, the Cloudflare Worker allowlist/CORS/header rules, PWA asset/version wiring, and the v2 local engines: model catalog + sizes, speech/translation language routing, the 48k/44.1k → 16k streaming resampler, gzip decompression, wasm module ABI exports and version words, `ModelStore` download/progress/size-verification/caching/deletion, `LocalEngines` status transitions and shared-VAD handling, the worker protocol runtime/services, and (with `NAVA_WEB_MODELS_DIR`) real tinytranslate EN→FA/FA→EN/EN→TR/TR→FA translations and real tinyasr transcription of `jfk.wav` inside WebAssembly.
