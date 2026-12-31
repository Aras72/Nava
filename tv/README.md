# Nava TV — Android TV subtitle translator (`com.nava.tv`)

A standalone, lightweight Android TV app that plays YouTube videos full-screen with synced,
translated **Vazirmatn** subtitles. It lives beside the Windows and Android phone apps in the
same repository and does not touch their code.

- **No microphone, no speech-to-text, no `RECORD_AUDIO`, no tinyasr / tinytranslate native
  libraries, no MediaProjection / AudioPlaybackCapture, no Accessibility service, no floating
  window.** Only dependency: `com.google.zxing:core` (pure-Java QR encoder, ~250 KB).
- **minSdk 24 · targetSdk 35 · versionName 1.0.2 (versionCode 3)**
- Leanback is optional (`android.software.leanback` + `android.hardware.touchscreen`
  `required="false"`), so it installs on any Android TV box or phone; the manifest has both
  `LEANBACK_LAUNCHER` and `LAUNCHER` filters, a full-bleed high-resolution 320×180 dp TV banner
  (1920×1080 `drawable-xxxhdpi`, no border — the launcher draws its own rounded corners) and the
  silver soundwave icon with a full-bleed adaptive foreground.

## Three ways to open a video

1. **Send from phone (local Wi-Fi)** — the left card shows a QR code and `http://<tv-ip>:8756/`.
   A tiny embedded HTTP server (`QrSendServer`, bound to `0.0.0.0`, fixed port 8756 with an
   ephemeral fallback) serves a dark, mobile-friendly Persian page: paste a YouTube link (or any
   shared text containing one), pick Persian / English / Turkish, tap **Send to TV**. The server
   runs **only while the main screen is in the foreground** (stopped in `onStop()` / `onDestroy()`)
   and the phone's request is accepted over `POST /send` (JSON or form-encoded).
2. **Paste / type a link** — D-pad dialog with **Paste from clipboard**, inline validation and a
   pre-fill when the clipboard already holds a YouTube link.
3. **Search YouTube** — clean dark-glass grid (thumbnail, title, channel, duration) from YouTube's
   public search: InnerTube `youtubei/v1/search` POST first, public results page `ytInitialData`
   fallback. No API key. Thumbnails are the cheap 320×180 `mqdefault` JPEGs with a tiny
   2-thread `LruCache` loader. When results arrive the QR card collapses, the grid expands to the
   full width (adaptive 2–5 columns via `GridView.STRETCH_COLUMN_WIDTH` — `NO_STRETCH` without a
   `columnWidth` measured every card 0 px wide in 1.0.0) and the first card takes focus.
   In 1.0.2 the GridView itself owns focus/selection (cards are no longer focusable children),
   so D-pad and air-mouse scrolling reach every result row; the selected card keeps the mint rim,
   and a 28 dp bottom padding/clipToPadding=false plus smooth reveal keeps the focused row clear
   of the viewport edge.

## Subtitles, translation, playback

- Captions come from YouTube's own player endpoint (ANDROID innertube → WEB innertube → watch
  page), parsed as json3 or XML, and merged into readable 1.8–6 s sentences (`YouTubeCaptions`,
  adapted from the phone app).
- Translation chain (online only — the TV build deliberately skips the large local models):
  optional **Gemini** key (`gemini-3.5-flash-lite`, batched subtitle requests of ~20 lines with a
  JSON-array reply, 2 workers, cooldowns 60 s / 180 s / 20 s) → **Google gtx** → **Google dict
  (clients5)** → **MyMemory** → **Lingva** (3 public mirrors), 4 parallel workers for the free
  chain; the last working provider is tried first. A line that fails keeps its original text; the
  job fails only if every line failed. Any source language works (`sl=auto`).
- Optional **proxy** (HTTP / HTTPS / SOCKS5, `host:port`, `http://user:pass@host:port`,
  `socks5://…`, `tg://socks?…`, `tg://http?…`) applies to caption fetching, search, thumbnails
  and translation via `Net` / `ProxySettings`. Optional Gemini key and proxy live in the compact
  **Settings** dialog (`SharedPreferences "nava_tv"`).
- **Language selector:** driven from `SubtitleLanguages.ALL` (header pills, compact wrapping chips
  in Settings via `FlowLayout`, phone QR page); adding a language is a single new list entry.
- **Check for updates** (in Settings): `TvUpdater` reads GitHub Releases, keeps only non-draft
  `tv-v*` tags with a `NavaTV-*.apk` asset, compares with the installed version, downloads the
  APK into `cacheDir/updates` and opens Android's installer through the tiny read-only
  `TvUpdateFileProvider` (`REQUEST_INSTALL_PACKAGES`). While `Aras72/Nava` is private the API
  answers 404 — the dialog says so plainly instead of pretending to be offline.
- **Focus styling (1.0.1):** buttons and cards show a crisp 2 dp mint rim + brighter fill without
  any scale transform, and every parent keeps `clipChildren=false` / `clipToPadding=false`, so no
  focused control is ever cut off by its container.
- Target languages: **Persian (default)**, English, Turkish.
- **Player** (`YouTubePlayerActivity`): full-screen WebView with the YouTube IFrame API served
  from `127.0.0.1` (real origin → no Error 153), `controls:0`, and a native Vazirmatn subtitle
  pill (30 sp default, 24/30/36/42 sp, dark translucent rounded box). The page pushes the active
  cue and playback state every 100 ms / 500 ms over the JS bridge; a thin native progress bar and
  key hints auto-hide while playing.
  - `OK / Enter / Space` — play · pause
  - `◀ / ▶` — seek −10 s / +10 s (also media rewind / fast-forward)
  - `▲` — toggle the original line under the translation
  - `▼ / Menu` — cycle subtitle size (Small · Medium · Large · XL)
  - `Back` — exit
- **Continue last video** — only the latest translated result is kept, in
  `filesDir/youtube/current.json` (`YouTubeStore`).

## Build

```bash
export JAVA_HOME=/path/to/jdk17
export ANDROID_HOME=/path/to/android-sdk   # platform 35 + build-tools 35.0.0
./gradlew --no-daemon testDebugUnitTest
./gradlew --no-daemon assembleRelease lintDebug
# APK: app/build/outputs/apk/release/app-release.apk
```

Signing: if the `NAVA_KEYSTORE_PATH`, `NAVA_KEYSTORE_PASSWORD`, `NAVA_KEY_ALIAS`,
`NAVA_KEY_PASSWORD` environment variables are present (same secrets as the Android phone
workflow), the release APK is signed with the permanent Nava key (`CN=Nava`,
SHA-256 `e2a4e51b…`); otherwise the standard debug keystore is used so local builds still
sideload fine.

## Install on the TV

```bash
adb install -r NavaTV-v1.0.2.apk
```

Or copy the APK to the TV and open it with a file manager. The app appears in the Android TV
launcher row as **Nava TV**.

## Tests

Pure-JVM unit tests (`app/src/test/java/com/nava/tv/`): YouTube URL parsing & shared-text
extraction, json3/XML caption parsing, cue merging, SRT formatting, player-response/track
selection, `ytInitialData` search parsing (both layouts), QR phone page HTML + `POST /send`
(JSON & form) + a real loopback socket test of `QrSendServer`, translation reply parsers
(gtx/dict/MyMemory/Lingva/Gemini + batch JSON array), proxy URL parsing, LAN IPv4 selection,
Gemini batching and the generated player/mobile HTML templates.
