//! Lightweight transcription history.
//!
//! Stored as plain UTF-8 JSON Lines in `%APPDATA%\Nava\history.jsonl`, one object per line:
//! `{"ts":1766335123,"lang":"fa","text":"..."}` (ts = Unix seconds).
//! Entries older than 5 days are removed automatically (on startup and after every save),
//! the list is capped at 500 entries, and every write is atomic (`.tmp` + rename).

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::state::data_dir;

pub const MAX_AGE_SECS: i64 = 5 * 24 * 60 * 60;
pub const MAX_ENTRIES: usize = 500;

#[derive(Clone, Debug)]
pub struct Entry {
    pub ts: i64,
    pub lang: String,
    pub text: String,
}

pub fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn history_path() -> PathBuf {
    data_dir().join("history.jsonl")
}

// ---------------------------------------------------------------------------
// Minimal JSON string escaping (no external dependencies)
// ---------------------------------------------------------------------------

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if c == '\u{2028}' || c == '\u{2029}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn json_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('/') => out.push('/'),
            Some('b') => out.push('\u{0008}'),
            Some('f') => out.push('\u{000C}'),
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    Some(ch) => out.push(ch),
                    None => out.push(' '),
                }
            }
            Some(other) => out.push(other),
            None => break,
        }
    }
    out
}

fn field_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let start = line.find(key)? + key.len();
    let rest = line[start..].trim_start();
    let rest = rest.strip_prefix(':')?;
    Some(rest.trim_start())
}

fn parse_string_field(line: &str, key: &str) -> Option<String> {
    let v = field_value(line, key)?;
    let bytes = v.as_bytes();
    if bytes.first() != Some(&b'"') {
        return None;
    }
    let mut i = 1;
    let mut escaped = false;
    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            escaped = false;
        } else if b == b'\\' {
            escaped = true;
        } else if b == b'"' {
            return Some(json_unescape(&v[1..i]));
        }
        i += 1;
    }
    None
}

fn parse_number_field(line: &str, key: &str) -> Option<i64> {
    let v = field_value(line, key)?;
    let end = v
        .find(|c: char| !c.is_ascii_digit() && c != '-')
        .unwrap_or(v.len());
    v[..end].parse::<i64>().ok()
}

fn parse_line(line: &str) -> Option<Entry> {
    let line = line.trim();
    if !line.starts_with('{') || !line.ends_with('}') {
        return None;
    }
    let ts = parse_number_field(line, "\"ts\"")?;
    let lang = parse_string_field(line, "\"lang\"").unwrap_or_default();
    let text = parse_string_field(line, "\"text\"")?;
    if text.trim().is_empty() {
        return None;
    }
    Some(Entry {
        ts,
        lang,
        text,
    })
}

// ---------------------------------------------------------------------------
// Storage
// ---------------------------------------------------------------------------

/// Read the file as stored (oldest first). Malformed lines are skipped.
fn load_file() -> Vec<Entry> {
    let Ok(text) = fs::read_to_string(history_path()) else {
        return Vec::new();
    };
    text.lines().filter_map(parse_line).collect()
}

fn is_fresh(e: &Entry, now: i64) -> bool {
    now.saturating_sub(e.ts) <= MAX_AGE_SECS && !e.text.trim().is_empty()
}

fn write_atomic(entries: &[Entry]) -> bool {
    let path = history_path();
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let mut body = String::new();
    for e in entries {
        body.push_str(&format!(
            "{{\"ts\":{},\"lang\":\"{}\",\"text\":\"{}\"}}\n",
            e.ts,
            json_escape(&e.lang),
            json_escape(&e.text)
        ));
    }
    let tmp = path.with_extension("jsonl.tmp");
    let ok = fs::File::create(&tmp)
        .and_then(|mut f| {
            f.write_all(body.as_bytes())?;
            f.sync_all()
        })
        .is_ok();
    if !ok {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    if fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    true
}

/// Entries for display: only the last 5 days, newest first.
pub fn load() -> Vec<Entry> {
    let now = now_secs();
    let mut out: Vec<Entry> = load_file()
        .into_iter()
        .filter(|e| is_fresh(e, now))
        .collect();
    out.sort_by(|a, b| b.ts.cmp(&a.ts));
    out
}

/// Remove entries older than 5 days (and enforce the 500-entry cap) on startup.
pub fn prune_on_startup() {
    let now = now_secs();
    let entries = load_file();
    if entries.is_empty() {
        return;
    }
    let mut fresh: Vec<Entry> = entries.iter().filter(|e| is_fresh(e, now)).cloned().collect();
    if fresh.len() > MAX_ENTRIES {
        let cut = fresh.len() - MAX_ENTRIES;
        fresh.drain(0..cut);
    }
    if fresh.len() != entries.len() {
        let _ = write_atomic(&fresh);
    }
}

/// Append one completed transcription. Prunes entries older than 5 days at the same time.
pub fn append(text: &str, lang: &str) {
    let t = text.trim();
    if t.is_empty() {
        return;
    }
    let now = now_secs();
    let mut entries: Vec<Entry> = load_file()
        .into_iter()
        .filter(|e| is_fresh(e, now))
        .collect();
    entries.push(Entry {
        ts: now,
        lang: lang.trim().to_ascii_lowercase(),
        text: t.to_string(),
    });
    if entries.len() > MAX_ENTRIES {
        let cut = entries.len() - MAX_ENTRIES;
        entries.drain(0..cut);
    }
    let _ = write_atomic(&entries);
}

/// Delete the whole history (memory list is cleared by the caller).
pub fn clear() {
    let _ = write_atomic(&[]);
}
