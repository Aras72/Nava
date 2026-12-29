//! Direct Speak-to-Translate: online, text-only translation through Google's public
//! translate endpoint, using WinHTTP (no new crates).
//!
//! Primary request:
//!   GET https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl=<target>&dt=t&q=<text>
//!   → `[[["translated chunk","source",...],...],...]`
//! If that endpoint answers with an HTTP error (for example a 429 rate limit) or an
//! unparseable body, one fallback request is made:
//!   GET https://clients5.google.com/translate_a/t?client=dict-chrome-ex&sl=auto&tl=<target>&q=<text>
//!   → `[["translated","detected"], ...]`
//!
//! Short timeouts (~5 s) and never any audio: only the transcript text leaves the machine,
//! and only when the user holds the separate Translate hotkey.

use std::ffi::c_void;

use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

const MAX_BODY: usize = 512 * 1024;

fn parse_url(url: &str) -> Result<(&str, &str, bool), String> {
    let (scheme, rest) = url.split_once("://").ok_or_else(|| "bad url".to_string())?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    Ok((host, path, scheme.eq_ignore_ascii_case("https")))
}

/// Plain HTTPS GET with short timeouts. Returns (status code, body) for any HTTP status;
/// a network-level failure (offline, DNS, timeout) is an `Err`.
fn http_get(url: &str, user_agent: &str) -> Result<(u32, Vec<u8>), String> {
    let (host, path, tls) = parse_url(url)?;
    let agent = crate::util::wide(user_agent);
    let whost = crate::util::wide(host);
    let wpath = crate::util::wide(path);
    let headers: Vec<u16> = "Accept: application/json\r\n".encode_utf16().collect();
    unsafe {
        let mut session = WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            session = WinHttpOpen(
                PCWSTR(agent.as_ptr()),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            );
        }
        if session.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        // resolve, connect, send, receive — all short: a failed translation must never hang dictation.
        let _ = WinHttpSetTimeouts(session, 3000, 3000, 4000, 5000);
        let port: u16 = if tls { INTERNET_DEFAULT_HTTPS_PORT } else { 80 };
        let connect = WinHttpConnect(session, PCWSTR(whost.as_ptr()), port, 0);
        if connect.is_null() {
            let _ = WinHttpCloseHandle(session);
            return Err("WinHttpConnect failed".into());
        }
        let flags = if tls {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let request = WinHttpOpenRequest(
            connect,
            w!("GET"),
            PCWSTR(wpath.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if request.is_null() {
            let _ = WinHttpCloseHandle(connect);
            let _ = WinHttpCloseHandle(session);
            return Err("WinHttpOpenRequest failed".into());
        }
        let close_all = |request: *mut c_void, connect: *mut c_void, session: *mut c_void| {
            let _ = WinHttpCloseHandle(request);
            let _ = WinHttpCloseHandle(connect);
            let _ = WinHttpCloseHandle(session);
        };
        if let Err(e) = WinHttpSendRequest(request, Some(&headers), None, 0, 0, 0) {
            close_all(request, connect, session);
            return Err(format!("WinHttpSendRequest: {e}"));
        }
        if let Err(e) = WinHttpReceiveResponse(request, std::ptr::null_mut()) {
            close_all(request, connect, session);
            return Err(format!("WinHttpReceiveResponse: {e}"));
        }
        let mut status: u32 = 0;
        let mut len: u32 = 4;
        let _ = WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut c_void),
            &mut len,
            std::ptr::null_mut(),
        );
        let mut body: Vec<u8> = Vec::new();
        if status == 200 {
            loop {
                let mut chunk = [0u8; 8192];
                let mut got: u32 = 0;
                if WinHttpReadData(
                    request,
                    chunk.as_mut_ptr() as *mut c_void,
                    chunk.len() as u32,
                    &mut got,
                )
                .is_err()
                {
                    break;
                }
                if got == 0 {
                    break;
                }
                body.extend_from_slice(&chunk[..got as usize]);
                if body.len() > MAX_BODY {
                    break;
                }
            }
        }
        close_all(request, connect, session);
        Ok((status, body))
    }
}

fn url_encode(s: &str) -> String {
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

// ---------------------------------------------------------------------------
// Minimal JSON reader (only strings and arrays are kept; numbers/booleans/objects are skipped)
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq)]
enum Json {
    Str(String),
    Arr(Vec<Json>),
    Null,
    Other,
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            s: s.as_bytes(),
            i: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\n' | b'\r' | b'\t') {
            self.i += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn literal(&mut self, lit: &[u8]) -> Option<()> {
        if self.s[self.i..].starts_with(lit) {
            self.i += lit.len();
            Some(())
        } else {
            None
        }
    }

    fn skip_number(&mut self) {
        while self.i < self.s.len() {
            let b = self.s[self.i];
            if matches!(b, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                self.i += 1;
            } else {
                break;
            }
        }
    }

    fn skip_object(&mut self) -> Option<()> {
        self.i += 1; // '{'
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Some(());
        }
        loop {
            self.skip_ws();
            self.parse_string()?;
            self.skip_ws();
            if self.peek()? != b':' {
                return None;
            }
            self.i += 1;
            self.parse_value()?;
            self.skip_ws();
            match self.peek()? {
                b',' => self.i += 1,
                b'}' => {
                    self.i += 1;
                    return Some(());
                }
                _ => return None,
            }
        }
    }

    fn parse_array(&mut self) -> Option<Json> {
        self.i += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Some(Json::Arr(items));
        }
        loop {
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.peek()? {
                b',' => self.i += 1,
                b']' => {
                    self.i += 1;
                    return Some(Json::Arr(items));
                }
                _ => return None,
            }
        }
    }

    fn parse_value(&mut self) -> Option<Json> {
        self.skip_ws();
        match self.peek()? {
            b'"' => self.parse_string().map(Json::Str),
            b'[' => self.parse_array(),
            b'{' => {
                self.skip_object()?;
                Some(Json::Other)
            }
            b'n' => {
                self.literal(b"null")?;
                Some(Json::Null)
            }
            b't' => {
                self.literal(b"true")?;
                Some(Json::Other)
            }
            b'f' => {
                self.literal(b"false")?;
                Some(Json::Other)
            }
            b'-' | b'0'..=b'9' => {
                self.skip_number();
                Some(Json::Other)
            }
            _ => None,
        }
    }

    fn hex4(&mut self) -> Option<u32> {
        if self.i + 4 > self.s.len() {
            return None;
        }
        let hex = std::str::from_utf8(&self.s[self.i..self.i + 4]).ok()?;
        let v = u32::from_str_radix(hex, 16).ok()?;
        self.i += 4;
        Some(v)
    }

    fn parse_string(&mut self) -> Option<String> {
        if self.peek()? != b'"' {
            return None;
        }
        self.i += 1;
        let mut out = String::new();
        let mut start = self.i;
        while self.i < self.s.len() {
            let b = self.s[self.i];
            if b == b'"' {
                out.push_str(std::str::from_utf8(&self.s[start..self.i]).ok()?);
                self.i += 1;
                return Some(out);
            }
            if b == b'\\' {
                out.push_str(std::str::from_utf8(&self.s[start..self.i]).ok()?);
                self.i += 1;
                let esc = self.s.get(self.i).copied()?;
                self.i += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hi = self.hex4()?;
                        if (0xD800..0xDC00).contains(&hi) {
                            // UTF-16 surrogate pair: high half followed by \uXXXX low half.
                            if self.s.get(self.i) == Some(&b'\\') && self.s.get(self.i + 1) == Some(&b'u') {
                                self.i += 2;
                                let lo = self.hex4()?;
                                if (0xDC00..0xE000).contains(&lo) {
                                    let cp = 0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00);
                                    out.push(char::from_u32(cp)?);
                                } else {
                                    out.push('\u{FFFD}');
                                }
                            } else {
                                out.push('\u{FFFD}');
                            }
                        } else if (0xDC00..0xE000).contains(&hi) {
                            out.push('\u{FFFD}');
                        } else {
                            out.push(char::from_u32(hi)?);
                        }
                    }
                    _ => return None,
                }
                start = self.i;
            } else {
                self.i += 1;
            }
        }
        None
    }
}

fn parse_json(text: &str) -> Option<Json> {
    let mut p = Parser::new(text);
    let v = p.parse_value()?;
    p.skip_ws();
    if p.i != p.s.len() {
        return None;
    }
    Some(v)
}

/// `[[["translated chunk","source",...], ...], ...]` → concatenated translated chunks.
fn extract_primary(json: &Json) -> Option<String> {
    let Json::Arr(outer) = json else {
        return None;
    };
    let Some(Json::Arr(chunks)) = outer.first() else {
        return None;
    };
    let mut out = String::new();
    for chunk in chunks {
        if let Json::Arr(parts) = chunk {
            if let Some(Json::Str(s)) = parts.first() {
                out.push_str(s);
            }
        }
    }
    Some(out)
}

/// Fallback shape `[["translated","detected"], ...]` → first string of each pair.
fn extract_fallback(json: &Json) -> Option<String> {
    let Json::Arr(outer) = json else {
        return None;
    };
    let mut out = String::new();
    for pair in outer {
        if let Json::Arr(parts) = pair {
            if let Some(Json::Str(s)) = parts.first() {
                out.push_str(s);
            }
        }
    }
    if out.is_empty() {
        return None;
    }
    Some(out)
}

fn parse_reply(body: &[u8], primary: bool) -> Result<String, String> {
    let text = std::str::from_utf8(body).map_err(|_| "invalid utf-8".to_string())?;
    let json = parse_json(text).ok_or_else(|| "invalid JSON".to_string())?;
    let out = if primary {
        extract_primary(&json)
    } else {
        extract_fallback(&json)
    }
    .ok_or_else(|| "unexpected translation response".to_string())?;
    let out = out.trim().to_string();
    if out.is_empty() {
        Err("empty translation".to_string())
    } else {
        Ok(out)
    }
}

/// Translate `text` into `target` (`"tr"`, `"en"`, `"fa"`). Blocking; call from the worker thread.
pub fn translate(text: &str, target: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("empty text".to_string());
    }
    let q = url_encode(text);
    let ua = format!("Nava/{}", env!("CARGO_PKG_VERSION"));

    let primary = format!(
        "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={target}&dt=t&q={q}"
    );
    match http_get(&primary, &ua) {
        Ok((200, body)) => {
            if let Ok(t) = parse_reply(&body, true) {
                return Ok(t);
            }
        }
        Ok((_code, _)) => { /* HTTP error (e.g. 429): try the fallback endpoint below */ }
        Err(e) => return Err(e), // offline / timeout / DNS → fail fast, no second wait
    }

    let fallback = format!(
        "https://clients5.google.com/translate_a/t?client=dict-chrome-ex&sl=auto&tl={target}&q={q}"
    );
    match http_get(&fallback, &ua) {
        Ok((200, body)) => parse_reply(&body, false),
        Ok((code, _)) => Err(format!("HTTP {code}")),
        Err(e) => Err(e),
    }
}
