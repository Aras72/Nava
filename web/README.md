# Nava Web — iPhone PWA (`web-v2.0.3`)

A static, client-side Progressive Web App version of Nava — built for iPhone / Safari and any modern browser, with **Nava's own local engines running inside the browser**. No server and no build step for the app itself: pure HTML/CSS/JS, Vazirmatn font and the Nava dark matte + silver identity.

Live app: **https://aras72.github.io/Nava/** (GitHub Pages, branch `gh-pages`)

## What is new in v2.0.3 — translated transcript under the player + privacy-enhanced embed

- **Full translated transcript under the video.** Inside the player card, right below **Open in YouTube**, **Copy all** and **Download .srt**, a fixed-height (`max-height: 252px`, `overflow-y: auto`) internally scrollable panel lists every cue: its `MM:SS` timestamp, the translated line in Vazirmatn with `dir="auto"` (RTL-aware for Persian) and the cleaned original line in smaller muted text underneath. Tapping a line calls `ytPlayer.seekTo(seconds, true)` to jump there; while the embedded player plays, the active cue row is highlighted and kept in view inside the panel. The tab never grows past its `100dvh` lock.
- **Privacy-enhanced embed (`youtube-nocookie.com`).** `YT.Player` now mounts with `host: 'https://www.youtube-nocookie.com'` and `playerVars: { playsinline: 1, rel: 0, origin: window.location.origin }`; both the API-created iframe and the plain fallback iframe carry `referrerpolicy="strict-origin-when-cross-origin"` and `allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share"`.
- **Calm handling of a YouTube “not a bot” / embed block.** `onError` catches embed error codes (`101`/`150` embedding disabled, `152`/`153` request or referrer refused — the usual shared-VPN case, `100`, `2`, `5`) and shows a calm overlay message inside the player that points to **Open in YouTube** and to the translated transcript right below. A short note under the player says the same up front: if YouTube shows a “not a bot” check on a VPN, tap **Open in YouTube** — the full translated transcript is right here below.
- Pure helpers in `js/nava-core.js` (`buildYtEmbedUrl`, `ytEmbedErrorMessage`, `formatTranscriptTime`, `buildTranscriptEntries`, plus `YT_EMBED_HOST`, `YT_IFRAME_ALLOW`, `YT_REFERRER_POLICY`) are covered by new unit tests. Version `web-v2.0.3`, service-worker cache `nava-web-v2.0.3`. No Cloudflare Worker change or redeploy; `DEFAULT_PROXY_URL`, the 13 `gh-pages/models/*.gz` packs and all icons are untouched.

## What is new in v2.0.2 — YouTube proxy built in (zero setup)

- **YouTube works out of the box.** The subtitle translator now has a built-in default proxy — the locked-down Cloudflare Worker `https://nava.arasshafiei72.workers.dev/?url=` (origin `https://aras72.github.io`, YouTube hosts only, `POST` only to `youtubei/v1/player`) — exported as `DEFAULT_PROXY_URL` in `js/nava-core.js`. On a fresh visit (no saved proxy in `localStorage`) `state.settings.proxyUrl` resolves to this default, so **YouTube search, caption fetching, translation and playback succeed on the very first tap with ZERO Settings edits**. No Cloudflare redeploy is needed; `web/cloudflare-worker.js` is unchanged.
- **Custom overrides still win.** A proxy URL saved in Settings is stored under `nava.proxyUrl` and used instead of the default. The Settings field shows the active URL (prefilled with the built-in one), Save stores a custom override (or resets when blank/default), Test checks it against `youtube.com/robots.txt`, and the **Reset to default** button clears the override and restores the built-in URL.
- **Calmer status on the Subtitles tab.** The badge reads `Ready` (green) for the built-in proxy or `Custom proxy` for an override, with a reassuring one-line hint instead of the old `No proxy` warning/setup nudge. In Settings the card is labeled **Built-in** (or **Custom**) and links to [`web/cloudflare-worker.js`](https://github.com/Aras72/Nava/blob/main/web/cloudflare-worker.js) for self-hosters who want their own quota.
- Version `web-v2.0.2`, service-worker cache `nava-web-v2.0.2`; `js/app.js` uses the pure `resolveProxyUrl`, `isDefaultProxyUrl` and `normalizeProxySetting` helpers from `js/nava-core.js`, covered by new unit tests.

## What was new in v2.0.1 — YouTube captions work again, installed icon fixed

- **YouTube translate & play fixed.** Two separate causes were hitting the Subtitles tab:
  1. The watch page now returns caption links as a **site-relative path** (`/api/timedtext?...`); `buildCaptionUrl()` only handled `//host/...` and sent that relative URL to the proxy → HTTP 400. It now prefixes `https://www.youtube.com` for leading `/`.
  2. YouTube now tags the web watch page's caption links with **`exp=xpe`** (PO-token gate): those URLs answer `HTTP 200` with a **0-byte body** unless a player-minted `pot` token rides along — so translating and playing failed even with search working. `fetchYoutubeCaptions()` now first asks YouTube's **InnerTube `youtubei/v1/player`** endpoint as the **ANDROID app client** (the same approach as Nava Android/Windows/TV); the caption tracks it returns do **not** carry `exp=xpe`, and a plain GET through the proxy returns the real captions. When the proxy cannot POST it falls back to the watch page, tries `fmt=json3` and the raw URL, then other tracks, and finally explains in plain words what is wrong (video has no captions vs. outdated proxy).
  - **One-time action after updating:** the Cloudflare Worker must be re-deployed from the updated `cloudflare-worker.js` (it now relays `POST` to `youtubei/v1/player` only — still host- and origin-locked). The proxy URL stays the same. Until then the app shows a clear “update your Cloudflare Worker” message instead of a vague error.
- **Installed app icon no longer changes.** The old `icon-maskable-512.png` was a *different* picture (a smaller tile floating on a black square), so Android launchers and Safari's manifest-icon picker showed a changed icon after “Add to Home Screen”. Every icon (`icon-192/512`, `icon-maskable-192/512`, `apple-touch-icon` 180×180 opaque RGB, favicons) is now generated from the same full-bleed matte/silver artwork, `apple-touch-icon` declares `sizes="180x180"`, and the manifest/icons carry `?v=201` cache-busters. **On an iPhone that already saved the old shortcut, remove the Home Screen icon and add it again once** (iOS caches the Home Screen icon per URL).

## What was new in v2.0.0 — 100% local speech & translation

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
- **YouTube**: paste a YouTube link (or an 11-char video id) or type a search query — **no proxy setup needed**, the built-in default proxy is already active (a custom one can be saved in Settings). Through the proxy it POSTs the InnerTube player request as the Android client (caption tracks without the `exp=xpe` PO-token gate), picks the target-language track (else manual English → auto English → any), merges rolling fragments into ~1.8–6 s cues, translates them (local tinytranslate when its packs are ready, else online chain), shows a synced privacy-enhanced player (`youtube-nocookie.com`) with a translated caption overlay and a **fixed-height scrollable translated transcript** right below it (timestamp + Persian translation + subtle original; tap a line to seek, active row highlighted), and offers **Open in YouTube** / **Copy all** / **Download .srt**. If YouTube blocks the embed (“not a bot” check on a VPN, or embedding disabled), a calm notice points to Open in YouTube and to the translated transcript below. If the proxy cannot POST it falls back to the watch page (`ytInitialPlayerResponse`) and reports a clear message when the video truly has no captions or the Worker is outdated.
- **Subtitle file**: upload / drop a `.srt` or `.vtt`, or paste raw text. Parses cues (timestamps preserved losslessly for SRT), translates in batches with a live progress bar (cancel supported), previews original + translation in a fixed-height internally scrollable box with search/jump between matches, and offers **Copy all** / **Download .srt**.

### Settings
- **Local models** card (same packs, statuses and Download/Delete buttons as Main).
- Optional **Gemini API key** (not needed — only an extra online fallback; stored only in this browser's localStorage; show/hide, Save, Test, Clear).
- **YouTube proxy** (built in by default; the field is prefilled with the active URL, Save stores a custom override, Test checks it against `youtube.com/robots.txt`, **Reset to default** restores the built-in proxy). Supported forms:
  - `https://proxy.example/?url={url}` — `{url}` is replaced with `encodeURIComponent(target)`
  - `https://proxy.example/fetch?raw={raw}` — `{raw}` is replaced with the raw target URL
  - `https://proxy.example/fetch?u=` or `https://proxy.example/` — encoded target appended
  - `https://proxy.example` — `?url=<encoded target>` appended
  - `https://<worker>.<subdomain>.workers.dev/?url=` — the Cloudflare Worker below (ends with `=`)
- **Microphone on iPhone** note: first-tap Allow, Website Settings → Microphone → Allow (Dictation is not needed for the local engine).
- **Add to Home Screen** guide (Safari Share → Add to Home Screen → Add) and the install prompt when the browser offers it.
- Version badge `web-v2.0.3` and link to the [Nava repository](https://github.com/Aras72/Nava).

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

Nava Web already ships with a built-in default proxy (`https://nava.arasshafiei72.workers.dev/?url=`) — **no setup is required** to search YouTube or translate captions. The steps below are optional: deploy your own copy of `cloudflare-worker.js` (in this folder) if you want your own Cloudflare quota or your own origin. `cloudflare-worker.js` is a ready-to-deploy Cloudflare Worker that lets Nava Web read YouTube pages and captions from Safari on iPhone:

1. Open **https://dash.cloudflare.com** → **Workers & Pages** → **Create** → **Create Worker**, name it (e.g. `nava-yt`), and click **Deploy**.
2. Click **Edit code**, delete the sample, paste the **entire contents of `cloudflare-worker.js`**, and click **Deploy**.
3. Copy your Worker URL (`https://nava-yt.<your-subdomain>.workers.dev`) and open Nava → **Settings** → **YouTube proxy**. Paste the URL followed by `?url=` — e.g.
   `https://nava-yt.<your-subdomain>.workers.dev/?url=`
4. Tap **Save**, then **Test**: it should say “Reachable ✓ — YouTube responded through the proxy.” (Tap **Reset to default** at any time to go back to the built-in proxy.)

The Worker is locked down, not an open proxy: it only fetches exact hosts `youtube.com`, `www.youtube.com`, `m.youtube.com`, `music.youtube.com`, `youtu.be` and `i.ytimg.com` (everything else → HTTP 403); `GET` / `HEAD` / `OPTIONS` are accepted for those hosts and `POST` only for the InnerTube `youtubei/v1/player` path (JSON body ≤ 16 KB, validated as a JSON object); it sends a realistic iPhone Safari `User-Agent` and `Accept-Language`, strips hop-by-hop headers, never forwards cookies or credentials, and grants CORS only to `https://aras72.github.io`. To test from another origin, add an `ALLOWED_ORIGIN` environment variable (comma-separated list) in the Worker's settings.

**v2 (web-v2.0.1):** the Worker gained the POST relay for `youtubei/v1/player` (the built-in default Worker already has it; **web-v2.0.3 needs no redeploy**). If you self-host from an older copy, paste the updated `cloudflare-worker.js` over the old code (Deploy) — the URL does not change. The POST relay is what lets Nava Web read caption tracks that are not PO-token gated.

## PWA details
- `manifest.webmanifest` (standalone, `#0B0C0E` theme, 192/512 `any` icons + 192/512 `maskable` icons from the same full-bleed matte/silver artwork), `apple-touch-icon` (180×180 opaque RGB, no alpha, `sizes="180x180"`), `apple-mobile-web-app-capable`, `black-translucent` status bar, `viewport-fit=cover` with `env(safe-area-inset-*)` insets. All icon URLs carry `?v=201` so a phone that cached the old artwork picks up the new one; iOS keeps a Home Screen icon cached per URL, so an existing shortcut on the iPhone should be removed and added again once.
- `sw.js` caches the app shell, the wasm modules and the worker scripts (`nava-web-v2.0.3` cache — bumping the version is what makes an installed iPhone PWA pick up an update); navigations are network-first with offline fallback to the cached shell. Cross-origin requests (translations, proxy, thumbnails) are never cached, `/models/` requests are left to `ModelStore`, and old `nava-models-*` caches survive app updates.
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

The suite covers SRT/VTT parsing and serialization, timestamp preservation, cue batching, line-splitting fallback, all provider parsers and the translation chain (Gemini cooldown, provider fallback/remembering, local provider first), Gemini audio requests, YouTube link classification, proxy URL forms, the built-in `DEFAULT_PROXY_URL` and default/override/reset proxy settings, watch-page/search-page JSON extraction, caption parsing/merging, relative `/api/timedtext` URLs, the PO-token gate detection, the InnerTube ANDROID player request body and the caption fallback chain (InnerTube first → watch page → other tracks → clear errors), active-cue lookup, the v2.0.3 YouTube helpers (`formatTranscriptTime`, `buildYtEmbedUrl` on `youtube-nocookie.com`, `buildTranscriptEntries`, `ytEmbedErrorMessage`) and player/transcript wiring, iOS-safe speech rules, the Cloudflare Worker allowlist/CORS/header rules (including the POST relay for `youtubei/v1/player`), PWA asset/version wiring (opaque 180×180 apple icon, maskable icons identical to the `any` artwork), and the v2 local engines: model catalog + sizes, speech/translation language routing, the 48k/44.1k → 16k streaming resampler, gzip decompression, wasm module ABI exports and version words, `ModelStore` download/progress/size-verification/caching/deletion, `LocalEngines` status transitions and shared-VAD handling, the worker protocol runtime/services, and (with `NAVA_WEB_MODELS_DIR`) real tinytranslate EN→FA/FA→EN/EN→TR/TR→FA translations and real tinyasr transcription of `jfk.wav` inside WebAssembly.

The default run is 104 dependency-free tests (106 with `NAVA_WEB_MODELS_DIR`).
