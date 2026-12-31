//! YouTube Caption Translator & Synced Subtitle Player (Windows).
//!
//! Flow (all inside Nava — no browser extension, no external `yt-dlp`):
//!   1. `extract_video_id` accepts every common YouTube link shape (`watch?v=`, `youtu.be/`,
//!      `/shorts/`, `/live/`, `/embed/`, `m.youtube.com/`, or a raw 11-character id).
//!   2. `fetch_captions` asks YouTube's own player endpoint for the caption tracks
//!      (`youtubei/v1/player` with the ANDROID client first, then the WEB client, then parses
//!      `ytInitialPlayerResponse` from the watch page). If the video already has captions in the
//!      chosen Translate-To language they are used directly (zero translation); otherwise a
//!      manual English track, then auto English, then any manual track, then the first track is
//!      chosen. The track's `baseUrl` is fetched as `json3` (with an XML fallback), entities are
//!      decoded, and tiny 1–2 s rolling fragments are merged into readable ~1.8–6 s sentences
//!      without ever overlapping.
//!   3. `start_translation` translates every merged line with the on-device **tinytranslate**
//!      engine first (`crate::translate::translate` already prefers `localtr`), falling back to
//!      the existing online chain (Gemini key → Google → MyMemory → Lingva) only if the local
//!      packs are not on disk, updating the live progress bar in `AppState`.
//!   4. `open_player` serves the generated cinema-style subtitle player (YouTube IFrame API +
//!      embedded Vazirmatn + binary-search cue polling every 100 ms) from a tiny ephemeral
//!      `127.0.0.1` HTTP listener (so YouTube's IFrame embeds never hit `Error 153` from a
//!      `file://` origin) and opens it in the default browser. `save_srt` writes
//!      `Downloads\Nava-<videoId>-<lang>.srt` and reveals it in Explorer.
//!
//! All HTTP goes through `crate::translate::net_fetch`, so the user's optional proxy setting
//! (WinHTTP for HTTP/HTTPS, built-in `curl.exe` for SOCKS5) is respected exactly like the rest
//! of Nava's network traffic.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use crate::state::AppState;
use crate::translate::{net_fetch, parse_proxy, ProxyConfig};
pub use crate::ytsearch::{
    extract_video_id, extract_yt_initial_data, parse_search_results, parse_youtube_input,
    VideoResult, YouTubeInput,
};

/// Browser User-Agent for YouTube web pages and caption downloads (a real browser UA is required;
/// short app UAs get Google's "Sorry..." block page).
pub const UA_WEB: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const UA_ANDROID: &str = "com.google.android.youtube/20.10.38 (Linux; U; Android 11) gzip";
const PLAYER_URL: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
const ANDROID_CLIENT_VERSION: &str = "20.10.38";
const WEB_CLIENT_VERSION: &str = "2.20241202.01.00";
const YT_MAX_BODY: usize = 4 * 1024 * 1024;

/// Embedded Vazirmatn Median is used for the player's `@font-face` (base64 in the HTML page).
static VAZIR_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Vazirmatn-Medium.ttf");

// Sentence-merging limits for fragmented YouTube captions.
const MERGE_MIN_MS: i64 = 1800;
const MERGE_MAX_MS: i64 = 6000;
const MERGE_MAX_CHARS: usize = 85;
const MERGE_MAX_GAP_MS: i64 = 1200;
const MERGE_TIGHT_GAP_MS: i64 = 400;

// ---------------------------------------------------------------------------
// Data types
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct RawCue {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub start_ms: i64,
    pub end_ms: i64,
    /// Translated line shown big in the subtitle pill.
    pub text: String,
    /// Original caption line (bilingual "Show original" toggle).
    pub original: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CaptionTrack {
    pub base_url: String,
    pub lang: String,
    pub is_auto: bool,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct PlayerInfo {
    pub title: String,
    pub status: String,
    pub reason: String,
    pub tracks: Vec<CaptionTrack>,
}

#[derive(Clone, Debug)]
pub struct FetchOutcome {
    pub title: String,
    pub source_lang: String,
    pub already_target: bool,
    pub cues: Vec<RawCue>,
}

#[derive(Clone, Debug)]
struct PlayerData {
    video_id: String,
    title: String,
    target: String,
    source_lang: String,
    cues: Vec<Cue>,
    srt: String,
}

static RESULT: Mutex<Option<PlayerData>> = Mutex::new(None);

fn result_lock() -> MutexGuard<'static, Option<PlayerData>> {
    RESULT.lock().unwrap_or_else(|e| e.into_inner())
}

fn lock(state: &Arc<Mutex<AppState>>) -> MutexGuard<'_, AppState> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------------------
// URL / video id parsing
// ---------------------------------------------------------------------------

fn normalize_lang(code: &str) -> Option<&'static str> {
    let lower = code.trim().to_ascii_lowercase();
    let base = lower.split(['-', '_']).next().unwrap_or("");
    match base {
        "en" => Some("en"),
        "fa" => Some("fa"),
        "tr" => Some("tr"),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Entity decoding + text cleaning
// ---------------------------------------------------------------------------

pub fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '&' {
            if let Some(rel) = chars[i + 1..].iter().take(12).position(|&c| c == ';') {
                let ent: String = chars[i + 1..i + 1 + rel].iter().collect();
                let decoded: Option<String> = match ent.as_str() {
                    "amp" => Some("&".to_string()),
                    "lt" => Some("<".to_string()),
                    "gt" => Some(">".to_string()),
                    "quot" => Some("\"".to_string()),
                    "apos" => Some("'".to_string()),
                    "nbsp" => Some(" ".to_string()),
                    _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                        u32::from_str_radix(&ent[2..], 16)
                            .ok()
                            .and_then(char::from_u32)
                            .map(|c| c.to_string())
                    }
                    _ if ent.starts_with('#') => ent[1..]
                        .parse::<u32>()
                        .ok()
                        .and_then(char::from_u32)
                        .map(|c| c.to_string()),
                    _ => None,
                };
                if let Some(d) = decoded {
                    out.push_str(&d);
                    i += rel + 2;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// Decode entities, drop any markup, map line-breaks to spaces and collapse whitespace.
pub fn clean_caption_text(s: &str) -> String {
    let no_tags = strip_tags(s);
    let decoded = decode_entities(&no_tags);
    let mut out = String::with_capacity(decoded.len());
    let mut last_space = true;
    for c in decoded.chars() {
        let c = match c {
            '\n' | '\r' | '\t' | '\u{00a0}' | '\u{200b}' | '\u{feff}' => ' ',
            _ => c,
        };
        if c == ' ' || c == '\u{3000}' {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(c);
            last_space = false;
        }
    }
    out.trim().to_string()
}

fn join_text(a: &str, b: &str) -> String {
    let a = a.trim_end();
    let b = b.trim_start();
    if a.is_empty() {
        return b.to_string();
    }
    if b.is_empty() {
        return a.to_string();
    }
    let last = a.chars().last().unwrap();
    let first = b.chars().next().unwrap();
    let cjk = |c: char| {
        matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF)
    };
    if cjk(last) || cjk(first) {
        format!("{a}{b}")
    } else {
        format!("{a} {b}")
    }
}

fn ends_sentence(text: &str) -> bool {
    let t = text.trim_end();
    match t.chars().last() {
        Some(c) => matches!(c, '.' | '?' | '!' | '…' | '。' | '？' | '！' | '؟'),
        None => false,
    }
}

// ---------------------------------------------------------------------------
// Player response parsing + track choice
// ---------------------------------------------------------------------------

/// Parse `youtubei/v1/player` JSON (or the embedded `ytInitialPlayerResponse` object).
pub fn parse_player_response(json_text: &str) -> Option<PlayerInfo> {
    let json = crate::translate::parse_json(json_text)?;
    let title = json
        .get("videoDetails")
        .and_then(|v| v.get("title"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let ps = json.get("playabilityStatus");
    let status = ps
        .and_then(|v| v.get("status"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let reason = ps
        .and_then(|v| v.get("reason"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let mut tracks = Vec::new();
    if let Some(arr) = json
        .get("captions")
        .and_then(|v| v.get("playerCaptionsTracklistRenderer"))
        .and_then(|v| v.get("captionTracks"))
        .and_then(|v| v.as_arr())
    {
        for t in arr {
            let base_url = t
                .get("baseUrl")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let lang = t
                .get("languageCode")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if base_url.is_empty() || lang.is_empty() {
                continue;
            }
            let kind = t.get("kind").and_then(|v| v.as_str()).unwrap_or("");
            let vss_id = t.get("vssId").and_then(|v| v.as_str()).unwrap_or("");
            let is_auto = kind.eq_ignore_ascii_case("asr") || vss_id.starts_with("a.");
            let mut name = String::new();
            if let Some(n) = t.get("name") {
                if let Some(s) = n.get("simpleText").and_then(|v| v.as_str()) {
                    name = s.to_string();
                } else if let Some(runs) = n.get("runs").and_then(|v| v.as_arr()) {
                    if let Some(first) = runs.first() {
                        if let Some(s) = first.get("text").and_then(|v| v.as_str()) {
                            name = s.to_string();
                        }
                    }
                }
            }
            tracks.push(CaptionTrack {
                base_url,
                lang,
                is_auto,
                name,
            });
        }
    }
    Some(PlayerInfo {
        title,
        status,
        reason,
        tracks,
    })
}

fn lang_matches(lang: &str, target: &str) -> bool {
    let l = lang.to_ascii_lowercase();
    l == target || l.starts_with(&format!("{target}-")) || l.starts_with(&format!("{target}_"))
}

/// Pick the caption track for `target` (`fa`/`en`/`tr`).
/// Returns `(index, already_in_target_language)`:
///   - a track already in the target language → used directly (manual preferred over auto) with
///     `already = true` (zero-translate mode);
///   - otherwise manual English → auto English → any manual track → first available track.
pub fn pick_track(tracks: &[CaptionTrack], target: &str) -> Option<(usize, bool)> {
    if tracks.is_empty() {
        return None;
    }
    let target = target.trim().to_ascii_lowercase();
    if let Some(i) = tracks
        .iter()
        .position(|t| lang_matches(&t.lang, &target) && !t.is_auto)
    {
        return Some((i, true));
    }
    if let Some(i) = tracks.iter().position(|t| lang_matches(&t.lang, &target)) {
        return Some((i, true));
    }
    if let Some(i) = tracks
        .iter()
        .position(|t| lang_matches(&t.lang, "en") && !t.is_auto)
    {
        return Some((i, false));
    }
    if let Some(i) = tracks.iter().position(|t| lang_matches(&t.lang, "en")) {
        return Some((i, false));
    }
    if let Some(i) = tracks.iter().position(|t| !t.is_auto) {
        return Some((i, false));
    }
    Some((0, false))
}

/// Find the `ytInitialPlayerResponse` JSON object inside a watch-page HTML document and return
/// its exact JSON slice (balanced braces, string/escape aware).
pub fn extract_yt_initial_player_response(html: &str) -> Option<String> {
    crate::ytsearch::extract_json_after(html, "ytInitialPlayerResponse")
}

// ---------------------------------------------------------------------------
// Caption body parsing (json3 + XML) and smart sentence merging
// ---------------------------------------------------------------------------

/// Parse YouTube `json3` caption JSON: `events[].tStartMs / dDurationMs / segs[].utf8`.
pub fn parse_json3(body: &str) -> Vec<RawCue> {
    let Some(json) = crate::translate::parse_json(body) else {
        return Vec::new();
    };
    let Some(events) = json.get("events").and_then(|v| v.as_arr()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for ev in events {
        let start = ev.get("tStartMs").and_then(|v| v.as_num()).unwrap_or(0.0);
        let dur = ev.get("dDurationMs").and_then(|v| v.as_num()).unwrap_or(0.0);
        let mut raw = String::new();
        if let Some(segs) = ev.get("segs").and_then(|v| v.as_arr()) {
            for seg in segs {
                if let Some(u) = seg.get("utf8").and_then(|v| v.as_str()) {
                    raw.push_str(u);
                }
            }
        } else if let Some(u) = ev.get("utf8").and_then(|v| v.as_str()) {
            raw.push_str(u);
        }
        let text = clean_caption_text(&raw);
        if text.is_empty() {
            continue;
        }
        let start_ms = start.round() as i64;
        let mut end_ms = (start + dur).round() as i64;
        if end_ms <= start_ms {
            end_ms = start_ms + 1500;
        }
        out.push(RawCue {
            start_ms,
            end_ms,
            text,
        });
    }
    out.sort_by_key(|c| (c.start_ms, c.end_ms));
    out
}

fn attr_f64(open_tag: &str, name: &str) -> Option<f64> {
    let needle = format!("{name}=\"");
    let i = open_tag.find(&needle)? + needle.len();
    let rest = &open_tag[i..];
    let end = rest.find('"')?;
    rest[..end].trim().parse::<f64>().ok()
}

/// Parse YouTube timedtext XML: srv1 `<text start="s" dur="s">…</text>` and srv3
/// `<p t="ms" d="ms"><s>…</s></p>`.
pub fn parse_xml(body: &str) -> Vec<RawCue> {
    let mut out = Vec::new();
    let mut search = 0usize;
    while let Some(rel) = body[search..].find("<text") {
        let tag_start = search + rel;
        let open_end = match body[tag_start..].find('>') {
            Some(i) => tag_start + i,
            None => break,
        };
        let open = &body[tag_start..open_end];
        let close = match body[open_end + 1..].find("</text>") {
            Some(i) => open_end + 1 + i,
            None => break,
        };
        let inner = &body[open_end + 1..close];
        let text = clean_caption_text(inner);
        if !text.is_empty() {
            let start = attr_f64(open, "start").unwrap_or(0.0);
            let dur = attr_f64(open, "dur").unwrap_or(2.0);
            let start_ms = (start * 1000.0).round() as i64;
            let mut end_ms = ((start + dur) * 1000.0).round() as i64;
            if end_ms <= start_ms {
                end_ms = start_ms + 1500;
            }
            out.push(RawCue {
                start_ms,
                end_ms,
                text,
            });
        }
        search = close + "</text>".len();
    }
    if !out.is_empty() {
        out.sort_by_key(|c| (c.start_ms, c.end_ms));
        return out;
    }
    // srv3: <p t="ms" d="ms"> … </p> with nested <s> word timing tags.
    let mut search = 0usize;
    while let Some(rel) = body[search..].find("<p") {
        let tag_start = search + rel;
        let next = body.as_bytes().get(tag_start + 2).copied().unwrap_or(b' ');
        if !(next == b' ' || next == b'>' || next == b'\t' || next == b'\n') {
            search = tag_start + 2;
            continue;
        }
        let open_end = match body[tag_start..].find('>') {
            Some(i) => tag_start + i,
            None => break,
        };
        let open = &body[tag_start..open_end];
        let close = match body[open_end + 1..].find("</p>") {
            Some(i) => open_end + 1 + i,
            None => break,
        };
        let inner = &body[open_end + 1..close];
        let text = clean_caption_text(inner);
        if !text.is_empty() {
            let t = attr_f64(open, "t").unwrap_or(0.0);
            let d = attr_f64(open, "d").unwrap_or(1500.0);
            let start_ms = t.round() as i64;
            let mut end_ms = (t + d).round() as i64;
            if end_ms <= start_ms {
                end_ms = start_ms + 1500;
            }
            out.push(RawCue {
                start_ms,
                end_ms,
                text,
            });
        }
        search = close + "</p>".len();
    }
    out.sort_by_key(|c| (c.start_ms, c.end_ms));
    out
}

/// Auto-detect the caption body format (JSON3 when it starts with `{`, XML otherwise).
pub fn parse_captions_body(body: &str) -> Vec<RawCue> {
    let t = body.trim_start_matches('\u{feff}').trim_start();
    if t.is_empty() {
        return Vec::new();
    }
    if t.starts_with('{') {
        parse_json3(t)
    } else if t.starts_with('<') {
        parse_xml(t)
    } else {
        Vec::new()
    }
}

/// Merge short adjacent caption fragments into readable subtitle lines:
///   - merge when the previous line is under ~1.8 s (or the gap is under 400 ms),
///   - never past 6.0 s or ~85 characters,
///   - break on sentence-ending punctuation (`. ? ! …`),
///   - never bridge a gap longer than 1.2 s,
///   - and never let two cues overlap.
pub fn merge_cues(raw: Vec<RawCue>) -> Vec<Cue> {
    let mut out: Vec<Cue> = Vec::new();
    for c in raw {
        let text = c.text.trim().to_string();
        if text.is_empty() {
            continue;
        }
        let mut c_start = c.start_ms.max(0);
        let mut c_end = c.end_ms.max(c_start + 200);
        if let Some(last) = out.last_mut() {
            // Defensive: skip exact duplicate timestamps.
            if c_start < last.start_ms {
                continue;
            }
            let gap = c_start - last.end_ms; // negative when the fragments overlap
            let last_dur = last.end_ms - last.start_ms;
            let combined_end = c_end.max(last.end_ms);
            let combined_dur = combined_end - last.start_ms;
            let combined_len = last.text.chars().count() + 1 + text.chars().count();
            let can_merge = gap <= MERGE_MAX_GAP_MS
                && combined_dur <= MERGE_MAX_MS
                && combined_len <= MERGE_MAX_CHARS
                && !ends_sentence(&last.text)
                && (last_dur < MERGE_MIN_MS || gap <= MERGE_TIGHT_GAP_MS);
            if can_merge {
                last.text = join_text(&last.text, &text);
                last.original = last.text.clone();
                last.end_ms = combined_end;
                continue;
            }
            // The fragments overlap but did not merge: clip the previous cue so they never overlap.
            if last.end_ms > c_start {
                last.end_ms = c_start.max(last.start_ms + 200);
            }
        }
        if c_end <= c_start {
            c_end = c_start + 1500;
        }
        c_start = c_start.max(0);
        out.push(Cue {
            start_ms: c_start,
            end_ms: c_end,
            text: text.clone(),
            original: text,
        });
    }
    // Final overlap guard across the whole list.
    for i in 0..out.len().saturating_sub(1) {
        if out[i].end_ms > out[i + 1].start_ms {
            out[i].end_ms = out[i + 1].start_ms.max(out[i].start_ms + 1);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// SRT formatting + escaping helpers
// ---------------------------------------------------------------------------

pub fn srt_time(ms: i64) -> String {
    let ms = ms.max(0);
    let h = ms / 3_600_000;
    let m = (ms / 60_000) % 60;
    let s = (ms / 1000) % 60;
    let milli = ms % 1000;
    format!("{h:02}:{m:02}:{s:02},{milli:03}")
}

/// Render cues as a standard SubRip (.srt) document.
pub fn format_srt(cues: &[Cue]) -> String {
    let mut out = String::new();
    for (i, c) in cues.iter().enumerate() {
        let end = c.end_ms.max(c.start_ms + 200);
        let text = c.text.replace("\r\n", "\n").replace('\r', "\n");
        out.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            i + 1,
            srt_time(c.start_ms),
            srt_time(end),
            text.trim()
        ));
    }
    out
}

/// JSON string literal safe to embed inside an HTML `<script>` block (also escapes `<`, `>`,
/// `&` and the JS line separators so caption text can never break out of the script).
pub fn json_escape_js(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// HTML text escaping (for the page title and any inline text).
pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Standard base64 (used to inline the Vazirmatn font into the generated HTML page).
pub fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    let mut i = 0usize;
    while i + 3 <= data.len() {
        let n = ((data[i] as u32) << 16) | ((data[i + 1] as u32) << 8) | data[i + 2] as u32;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push(TABLE[(n & 63) as usize] as char);
        i += 3;
    }
    let rem = data.len() - i;
    if rem == 1 {
        let n = (data[i] as u32) << 16;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push('=');
        out.push('=');
    } else if rem == 2 {
        let n = ((data[i] as u32) << 16) | ((data[i + 1] as u32) << 8);
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push('=');
    }
    out
}

// ---------------------------------------------------------------------------
// Synced subtitle HTML player
// ---------------------------------------------------------------------------

const PLAYER_TEMPLATE: &str = r##"<!DOCTYPE html>
<html lang="en" dir="ltr" data-native="__NATIVE_ATTR__">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<meta name="referrer" content="strict-origin-when-cross-origin">
<title>Nava — YouTube Subtitles</title>
<style>
__FONT_CSS__
:root{--bone:#F2ECE1;--pill:rgba(11,12,14,.80);--rim:rgba(242,236,225,.20);}
*{box-sizing:border-box;-webkit-tap-highlight-color:transparent;}
html,body{margin:0;height:100%;background:#07080A;color:var(--bone);font-family:'Vazirmatn','Segoe UI',system-ui,-apple-system,sans-serif;overflow:hidden;}
#stage{position:relative;width:100vw;height:100vh;background:#07080A;}
#holder{position:absolute;inset:0;}
#player{position:absolute;inset:0;width:100%;height:100%;}
#player iframe{width:100%;height:100%;}
.topbar{position:absolute;top:0;left:0;right:0;display:flex;align-items:center;gap:8px;padding:10px 12px;z-index:30;background:linear-gradient(180deg,rgba(7,8,10,.86),rgba(7,8,10,0));pointer-events:none;}
.topbar>*{pointer-events:auto;}
.ttl{flex:1;min-width:0;font-size:13px;color:#A8B2C2;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;direction:ltr;text-align:left;}
.ctl{appearance:none;-webkit-appearance:none;border:1px solid var(--rim);background:rgba(17,19,24,.80);color:var(--bone);border-radius:999px;padding:7px 12px;font:600 13px 'Vazirmatn','Segoe UI',sans-serif;cursor:pointer;backdrop-filter:blur(8px);}
.ctl:hover{background:rgba(38,44,58,.92);border-color:rgba(242,236,225,.42);}
.ctl.on{background:#2F6FE4;border-color:#4C8DFF;color:#fff;}
#pill{position:absolute;left:50%;bottom:8.5%;transform:translateX(-50%);max-width:min(88vw,1100px);width:max-content;text-align:center;background:var(--pill);border:1px solid var(--rim);border-radius:14px;padding:10px 20px;backdrop-filter:blur(8px);z-index:20;display:none;box-shadow:0 6px 24px rgba(0,0,0,.45);pointer-events:none;}
#pill .tr{font-size:30px;line-height:1.45;font-weight:500;color:#F2ECE1;letter-spacing:.1px;white-space:pre-wrap;}
#pill .og{display:none;margin-top:4px;font-size:16px;line-height:1.4;color:#B8C0CE;opacity:.92;white-space:pre-wrap;}
#pill.bi .og{display:block;}
#pill.rtl{direction:rtl;unicode-bidi:plaintext;}
#pill.ltr{direction:ltr;}
#loading{position:absolute;left:50%;top:50%;transform:translate(-50%,-50%);font-size:14px;color:#8A909C;z-index:15;direction:ltr;}
#notice{position:absolute;left:50%;top:50%;transform:translate(-50%,-50%);max-width:min(86vw,560px);background:rgba(17,19,24,.95);border:1px solid rgba(226,199,153,.55);border-radius:16px;padding:18px 22px;text-align:center;z-index:40;display:none;direction:ltr;box-shadow:0 12px 40px rgba(0,0,0,.55);}
#notice.show{display:block;}
#notice h2{margin:0 0 6px;font-size:16px;color:#E2C799;}
#notice p{margin:0;font-size:14px;line-height:1.55;color:#F2ECE1;}
html[data-native="1"] #pill{display:none !important;}
</style>
</head>
<body>
<div id="stage">
<div id="holder"><div id="player"></div></div>
<div class="topbar">
<span class="ttl">__TITLE__</span>
<button class="ctl" id="btnFs" type="button">Fullscreen</button>
__EXTRA_CONTROLS__
</div>
<div id="loading">Loading video…</div>
<div id="notice"><h2 id="nTitle"></h2><p id="nText"></p></div>
<div id="pill" class="ltr"><div class="tr" id="tr"></div><div class="og" id="og"></div></div>
</div>
<script>
var NAVA={videoId:__VIDEO_ID__,target:"__TARGET__",origLang:"__ORIG_LANG__",native:__NATIVE_JS__,rtl:__RTL__,cues:__CUES__};
(function(){
  var cues=NAVA.cues||[];
  var player=null,ready=false,curIdx=-2,showOrig=false,fontPx=30;
  var tr=document.getElementById('tr'),og=document.getElementById('og'),pill=document.getElementById('pill');
  var loading=document.getElementById('loading'),notice=document.getElementById('notice');
  function hasRtl(s){return /[\u0600-\u06FF\u0750-\u077F\uFB50-\uFDFF\uFE70-\uFEFF]/.test(s||'');}
  function findCue(ms){var lo=0,hi=cues.length-1;while(lo<=hi){var mid=(lo+hi)>>1,c=cues[mid];if(ms<c.s)hi=mid-1;else if(ms>=c.e)lo=mid+1;else return mid;}return -1;}
  function showNotice(title,text){if(!notice)return;document.getElementById('nTitle').textContent=title;document.getElementById('nText').textContent=text;notice.className='show';}
  function applyCue(i){if(i===curIdx)return;curIdx=i;var c=i>=0?cues[i]:null;
    if(NAVA.native){try{if(window.NavaBridge&&NavaBridge.onCue){NavaBridge.onCue(c?c.t:'',c?c.o:'',c?(NAVA.rtl||hasRtl(c.t)):NAVA.rtl,!!c);}}catch(e){}return;}
    if(!c){pill.style.display='none';return;}
    pill.style.display='block';
    pill.className=(NAVA.rtl||hasRtl(c.t)?'rtl':'ltr')+(showOrig?' bi':'');
    tr.textContent=c.t;og.textContent=c.o||'';
    tr.style.fontSize=fontPx+'px';
  }
  setInterval(function(){if(!ready||!player||!player.getCurrentTime)return;var ms=Math.round(player.getCurrentTime()*1000);applyCue(findCue(ms));},100);
  window.__navaFont=function(d){fontPx=Math.max(16,Math.min(54,fontPx+d));if(!NAVA.native&&curIdx>=0){tr.style.fontSize=fontPx+'px';}};
  window.__navaToggleOrig=function(){showOrig=!showOrig;var b=document.getElementById('btnOrig');if(b){b.className='ctl'+(showOrig?' on':'');}if(!NAVA.native)applyCue(curIdx);};
  var bFs=document.getElementById('btnFs');
  if(bFs){bFs.addEventListener('click',function(){try{if(document.documentElement.requestFullscreen){document.documentElement.requestFullscreen();}else if(window.NavaBridge&&NavaBridge.toggleFullscreen){NavaBridge.toggleFullscreen();}}catch(e){}});}
  var bm=document.getElementById('btnMinus');if(bm){bm.addEventListener('click',function(){window.__navaFont(-3);});}
  var bp=document.getElementById('btnPlus');if(bp){bp.addEventListener('click',function(){window.__navaFont(3);});}
  var bo=document.getElementById('btnOrig');if(bo){bo.addEventListener('click',function(){window.__navaToggleOrig();});}
  window.onYouTubeIframeAPIReady=function(){
    player=new YT.Player('player',{videoId:NAVA.videoId,playerVars:{autoplay:1,controls:1,rel:0,modestbranding:1,playsinline:1,cc_load_policy:0,iv_load_policy:3,fs:1,origin:window.location.origin},events:{
      onReady:function(){ready=true;if(loading)loading.style.display='none';if(NAVA.native){try{if(window.NavaBridge&&NavaBridge.onReady)NavaBridge.onReady();}catch(e){}}},
      onStateChange:function(e){if(loading&&(e.data===1||e.data===2||e.data===3))loading.style.display='none';},
      onError:function(e){var code=e&&e.data;var t,m;
        if(code===101||code===150){t='Embedding disabled';m='Owner disabled embedding — you can still use the saved SRT subtitles.';}
        else if(code===100){t='Video unavailable';m='Video unavailable — check that the link is correct. You can still use the saved SRT subtitles.';}
        else{t='Playback error';m='YouTube player error '+code+' — you can still use the saved SRT subtitles.';}
        showNotice(t,m);
        if(NAVA.native){try{if(window.NavaBridge&&NavaBridge.onError)NavaBridge.onError(m);}catch(e){}}
      }
    }});
  };
})();
</script>
<script src="https://www.youtube.com/iframe_api"></script>
</body>
</html>
"##;

/// Build the complete self-contained synced-subtitle player HTML page.
/// `font_css` is the `@font-face` block (base64 data URI on Windows, `/font.ttf` on Android).
/// `native_bridge = true` hides the HTML pill and forwards the active cue to `NavaBridge`
/// (used by the Android WebView, whose native Vazirmatn pill stays on top even in fullscreen).
#[allow(clippy::too_many_arguments)]
pub fn build_player_html(
    video_id: &str,
    title: &str,
    cues: &[Cue],
    target: &str,
    source_lang: &str,
    font_css: &str,
    native_bridge: bool,
) -> String {
    let mut cues_json = String::with_capacity(cues.len() * 64 + 2);
    cues_json.push('[');
    for (i, c) in cues.iter().enumerate() {
        if i > 0 {
            cues_json.push(',');
        }
        cues_json.push_str(&format!(
            "{{\"s\":{},\"e\":{},\"t\":{},\"o\":{}}}",
            c.start_ms.max(0),
            c.end_ms.max(c.start_ms + 200),
            json_escape_js(&c.text),
            json_escape_js(&c.original)
        ));
    }
    cues_json.push(']');
    let extra_controls = if native_bridge {
        String::new()
    } else {
        "<button class=\"ctl\" id=\"btnMinus\" type=\"button\">A-</button><button class=\"ctl\" id=\"btnPlus\" type=\"button\">A+</button><button class=\"ctl\" id=\"btnOrig\" type=\"button\">Show original</button>".to_string()
    };
    let rtl = target.eq_ignore_ascii_case("fa");
    PLAYER_TEMPLATE
        .replace("__FONT_CSS__", font_css)
        .replace("__TITLE__", &escape_html(&format!("{title}  ·  Nava subtitles")))
        .replace("__EXTRA_CONTROLS__", &extra_controls)
        .replace("__VIDEO_ID__", &json_escape_js(video_id))
        .replace("__TARGET__", target)
        .replace(
            "__ORIG_LANG__",
            &source_lang.replace('"', "").replace('<', ""),
        )
        .replace("__NATIVE_ATTR__", if native_bridge { "1" } else { "0" })
        .replace("__NATIVE_JS__", if native_bridge { "true" } else { "false" })
        .replace("__RTL__", if rtl { "true" } else { "false" })
        .replace("__CUES__", &cues_json)
}

// ---------------------------------------------------------------------------
// Caption fetching over HTTP (WinHTTP / curl.exe through the proxy setting)
// ---------------------------------------------------------------------------

fn get_yt(url: &str, ua: &str, proxy: &ProxyConfig, headers: &str) -> Result<(u32, Vec<u8>), String> {
    net_fetch(url, ua, proxy, None, headers, 8000, 8000, 20000, YT_MAX_BODY)
        .map_err(|e| format!("network: {e}"))
}

fn post_yt(
    url: &str,
    ua: &str,
    proxy: &ProxyConfig,
    body: &str,
    headers: &str,
) -> Result<(u32, Vec<u8>), String> {
    net_fetch(
        url,
        ua,
        proxy,
        Some(body.as_bytes()),
        headers,
        8000,
        8000,
        20000,
        YT_MAX_BODY,
    )
    .map_err(|e| format!("network: {e}"))
}

/// Ask YouTube's player endpoint for the caption tracks:
/// ANDROID innertube client → WEB innertube client → watch page `ytInitialPlayerResponse`.
fn fetch_player_info(video_id: &str, proxy: &ProxyConfig) -> Result<PlayerInfo, String> {
    let mut errors: Vec<String> = Vec::new();
    let mut ok_without_captions: Option<PlayerInfo> = None;

    // 1. ANDROID innertube client (no JS/PO-token needed for captions in most regions).
    let android_body = format!(
        "{{\"context\":{{\"client\":{{\"clientName\":\"ANDROID\",\"clientVersion\":\"{ANDROID_CLIENT_VERSION}\",\"androidSdkVersion\":30,\"hl\":\"en\",\"gl\":\"US\",\"osName\":\"Android\",\"osVersion\":\"11\"}}}},\"videoId\":\"{video_id}\",\"contentCheckOk\":true,\"racyCheckOk\":true}}"
    );
    let android_headers = format!(
        "X-YouTube-Client-Name: 3\r\nX-YouTube-Client-Version: {ANDROID_CLIENT_VERSION}\r\nOrigin: https://www.youtube.com\r\n"
    );
    match post_yt(PLAYER_URL, UA_ANDROID, proxy, &android_body, &android_headers) {
        Ok((200, body)) => {
            let text = String::from_utf8_lossy(&body);
            if let Some(info) = parse_player_response(&text) {
                if info.status == "OK" {
                    if !info.tracks.is_empty() {
                        return Ok(info);
                    }
                    ok_without_captions.get_or_insert(info);
                } else {
                    errors.push(format!("android: {} {}", info.status, info.reason));
                }
            } else {
                errors.push("android: unreadable response".into());
            }
        }
        Ok((code, _)) => errors.push(format!("android: HTTP {code}")),
        Err(e) => errors.push(format!("android: {e}")),
    }

    // 2. WEB innertube client.
    let web_body = format!(
        "{{\"context\":{{\"client\":{{\"clientName\":\"WEB\",\"clientVersion\":\"{WEB_CLIENT_VERSION}\",\"hl\":\"en\",\"gl\":\"US\"}}}},\"videoId\":\"{video_id}\"}}"
    );
    let web_headers = format!(
        "X-YouTube-Client-Name: 1\r\nX-YouTube-Client-Version: {WEB_CLIENT_VERSION}\r\nOrigin: https://www.youtube.com\r\nReferer: https://www.youtube.com/\r\n"
    );
    match post_yt(PLAYER_URL, UA_WEB, proxy, &web_body, &web_headers) {
        Ok((200, body)) => {
            let text = String::from_utf8_lossy(&body);
            if let Some(info) = parse_player_response(&text) {
                if info.status == "OK" {
                    if !info.tracks.is_empty() {
                        return Ok(info);
                    }
                    ok_without_captions.get_or_insert(info);
                } else {
                    errors.push(format!("web: {} {}", info.status, info.reason));
                }
            } else {
                errors.push("web: unreadable response".into());
            }
        }
        Ok((code, _)) => errors.push(format!("web: HTTP {code}")),
        Err(e) => errors.push(format!("web: {e}")),
    }

    // 3. Watch page HTML → embedded ytInitialPlayerResponse JSON.
    let watch_url = format!("https://www.youtube.com/watch?v={video_id}&hl=en&bpctr=9999999999");
    let watch_headers =
        "Accept: text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8\r\nAccept-Language: en-US,en;q=0.9\r\n";
    match get_yt(&watch_url, UA_WEB, proxy, watch_headers) {
        Ok((200, body)) => {
            let html = String::from_utf8_lossy(&body);
            if let Some(json_text) = extract_yt_initial_player_response(&html) {
                if let Some(info) = parse_player_response(&json_text) {
                    if info.status == "OK" {
                        if !info.tracks.is_empty() {
                            return Ok(info);
                        }
                        ok_without_captions.get_or_insert(info);
                    } else {
                        errors.push(format!("watch: {} {}", info.status, info.reason));
                    }
                } else {
                    errors.push("watch: unreadable player response".into());
                }
            } else {
                errors.push("watch: ytInitialPlayerResponse not found".into());
            }
        }
        Ok((code, _)) => errors.push(format!("watch: HTTP {code}")),
        Err(e) => errors.push(format!("watch: {e}")),
    }

    if let Some(info) = ok_without_captions {
        return Ok(info);
    }
    let lower = errors.join(" | ").to_lowercase();
    if lower.contains("login_required") || lower.contains("not a bot") || lower.contains("sign in") {
        return Err("YouTube blocked the caption request (rate-limited / bot check) — try again in a few minutes.".into());
    }
    if lower.contains("age") && lower.contains("restrict") {
        return Err("This video is age-restricted — captions cannot be fetched.".into());
    }
    if lower.contains("unplayable") || lower.contains("error") && lower.contains("unavailable") {
        return Err("This video is unavailable — check the link.".into());
    }
    Err(format!("Could not fetch captions — {}", errors.join(" · ")))
}

fn fetch_caption_track(base_url: &str, proxy: &ProxyConfig) -> Result<Vec<RawCue>, String> {
    let mut url = if base_url.starts_with('/') {
        format!("https://www.youtube.com{base_url}")
    } else {
        base_url.to_string()
    };
    url = decode_entities(&url);
    let headers = "Accept: */*\r\nReferer: https://www.youtube.com/\r\nAccept-Language: en-US,en;q=0.9\r\n";
    let json3_url = if url.contains("fmt=") {
        url.clone()
    } else {
        format!("{url}&fmt=json3")
    };
    let last: String;
    match get_yt(&json3_url, UA_WEB, proxy, headers) {
        Ok((200, body)) if !body.is_empty() => {
            let text = String::from_utf8_lossy(&body);
            let cues = parse_captions_body(&text);
            if !cues.is_empty() {
                return Ok(cues);
            }
            last = "caption body was empty".into();
        }
        Ok((code, _)) => last = format!("HTTP {code}"),
        Err(e) => last = e,
    }
    // Fallback: the original baseUrl returns timedtext XML by default.
    match get_yt(&url, UA_WEB, proxy, headers) {
        Ok((200, body)) if !body.is_empty() => {
            let text = String::from_utf8_lossy(&body);
            let cues = parse_captions_body(&text);
            if !cues.is_empty() {
                return Ok(cues);
            }
        }
        _ => {}
    }
    Err(format!("YouTube returned no caption text ({last})"))
}

/// Fetch + pick a track + parse/merge captions for `video_id`. Blocking (worker thread).
pub fn fetch_captions(
    video_id: &str,
    target: &str,
    proxy_raw: &str,
) -> Result<FetchOutcome, String> {
    let proxy = parse_proxy(proxy_raw)?;
    let info = fetch_player_info(video_id, &proxy)?;
    if info.status != "OK" {
        let reason = if info.reason.trim().is_empty() {
            info.status.clone()
        } else {
            info.reason.clone()
        };
        return Err(format!("YouTube says the video is not playable — {reason}"));
    }
    if info.tracks.is_empty() {
        return Err("This video has no captions (or the owner disabled them).".into());
    }
    let (idx, already) = pick_track(&info.tracks, target).ok_or_else(|| {
        "This video has no captions (or the owner disabled them).".to_string()
    })?;
    let track = &info.tracks[idx];
    let raw = fetch_caption_track(&track.base_url, &proxy)?;
    let merged = merge_cues(raw);
    if merged.is_empty() {
        return Err("Captions are empty for this video.".into());
    }
    let title = if info.title.trim().is_empty() {
        format!("YouTube · {video_id}")
    } else {
        info.title.trim().to_string()
    };
    let source_lang = normalize_lang(&track.lang)
        .map(|s| s.to_string())
        .unwrap_or_else(|| track.lang.clone());
    Ok(FetchOutcome {
        title,
        source_lang,
        already_target: already,
        cues: merged
            .into_iter()
            .map(|c| RawCue {
                start_ms: c.start_ms,
                end_ms: c.end_ms,
                text: c.text,
            })
            .collect(),
    })
}

// ---------------------------------------------------------------------------
// Direct YouTube search (no API key): InnerTube WEB search + ytInitialData fallback
// ---------------------------------------------------------------------------

fn percent_encode(s: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(s.len() * 3);
    for &b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push_str("%20"),
            _ => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 15) as usize] as char);
            }
        }
    }
    out
}

/// Blocking YouTube search: first the InnerTube `youtubei/v1/search` WEB endpoint, then the public
/// results page with its embedded `ytInitialData` JSON. Uses `net_fetch`, so the optional proxy
/// from `Net / AI` (WinHTTP or `curl.exe` for SOCKS5) applies exactly like caption downloads.
pub fn search_videos(query: &str, proxy_raw: &str) -> Result<Vec<VideoResult>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Err("Type something to search.".to_string());
    }
    let proxy = parse_proxy(proxy_raw)?;
    let mut errors: Vec<String> = Vec::new();

    // 1. InnerTube WEB search POST.
    let body = format!(
        "{{\"context\":{{\"client\":{{\"clientName\":\"WEB\",\"clientVersion\":\"{WEB_CLIENT_VERSION}\",\"hl\":\"en\",\"gl\":\"US\"}}}},\"query\":{}}}",
        json_escape_js(q)
    );
    let headers = format!(
        "Content-Type: application/json\r\nX-YouTube-Client-Name: 1\r\nX-YouTube-Client-Version: {WEB_CLIENT_VERSION}\r\nOrigin: https://www.youtube.com\r\nReferer: https://www.youtube.com/\r\nAccept-Language: en-US,en;q=0.9\r\n"
    );
    match post_yt(
        "https://www.youtube.com/youtubei/v1/search?prettyPrint=false",
        UA_WEB,
        &proxy,
        &body,
        &headers,
    ) {
        Ok((200, bytes)) => {
            let text = String::from_utf8_lossy(&bytes);
            let items = parse_search_results(&text);
            if !items.is_empty() {
                return Ok(items);
            }
            errors.push("innertube: no results".into());
        }
        Ok((code, _)) => errors.push(format!("innertube: HTTP {code}")),
        Err(e) => errors.push(format!("innertube: {e}")),
    }

    // 2. Public results page fallback: ytInitialData inside the HTML.
    let url = format!(
        "https://www.youtube.com/results?search_query={}&hl=en&gl=US",
        percent_encode(q)
    );
    let page_headers = "Accept: text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8\r\nAccept-Language: en-US,en;q=0.9\r\n";
    match get_yt(&url, UA_WEB, &proxy, page_headers) {
        Ok((200, bytes)) => {
            let html = String::from_utf8_lossy(&bytes);
            if let Some(json) = extract_yt_initial_data(&html) {
                let items = parse_search_results(&json);
                if !items.is_empty() {
                    return Ok(items);
                }
                errors.push("page: no results".into());
            } else {
                errors.push("page: search response not found".into());
            }
        }
        Ok((code, _)) => errors.push(format!("page: HTTP {code}")),
        Err(e) => errors.push(format!("page: {e}")),
    }

    Err(format!("Search failed — {}", errors.join(" · ")))
}

/// Start a YouTube search on a background thread; progress / results land in `AppState`
/// (`yt_searching`, `yt_results`, `yt_search_error`). A stale reply (another search was started
/// in the meantime) is dropped.
pub fn start_search(state: Arc<Mutex<AppState>>, query: String, proxy_raw: String) {
    {
        let mut st = lock(&state);
        st.yt_results.clear();
        st.yt_searching = true;
        st.yt_search_error.clear();
        st.yt_phase = 0;
        st.yt_progress = 0.0;
        st.yt_status.clear();
        st.yt_detail.clear();
        st.yt_url = query.clone();
        st.bump();
    }
    std::thread::spawn(move || {
        let res = search_videos(&query, &proxy_raw);
        let mut st = lock(&state);
        if st.yt_url != query {
            return;
        }
        st.yt_searching = false;
        match res {
            Ok(items) => {
                st.yt_results = items;
                st.yt_search_error.clear();
            }
            Err(e) => {
                st.yt_results.clear();
                st.yt_search_error = e;
            }
        }
        st.bump();
    });
}

// ---------------------------------------------------------------------------
// Background translation worker + AppState progress
// ---------------------------------------------------------------------------

fn set_state(
    state: &Arc<Mutex<AppState>>,
    phase: u8,
    progress: f32,
    status: &str,
    detail: &str,
) {
    let mut st = lock(state);
    st.yt_phase = phase;
    st.yt_progress = progress.clamp(0.0, 1.0);
    st.yt_status = status.to_string();
    st.yt_detail = detail.to_string();
    st.bump();
}

/// Start translating `video_id` into `target` on a background thread. Progress is published in
/// `AppState` (`yt_phase`, `yt_progress`, `yt_status`, `yt_detail`).
pub fn start_translation(
    state: Arc<Mutex<AppState>>,
    video_id: String,
    target: String,
    proxy_raw: String,
    gemini_key: String,
) {
    *result_lock() = None;
    {
        let mut st = lock(&state);
        st.yt_search_error.clear();
        st.yt_phase = 1;
        st.yt_progress = 0.0;
        st.yt_status = "Fetching captions…".to_string();
        st.yt_detail = format!("Video {video_id} · YouTube");
        st.yt_video_id = video_id.clone();
        st.yt_target = target.clone();
        st.bump();
    }
    std::thread::spawn(move || {
        run_translation(state, video_id, target, proxy_raw, gemini_key);
    });
}

fn run_translation(
    state: Arc<Mutex<AppState>>,
    video_id: String,
    target: String,
    proxy_raw: String,
    gemini_key: String,
) {
    let fetched = match fetch_captions(&video_id, &target, &proxy_raw) {
            Ok(f) => f,
            Err(e) => {
                set_state(&state, 4, 0.0, &e, "");
                return;
            }
        };
    let n = fetched.cues.len();
    let tgt = target.to_ascii_lowercase();
    let tgt_upper = tgt.to_ascii_uppercase();
    let src_upper = normalize_lang(&fetched.source_lang)
        .unwrap_or(fetched.source_lang.as_str())
        .to_ascii_uppercase();
    let title_detail = if fetched.title.chars().count() > 48 {
        format!("{}…", fetched.title.chars().take(47).collect::<String>())
    } else {
        fetched.title.clone()
    };

    let mut cues: Vec<Cue> = Vec::with_capacity(n);
    let mut failed = 0usize;
    let note: String;

    if fetched.already_target {
        for c in &fetched.cues {
            cues.push(Cue {
                start_ms: c.start_ms,
                end_ms: c.end_ms,
                text: c.text.clone(),
                original: c.text.clone(),
            });
        }
        note = format!("{n} lines · already in {tgt_upper}");
    } else {
        let Some(src_norm) = normalize_lang(&fetched.source_lang) else {
            set_state(
                &state,
                4,
                0.0,
                &format!(
                    "This video's captions are in '{}' — the offline translator supports English, Persian and Turkish.",
                    fetched.source_lang
                ),
                &title_detail,
            );
            return;
        };
        if src_norm == tgt.as_str() {
            for c in &fetched.cues {
                cues.push(Cue {
                    start_ms: c.start_ms,
                    end_ms: c.end_ms,
                    text: c.text.clone(),
                    original: c.text.clone(),
                });
            }
            note = format!("{n} lines · already in {tgt_upper}");
        } else {
            // Kick off the background tinytranslate pack download when the packs are missing;
            // until they arrive the existing online chain takes over line by line.
            crate::engine::trigger_local_translator_download(&state);
            let local_dir = crate::localtr::models_dir();
            let mut online_broken = false;
            for (i, c) in fetched.cues.iter().enumerate() {
                let pct = ((i as f32 / n as f32) * 100.0).round() as u32;
                set_state(
                    &state,
                    2,
                    i as f32 / n as f32,
                    &format!("Translating {pct}% ({i} / {n} lines)…"),
                    &title_detail,
                );
                let mut translated: Option<String> = None;
                if crate::localtr::pair_ready(&local_dir, src_norm, &tgt) {
                    if let Ok(t) = crate::localtr::translate(&c.text, src_norm, &tgt, false) {
                        let t = t.trim().to_string();
                        if !t.is_empty() {
                            translated = Some(t);
                        }
                    }
                }
                if translated.is_none() && !online_broken {
                    match crate::translate::translate(&c.text, src_norm, &tgt, &proxy_raw, &gemini_key) {
                        Ok(t) if !t.text.trim().is_empty() => {
                            translated = Some(t.text.trim().to_string());
                        }
                        _ => {
                            online_broken = true;
                        }
                    }
                }
                let text = match translated {
                    Some(t) => t,
                    None => {
                        failed += 1;
                        c.text.clone()
                    }
                };
                cues.push(Cue {
                    start_ms: c.start_ms,
                    end_ms: c.end_ms,
                    text,
                    original: c.text.clone(),
                });
            }
            if failed == n {
                set_state(
                    &state,
                    4,
                    0.0,
                    "Translation failed — no translation engine was available (offline packs missing and online blocked).",
                    &title_detail,
                );
                return;
            }
            note = if failed > 0 {
                format!("{n} lines · {failed} kept in original · {src_upper} → {tgt_upper}")
            } else {
                format!("{n} lines · {src_upper} → {tgt_upper}")
            };
        }
    }

    let srt = format_srt(&cues);
    let data = PlayerData {
        video_id: video_id.clone(),
        title: fetched.title.clone(),
        target: tgt.clone(),
        source_lang: fetched.source_lang.clone(),
        cues,
        srt,
    };
    *result_lock() = Some(data);
    set_state(&state, 3, 1.0, "Ready!", &note);
}

/// True when a translated result is waiting to be opened or saved.
pub fn has_result() -> bool {
    result_lock().is_some()
}

// ---------------------------------------------------------------------------
// Local HTTP server for the generated player page
// ---------------------------------------------------------------------------

static SERVER_PORT: Mutex<Option<u16>> = Mutex::new(None);
static PAGE: Mutex<String> = Mutex::new(String::new());

fn serve_conn(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let mut buf = [0u8; 8192];
    let n = stream.read(&mut buf).unwrap_or(0);
    if n == 0 {
        return;
    }
    let req = String::from_utf8_lossy(&buf[..n]);
    let first = req.lines().next().unwrap_or("");
    let path = first.split_whitespace().nth(1).unwrap_or("/");
    let (status, ctype, body): (&str, &str, Vec<u8>) = if path.starts_with("/font.ttf") {
        ("200 OK", "font/ttf", VAZIR_MEDIUM.to_vec())
    } else if path.starts_with("/player") || path == "/" || path.starts_with("/?") {
        let page = PAGE.lock().unwrap_or_else(|e| e.into_inner()).clone();
        ("200 OK", "text/html; charset=utf-8", page.into_bytes())
    } else if path.starts_with("/favicon") {
        ("204 No Content", "image/x-icon", Vec::new())
    } else {
        ("404 Not Found", "text/plain; charset=utf-8", b"not found".to_vec())
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\nAccess-Control-Allow-Origin: *\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&body);
    let _ = stream.flush();
}

fn ensure_server() -> Result<u16, String> {
    let mut guard = SERVER_PORT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(port) = *guard {
        return Ok(port);
    }
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| format!("local server: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("local server address: {e}"))?
        .port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            serve_conn(stream);
        }
    });
    *guard = Some(port);
    Ok(port)
}

/// Build the synced player HTML for the latest result, serve it on 127.0.0.1 and open it in the
/// default browser. Returns the URL that was opened.
pub fn open_player() -> Result<String, String> {
    let data = result_lock()
        .clone()
        .ok_or_else(|| "Translate a video first.".to_string())?;
    let font_css = format!(
        "@font-face{{font-family:'Vazirmatn';src:url(data:font/ttf;base64,{}) format('truetype');font-weight:500;font-display:swap;}}",
        base64_encode(VAZIR_MEDIUM)
    );
    let html = build_player_html(
        &data.video_id,
        &data.title,
        &data.cues,
        &data.target,
        &data.source_lang,
        &font_css,
        false,
    );
    *PAGE.lock().unwrap_or_else(|e| e.into_inner()) = html;
    let port = ensure_server()?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let url = format!("http://127.0.0.1:{port}/player.html?t={nonce}");
    crate::update::open_url(&url);
    Ok(url)
}

/// Save the latest translated subtitles as `Downloads\Nava-<videoId>-<lang>.srt` (falls back to
/// the temp folder when Downloads does not exist). Returns the written path.
pub fn save_srt() -> Result<PathBuf, String> {
    let data = result_lock()
        .clone()
        .ok_or_else(|| "Translate a video first.".to_string())?;
    let file_name = format!("Nava-{}-{}.srt", data.video_id, data.target);
    let downloads = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .map(|p| p.join("Downloads"))
        .filter(|p| p.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let path = downloads.join(&file_name);
    std::fs::write(&path, data.srt.as_bytes())
        .map_err(|e| format!("Could not save {}: {e}", path.display()))?;
    Ok(path)
}

/// Reveal a saved file in Explorer (selects it in its folder).
pub fn reveal_in_explorer(path: &Path) {
    let arg = format!("/select,{}", path.display());
    let _ = std::process::Command::new("explorer.exe").arg(arg).spawn();
}

// ---------------------------------------------------------------------------
// Offline self-test (run by `--selftest` in CI; no network needed)
// ---------------------------------------------------------------------------

pub fn selftest() -> Result<String, String> {
    let mut count = 0usize;
    let mut check = |cond: bool, what: &str| -> Result<(), String> {
        count += 1;
        if cond {
            Ok(())
        } else {
            Err(format!("youtube selftest failed: {what}"))
        }
    };

    // 1. URL parsing — all link shapes + junk rejection.
    let id = "dQw4w9WgXcQ";
    for (input, expected) in [
        ("https://www.youtube.com/watch?v=dQw4w9WgXcQ", Some(id)),
        ("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42s", Some(id)),
        ("https://youtu.be/dQw4w9WgXcQ?t=42", Some(id)),
        ("https://www.youtube.com/shorts/dQw4w9WgXcQ?si=abc", Some(id)),
        ("https://m.youtube.com/watch?v=dQw4w9WgXcQ&list=PL123", Some(id)),
        ("https://www.youtube.com/live/dQw4w9WgXcQ?si=xyz", Some(id)),
        ("https://www.youtube.com/embed/dQw4w9WgXcQ", Some(id)),
        ("watch this https://youtu.be/dQw4w9WgXcQ lol", Some(id)),
        ("dQw4w9WgXcQ", Some(id)),
        ("https://example.com/watch?v=dQw4w9WgXcQ", None),
        ("https://www.youtube.com/watch?v=short", None),
        ("not a link at all", None),
        ("", None),
    ] {
        let got = extract_video_id(input);
        check(
            got.as_deref() == expected,
            &format!("extract_video_id({input:?}) = {got:?}"),
        )?;
    }

    // 1b. Search input detection + search-result parsing (offline, no network).
    check(
        parse_youtube_input("https://youtu.be/dQw4w9WgXcQ") == YouTubeInput::Video(id.into()),
        "parse_youtube_input: link",
    )?;
    check(
        parse_youtube_input("lofi hip hop radio") == YouTubeInput::Search("lofi hip hop radio".into()),
        "parse_youtube_input: query",
    )?;
    check(
        parse_youtube_input("https://example.com/watch?v=dQw4w9WgXcQ") == YouTubeInput::Invalid,
        "parse_youtube_input: non-YouTube link",
    )?;
    check(parse_youtube_input("   ") == YouTubeInput::Invalid, "parse_youtube_input: blank")?;
    let search_json = r#"{"contents":{"twoColumnSearchResultsRenderer":{"primaryContents":{"sectionListRenderer":{"contents":[{"itemSectionRenderer":{"contents":[{"videoRenderer":{"videoId":"dQw4w9WgXcQ","title":{"runs":[{"text":"Rick "},{"text":"Astley"}]},"ownerText":{"runs":[{"text":"Rick Astley"}]},"lengthText":{"simpleText":"3:33"},"shortViewCountText":{"simpleText":"1.6B views"}}},{"videoRenderer":{"videoId":"short","title":{"simpleText":"skip me"}}}]}}]}}}}}"#;
    let sr = parse_search_results(search_json);
    check(
        sr.len() == 1
            && sr[0].video_id == "dQw4w9WgXcQ"
            && sr[0].title == "Rick Astley"
            && sr[0].channel == "Rick Astley"
            && sr[0].duration == "3:33"
            && sr[0].views == "1.6B views",
        "parse_search_results sample",
    )?;
    let sdata_ok = extract_yt_initial_data(
        r#"<script>var ytInitialData = {"contents":{"a":1},"s":"x } y"};</script>"#,
    )
    .and_then(|j| crate::translate::parse_json(&j))
    .map(|j| j.get("s").and_then(|v| v.as_str()) == Some("x } y"))
    .unwrap_or(false);
    check(sdata_ok, "extract_yt_initial_data balanced braces")?;

    // 2. JSON3 parsing + sentence merging + no overlaps.
    let json3 = r#"{"wireMagic":"pb3","events":[
      {"tStartMs":0,"dDurationMs":900,"segs":[{"utf8":"Hello"}]},
      {"tStartMs":950,"dDurationMs":900,"segs":[{"utf8":"everyone"}]},
      {"tStartMs":1900,"dDurationMs":800,"segs":[{"utf8":"and welcome"}]},
      {"tStartMs":2700,"dDurationMs":700,"segs":[{"utf8":"back."}]},
      {"tStartMs":5000,"dDurationMs":1000,"segs":[{"utf8":"Today"}]},
      {"tStartMs":6020,"dDurationMs":900,"segs":[{"utf8":"we talk"}]},
      {"tStartMs":9500,"dDurationMs":2000,"segs":[{"utf8":"about robots &amp; AI\nfor a while"}]},
      {"tStartMs":12000,"dDurationMs":600,"aAppend":1,"segs":[{"utf8":"\n"}]}
    ]}"#;
    let raw = parse_json3(json3);
    check(raw.len() == 7, "json3 cue count (newline-only event skipped)")?;
    check(raw[0].text == "Hello" && raw[0].start_ms == 0, "json3 first cue")?;
    check(raw[6].text.contains("&") && raw[6].text.contains("AI for a while"), "html entity + newline cleaning")?;
    let merged = merge_cues(raw);
    check(merged.len() >= 2 && merged.len() < 7, "merge reduced fragmented cues")?;
    check(
        merged[0].text == "Hello everyone and welcome back." && merged[0].start_ms == 0 && merged[0].end_ms == 3400,
        "short fragments merged into one sentence with exact span",
    )?;
    check(
        merged[0].end_ms < 5000 && merged[1].start_ms >= 5000,
        "long gap (>1.2s) breaks the line",
    )?;
    check(
        merged[1].text == "Today we talk" && merged[1].end_ms == 6920,
        "tight-gap fragments merge",
    )?;
    check(merged.len() == 3, "sample has 3 merged lines")?;
    let mut prev_end = -1i64;
    for c in &merged {
        check(c.start_ms < c.end_ms, "cue start < end")?;
        check(c.start_ms >= prev_end, "merged cues never overlap")?;
        check(c.text.chars().count() <= MERGE_MAX_CHARS + 4, "line length bounded")?;
        check(c.end_ms - c.start_ms <= MERGE_MAX_MS, "line duration bounded")?;
        prev_end = c.end_ms;
    }
    // Overlapping raw fragments must never leak into the merged list.
    let overlapped = merge_cues(vec![
        RawCue { start_ms: 0, end_ms: 2000, text: "First part".into() },
        RawCue { start_ms: 500, end_ms: 2500, text: "second part.".into() },
        RawCue { start_ms: 900, end_ms: 3000, text: "Third completely different sentence here.".into() },
    ]);
    for i in 0..overlapped.len().saturating_sub(1) {
        check(overlapped[i].end_ms <= overlapped[i + 1].start_ms, "overlap guard")?;
    }

    // 3. XML (srv1 + srv3) parsing.
    let xml = r#"<?xml version="1.0" encoding="utf-8" ?><transcript><text start="1.0" dur="2.5">Hello &amp; welcome
friend</text><text start="3.5" dur="1.5">It&#39;s &quot;fine&quot;</text></transcript>"#;
    let x = parse_xml(xml);
    check(x.len() == 2, "xml cue count")?;
    check(
        x[0].start_ms == 1000 && x[0].end_ms == 3500 && x[0].text == "Hello & welcome friend",
        "xml first cue timings + entities",
    )?;
    check(x[1].text == "It's \"fine\"", "xml numeric entities")?;
    let xml3 = r#"<timedtext format="3"><body><p t="1000" d="2000"><s>Hi</s><s> there</s></p><p t="3500" d="1500">Bye now</p></body></timedtext>"#;
    let x3 = parse_xml(xml3);
    check(x3.len() == 2 && x3[0].text == "Hi there" && x3[0].start_ms == 1000 && x3[0].end_ms == 3000, "srv3 xml")?;

    // 4. Track preference + player response parsing.
    let player = r#"{"playabilityStatus":{"status":"OK"},"videoDetails":{"title":"Demo Video"},"captions":{"playerCaptionsTracklistRenderer":{"captionTracks":[
      {"baseUrl":"https://www.youtube.com/api/timedtext?v=x&lang=es","languageCode":"es","name":{"simpleText":"Spanish (auto-generated)"},"vssId":"a.es","kind":"asr"},
      {"baseUrl":"https://www.youtube.com/api/timedtext?v=x&lang=en&kind=asr","languageCode":"en","name":{"runs":[{"text":"English (auto-generated)"}]},"vssId":"a.en","kind":"asr"},
      {"baseUrl":"https://www.youtube.com/api/timedtext?v=x&lang=en","languageCode":"en","name":{"simpleText":"English"},"vssId":".en"}
    ]}}}"#;
    let info = parse_player_response(player).ok_or("player response parse failed")?;
    check(info.title == "Demo Video" && info.status == "OK", "player response title/status")?;
    check(info.tracks.len() == 3 && info.tracks[0].is_auto && !info.tracks[2].is_auto, "track flags")?;
    check(info.tracks[1].name == "English (auto-generated)", "track name runs")?;
    check(pick_track(&info.tracks, "fa") == Some((2, false)), "prefers manual English when no target track")?;
    check(pick_track(&info.tracks, "es") == Some((0, true)), "target-language track used directly")?;
    let fa_player = r#"{"playabilityStatus":{"status":"OK"},"captions":{"playerCaptionsTracklistRenderer":{"captionTracks":[
      {"baseUrl":"https://x/?lang=fa&kind=asr","languageCode":"fa","kind":"asr","vssId":"a.fa"},
      {"baseUrl":"https://x/?lang=fa","languageCode":"fa","vssId":".fa"}
    ]}}}"#;
    let finfo = parse_player_response(fa_player).ok_or("fa player parse failed")?;
    check(pick_track(&finfo.tracks, "fa") == Some((1, true)), "manual target track beats auto")?;
    check(pick_track(&[], "fa").is_none(), "empty track list")?;

    // 5. Watch-page ytInitialPlayerResponse extraction (balanced braces + strings).
    let html = r#"<html><script>var ytInitialPlayerResponse = {"playabilityStatus":{"status":"OK"},"videoDetails":{"title":"A } brace \"in\" title"},"nested":{"a":[1,2,{"b":")"}]}};</script></html>"#;
    let pr_json = extract_yt_initial_player_response(html).ok_or("ytInitialPlayerResponse not extracted")?;
    let pinfo = parse_player_response(&pr_json).ok_or("extracted player json did not parse")?;
    check(pinfo.title == "A } brace \"in\" title" && pinfo.status == "OK", "extracted player response")?;

    // 6. SRT formatting.
    check(srt_time(125000) == "00:02:05,000", "srt_time")?;
    check(srt_time(3_723_456) == "01:02:03,456", "srt_time hours")?;
    let srt = format_srt(&[
        Cue { start_ms: 1000, end_ms: 3500, text: "Hello".into(), original: "Hello".into() },
        Cue { start_ms: 4000, end_ms: 6000, text: "سلام".into(), original: "Hi".into() },
    ]);
    check(
        srt == "1\n00:00:01,000 --> 00:00:03,500\nHello\n\n2\n00:00:04,000 --> 00:00:06,000\nسلام\n\n",
        "srt output",
    )?;

    // 7. Escaping.
    check(decode_entities("&amp;&#39;&quot;&#x41;") == "&'\"A", "decode_entities")?;
    check(escape_html("<a & \"b\">'") == "&lt;a &amp; &quot;b&quot;&gt;&#39;", "escape_html")?;
    let hostile = "</script><script>alert(1)</script>\u{2028}&\"\\";
    let js = json_escape_js(hostile);
    check(!js.contains("</script") && !js.contains("alert(1)</script"), "script-breakout escaping")?;
    check(js.contains("\\u003c/script\\u003e") && js.contains("\\u2028") && js.contains("\\u0026"), "unicode escapes present")?;
    check(base64_encode(b"Man") == "TWFu" && base64_encode(b"Ma") == "TWE=" && base64_encode(b"M") == "TQ==", "base64")?;

    // 8. Player HTML builder.
    let font_css = "@font-face{font-family:'Vazirmatn';src:url(/font.ttf) format('truetype');}";
    let html2 = build_player_html(
        "dQw4w9WgXcQ",
        "Cats & <Dogs>",
        &[
            Cue { start_ms: 0, end_ms: 1800, text: "سلام دنیا".into(), original: "Hello world".into() },
            Cue { start_ms: 2000, end_ms: 4000, text: "خط دوم".into(), original: "Second line".into() },
        ],
        "fa",
        "en",
        font_css,
        false,
    );
    check(html2.contains("videoId:\"dQw4w9WgXcQ\"") && html2.contains("Cats &amp; &lt;Dogs&gt;"), "html video id + title")?;
    check(html2.contains("\"s\":0,\"e\":1800,\"t\":\"سلام دنیا\",\"o\":\"Hello world\""), "html embedded cues")?;
    check(html2.contains("Owner disabled embedding — you can still use the saved SRT subtitles."), "101/150 notice")?;
    check(html2.contains("@font-face") && html2.contains("https://www.youtube.com/iframe_api"), "font + iframe api")?;
    check(!html2.contains("__CUES__") && !html2.contains("__TITLE__"), "placeholders replaced")?;
    check(build_player_html("v", "t", &[], "fa", "en", font_css, true).contains("data-native=\"1\""), "native bridge variant")?;
    check(html2.contains("data-native=\"0\"") && html2.contains("native:false"), "windows variant keeps its own subtitle pill")?;

    Ok(format!("youtube_selftest_ok checks={count}\n"))
}
