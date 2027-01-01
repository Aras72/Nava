# Nava Web — iPhone PWA (`web-v1.0.0`)

A static, client-side Progressive Web App version of Nava — built for iPhone / Safari and any modern browser. No server, no build step: pure HTML/CSS/JS, Vazirmatn font and the Nava dark matte + silver identity.

Live app: **https://aras72.github.io/Nava/** (GitHub Pages, branch `gh-pages`)

## Tabs

### Main — Voice to Text, Translate & History
- Circular mic button with live pulsing state and elapsed timer (`Listening… 0:12`). No 60-second cutoff — continuous recording up to 10 minutes.
- Speech-to-text with the Web Speech API (`SpeechRecognition || webkitSpeechRecognition`) for Persian (`fa-IR`), English (`en-US`), Turkish (`tr-TR`) or **Auto** (device language). If Safari ends a session after a pause, recording restarts automatically until you tap stop.
- If Web Speech is unavailable: type/paste text directly, or — when a Gemini API key is saved in Settings — record audio (up to 10 minutes) and transcribe it with Gemini (`gemini-3.5-flash-lite`).
- Target language: Persian / English / Turkish / None (transcribe only).
- Translation chain: optional **Gemini** key first → **Google gtx** → **Google dict** → **MyMemory** → **Lingva** mirrors. The last working provider is remembered; Gemini backs off after errors (60 s on 429, 180 s on auth errors, 20 s on transient).
- One-tap **Copy** for transcript and translation with "Copied ✓" feedback (iOS Safari cannot auto-paste into other apps).
- **History** (localStorage, max 100 items): copy, re-translate, delete one, clear all (two-tap confirm).

### Subtitles
- Target language selector applies to both YouTube and subtitle files.
- **YouTube**: paste a YouTube link (or an 11-char video id) or type a search query. A CORS-enabled GET proxy must be configured in Settings — browser requests to YouTube are blocked by CORS, and the app says so clearly instead of failing silently. Through the proxy it fetches the watch page (`ytInitialPlayerResponse`), picks the target-language track (else manual English → auto English → any), merges rolling fragments into ~1.8–6 s cues, translates them, shows a synced player with a translated caption overlay, and offers **Copy all** / **Download .srt**. Search results appear in a bounded scrollable list.
- **Subtitle file**: upload / drop a `.srt` or `.vtt`, or paste raw text. Parses cues (timestamps preserved losslessly for SRT), translates in batches with a live progress bar (cancel supported), previews original + translation in a fixed-height internally scrollable box with search/jump between matches, and offers **Copy all** / **Download .srt**.

### Settings
- Optional **Gemini API key** (stored only in this browser's localStorage; show/hide, Save, Test, Clear).
- Optional **YouTube proxy URL** (Save, Test against `youtube.com/robots.txt`, Clear). Supported forms:
  - `https://proxy.example/?url={url}` — `{url}` is replaced with `encodeURIComponent(target)`
  - `https://proxy.example/fetch?raw={raw}` — `{raw}` is replaced with the raw target URL
  - `https://proxy.example/fetch?u=` or `https://proxy.example/` — encoded target appended
  - `https://proxy.example` — `?url=<encoded target>` appended
- **Add to Home Screen** guide (Safari Share → Add to Home Screen → Add) and the install prompt when the browser offers it.
- Version badge `web-v1.0.0` and link to the [Nava repository](https://github.com/Aras72/Nava).

## PWA details
- `manifest.webmanifest` (standalone, `#0B0C0E` theme, 192/512 icons + maskable 512), `apple-touch-icon` (180), `apple-mobile-web-app-capable`, `black-translucent` status bar, `viewport-fit=cover` with `env(safe-area-inset-*)` insets.
- `sw.js` caches the app shell and icons; navigations are network-first with offline fallback to the cached shell. Cross-origin requests (translations, proxy, thumbnails) are never cached.
- Layout is locked to `100dvh` with a fixed bottom tab bar; every tab scrolls internally and never stretches the page.
- Vazirmatn (Regular/Medium/SemiBold) is bundled locally as WOFF2 (~50 KB each).

## Tests

```bash
# Node 18+ — zero dependencies
node web/tests/run_tests.mjs
```

The suite covers SRT/VTT parsing and serialization, timestamp preservation, cue batching, line-splitting fallback, all provider parsers and the translation chain (Gemini cooldown, provider fallback/remembering), Gemini audio requests, YouTube link classification, proxy URL forms, watch-page/search-page JSON extraction, caption parsing/merging, active-cue lookup, and PWA asset wiring.
