# Nava Web — iPhone PWA (`web-v1.0.1`)

A static, client-side Progressive Web App version of Nava — built for iPhone / Safari and any modern browser. No server, no build step: pure HTML/CSS/JS, Vazirmatn font and the Nava dark matte + silver identity.

Live app: **https://aras72.github.io/Nava/** (GitHub Pages, branch `gh-pages`)

## Tabs

### Main — Voice to Text, Translate & History
- Circular mic button with live pulsing state and elapsed timer (`Listening… 0:12`). No 60-second cutoff — recording up to 10 minutes.
- Speech-to-text with the Web Speech API (`SpeechRecognition || webkitSpeechRecognition`) for Persian (`fa-IR`), English (`en-US`), Turkish (`tr-TR`) or **Auto** (device language).
  - **iPhone / iPad Safari:** every tap is one clean, explicit session (`continuous = false`), with **no automatic restart** in `onend` / `onerror` — Safari used to re-prompt for the microphone on every programmatic `start()` and end sessions with empty text. The session commits what it heard (final + interim) when it ends, and `not-allowed` / `service-not-allowed` stops immediately with instructions: Safari's `aA` / `•••` menu → **Website Settings → Microphone → Allow**, plus **Dictation** on in iOS Settings → General → Keyboard.
  - **Other browsers:** continuous dictation still auto-restarts across pauses until you tap stop (up to 10 minutes); permission errors never restart.
- **Gemini recording engine** (when a Gemini API key is saved in Settings): records audio with `MediaRecorder` (up to 10 minutes) and transcribes it with `gemini-3.5-flash-lite`. On iPhone this is the default engine because it is far more reliable for Persian than Safari's `webkitSpeechRecognition`; a small switch under the mic toggles between **Gemini recording** and **Safari voice** at any time.
- Target language: Persian / English / Turkish / None (transcribe only).
- Translation chain: optional **Gemini** key first → **Google gtx** → **Google dict** → **MyMemory** → **Lingva** mirrors. The last working provider is remembered; Gemini backs off after errors (60 s on 429, 180 s on auth errors, 20 s on transient).
- One-tap **Copy** for transcript and translation with "Copied ✓" feedback (iOS Safari cannot auto-paste into other apps).
- **History** (localStorage, max 100 items): copy, re-translate, delete one, clear all (two-tap confirm).

### Subtitles
- Target language selector applies to both YouTube and subtitle files.
- **YouTube**: paste a YouTube link (or an 11-char video id) or type a search query. A CORS-enabled GET proxy must be configured in Settings — browser requests to YouTube are blocked by CORS (also on iPhone with a VPN, since it is the browser's rule), and the app says so clearly instead of failing silently. Through the proxy it fetches the watch page (`ytInitialPlayerResponse`), picks the target-language track (else manual English → auto English → any), merges rolling fragments into ~1.8–6 s cues, translates them, shows a synced player with a translated caption overlay, and offers **Copy all** / **Download .srt**. Search results appear in a bounded scrollable list.
- **Subtitle file**: upload / drop a `.srt` or `.vtt`, or paste raw text. Parses cues (timestamps preserved losslessly for SRT), translates in batches with a live progress bar (cancel supported), previews original + translation in a fixed-height internally scrollable box with search/jump between matches, and offers **Copy all** / **Download .srt**.

### Settings
- Optional **Gemini API key** (stored only in this browser's localStorage; show/hide, Save, Test, Clear).
- Optional **YouTube proxy URL** (Save, Test against `youtube.com/robots.txt`, Clear). Supported forms:
  - `https://proxy.example/?url={url}` — `{url}` is replaced with `encodeURIComponent(target)`
  - `https://proxy.example/fetch?raw={raw}` — `{raw}` is replaced with the raw target URL
  - `https://proxy.example/fetch?u=` or `https://proxy.example/` — encoded target appended
  - `https://proxy.example` — `?url=<encoded target>` appended
  - `https://<worker>.<subdomain>.workers.dev/?url=` — the Cloudflare Worker below (ends with `=`)
- **Microphone on iPhone** note: first-tap Allow, Website Settings → Microphone → Allow, Dictation on.
- **Add to Home Screen** guide (Safari Share → Add to Home Screen → Add) and the install prompt when the browser offers it.
- Version badge `web-v1.0.1` and link to the [Nava repository](https://github.com/Aras72/Nava).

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
- `sw.js` caches the app shell and icons (`nava-web-v1.0.1` cache — bumping the version is what makes an installed iPhone PWA pick up an update); navigations are network-first with offline fallback to the cached shell. Cross-origin requests (translations, proxy, thumbnails) are never cached.
- Layout is locked to `100dvh` with a fixed bottom tab bar; every tab scrolls internally and never stretches the page.
- Vazirmatn (Regular/Medium/SemiBold) is bundled locally as WOFF2 (~50 KB each).

## Tests

```bash
# Node 18+ — zero dependencies
node web/tests/run_tests.mjs
```

The suite covers SRT/VTT parsing and serialization, timestamp preservation, cue batching, line-splitting fallback, all provider parsers and the translation chain (Gemini cooldown, provider fallback/remembering), Gemini audio requests, YouTube link classification, proxy URL forms, watch-page/search-page JSON extraction, caption parsing/merging, active-cue lookup, iOS-safe speech rules (no automatic restart on iOS / permission errors, engine choice), the Cloudflare Worker allowlist/CORS/header rules, and PWA asset/version wiring.
