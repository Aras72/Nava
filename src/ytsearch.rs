//! Pure YouTube helpers shared by the desktop app and the unit tests:
//!   - input classification: YouTube link / raw video id vs. a search phrase,
//!   - the 11-character video-id extractor (every common link shape),
//!   - `ytInitialData` / `ytInitialPlayerResponse` JSON extraction from a watch/search page,
//!   - search-result parsing (`videoRenderer` objects from InnerTube WEB search or the page).
//!
//! No Windows APIs and no networking live here, so the tests run on any host.

use crate::json::{parse_json, Json};

/// What the user typed into the YouTube box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum YouTubeInput {
    /// A valid YouTube link or raw 11-character video id → translate its captions.
    Video(String),
    /// Anything that is not a link → search YouTube for this phrase.
    Search(String),
    /// Empty input or a malformed / non-YouTube link.
    Invalid,
}

/// One YouTube search result (no API key — InnerTube WEB search + ytInitialData fallback).
#[derive(Clone, Debug, PartialEq)]
pub struct VideoResult {
    pub video_id: String,
    pub title: String,
    pub channel: String,
    pub duration: String,
    pub views: String,
    pub published: String,
}

pub fn valid_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Extract the 11-character YouTube video id from any link shape, raw id, or shared text that
/// contains a link (`youtube.com/watch?v=`, `youtu.be/`, `/shorts/`, `/live/`, `/embed/`,
/// `m.youtube.com/`, `music.youtube.com/`, `youtube-nocookie.com/embed/`).
pub fn extract_video_id(input: &str) -> Option<String> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    if valid_video_id(s) {
        return Some(s.to_string());
    }
    // Shared text may contain chatter around the link — start at the first http(s) URL.
    let start = s
        .find("https://")
        .or_else(|| s.find("http://"))
        .unwrap_or(0);
    let candidate = &s[start..];
    let url = candidate.split_whitespace().next().unwrap_or(candidate);
    let url = url.trim_matches(|c: char| matches!(c, '"' | '\'' | '<' | '>' | ')' | '(' | ',' | '.'));
    let after_scheme = url
        .split_once("://")
        .map(|(_, r)| r)
        .unwrap_or(url);
    let after_scheme = after_scheme.split('#').next().unwrap_or(after_scheme);
    let (host, path_query) = match after_scheme.find('/') {
        Some(i) => (&after_scheme[..i], &after_scheme[i..]),
        None => (after_scheme, ""),
    };
    let host_l = host.to_ascii_lowercase();
    let host_l = host_l.strip_prefix("www.").unwrap_or(&host_l);
    let host_l = host_l.strip_prefix("m.").unwrap_or(host_l);
    let (path, query) = match path_query.split_once('?') {
        Some((p, q)) => (p, q),
        None => (path_query, ""),
    };
    if host_l == "youtu.be" {
        let id = path
            .trim_start_matches('/')
            .split('/')
            .next()
            .unwrap_or("");
        if valid_video_id(id) {
            return Some(id.to_string());
        }
        return None;
    }
    if host_l != "youtube.com" && host_l != "music.youtube.com" && host_l != "youtube-nocookie.com"
    {
        return None;
    }
    if path == "/watch" {
        for pair in query.split('&') {
            if let Some(("v", value)) = pair.split_once('=') {
                let id = value.split('&').next().unwrap_or(value);
                if valid_video_id(id) {
                    return Some(id.to_string());
                }
            }
        }
        return None;
    }
    for prefix in ["/shorts/", "/live/", "/embed/", "/v/"] {
        if let Some(rest) = path.strip_prefix(prefix) {
            let id = rest.split('/').next().unwrap_or("");
            if valid_video_id(id) {
                return Some(id.to_string());
            }
        }
    }
    None
}

/// True when the text is a link (scheme, `www.`, a YouTube host or a bare domain like
/// `example.com/watch?v=…`) rather than a search phrase. Used to keep a mistyped link from
/// silently turning into a YouTube search and to reject non-YouTube links.
pub fn looks_like_url(input: &str) -> bool {
    let s = input.trim();
    if s.is_empty() {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    if lower.contains("://") || lower.starts_with("www.") {
        return true;
    }
    if lower.contains("youtube.com")
        || lower.contains("youtu.be")
        || lower.contains("youtube-nocookie")
    {
        return true;
    }
    // A single bare token whose host has a well-known TLD (`example.com/watch?v=…`).
    if s.chars().any(|c| c.is_whitespace()) {
        return false;
    }
    let host_part = lower.split(['/', '?', '#']).next().unwrap_or("");
    if let Some((name, tld)) = host_part.rsplit_once('.') {
        const TLDS: &[&str] = &[
            "com", "org", "net", "ir", "io", "tv", "me", "co", "app", "dev", "ai", "info",
            "edu", "gov", "uk", "de", "fr", "ru", "tr", "xyz", "site", "online", "ly", "gl",
            "be", "video", "link",
        ];
        if !name.is_empty() && TLDS.contains(&tld) {
            return true;
        }
    }
    false
}

/// Decide what the YouTube box contains: a video link/id, a search phrase, or invalid input.
pub fn parse_youtube_input(input: &str) -> YouTubeInput {
    let s = input.trim();
    if s.is_empty() {
        return YouTubeInput::Invalid;
    }
    if let Some(id) = extract_video_id(s) {
        return YouTubeInput::Video(id);
    }
    if looks_like_url(s) {
        return YouTubeInput::Invalid;
    }
    // Collapse runs of whitespace so the query is clean for the search request.
    let q: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if q.is_empty() {
        YouTubeInput::Invalid
    } else {
        YouTubeInput::Search(q)
    }
}

/// Find the `marker`-named JSON object inside an HTML document and return its exact JSON slice
/// (balanced braces, string/escape aware).
pub(crate) fn extract_json_after(html: &str, marker: &str) -> Option<String> {
    let mut from = 0usize;
    while let Some(rel) = html[from..].find(marker) {
        let mpos = from + rel;
        let after = &html[mpos + marker.len()..];
        let mut brace_off: Option<usize> = None;
        for (i, ch) in after.char_indices().take(64) {
            match ch {
                '{' => {
                    brace_off = Some(i);
                    break;
                }
                ':' | '=' | ' ' | '\n' | '\r' | '\t' | '"' => {}
                _ => break,
            }
        }
        if let Some(off) = brace_off {
            let start = mpos + marker.len() + off;
            if let Some(end) = find_matching_brace(html, start) {
                return Some(html[start..=end].to_string());
            }
        }
        from = mpos + marker.len();
    }
    None
}

pub(crate) fn find_matching_brace(s: &str, start: usize) -> Option<usize> {
    let b = s.as_bytes();
    if b.get(start) != Some(&b'{') {
        return None;
    }
    let mut depth = 0i64;
    let mut in_str = false;
    let mut esc = false;
    for (i, &c) in b.iter().enumerate().skip(start) {
        if in_str {
            if esc {
                esc = false;
            } else if c == b'\\' {
                esc = true;
            } else if c == b'"' {
                in_str = false;
            }
        } else {
            match c {
                b'"' => in_str = true,
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// The embedded `ytInitialData` JSON object of a YouTube search/results page.
pub fn extract_yt_initial_data(html: &str) -> Option<String> {
    extract_json_after(html, "ytInitialData")
}

/// Parse search results from an InnerTube `youtubei/v1/search` response or from the
/// `ytInitialData` JSON of the public results page. Every `videoRenderer` object in the tree is
/// read in display order (robust to layout changes), video ids are de-duplicated and entries
/// with a missing/odd id or an empty title are skipped. Returns at most 40 results.
pub fn parse_search_results(json_text: &str) -> Vec<VideoResult> {
    let Some(root) = parse_json(json_text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    collect_video_renderers(&root, &mut out, 40);
    out
}

fn collect_video_renderers(node: &Json, out: &mut Vec<VideoResult>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    match node {
        Json::Obj(items) => {
            for (k, v) in items {
                if out.len() >= limit {
                    return;
                }
                if k == "videoRenderer" {
                    if let Some(item) = parse_video_renderer(v) {
                        if !out.iter().any(|x| x.video_id == item.video_id) {
                            out.push(item);
                        }
                    }
                    continue;
                }
                if matches!(v, Json::Obj(_) | Json::Arr(_)) {
                    collect_video_renderers(v, out, limit);
                }
            }
        }
        Json::Arr(arr) => {
            for v in arr {
                if out.len() >= limit {
                    return;
                }
                if matches!(v, Json::Obj(_) | Json::Arr(_)) {
                    collect_video_renderers(v, out, limit);
                }
            }
        }
        _ => {}
    }
}

fn parse_video_renderer(vr: &Json) -> Option<VideoResult> {
    let video_id = vr.get("videoId")?.as_str()?.trim().to_string();
    if !valid_video_id(&video_id) {
        return None;
    }
    let title = text_of(vr.get("title"))
        .or_else(|| text_of(vr.get("headline")))
        .unwrap_or_default()
        .trim()
        .to_string();
    if title.is_empty() {
        return None;
    }
    let channel = text_of(vr.get("ownerText"))
        .or_else(|| text_of(vr.get("longBylineText")))
        .or_else(|| text_of(vr.get("shortBylineText")))
        .unwrap_or_default()
        .trim()
        .to_string();
    let duration = vr
        .get("lengthText")
        .and_then(|v| v.get("simpleText"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let views = text_of(vr.get("shortViewCountText"))
        .or_else(|| text_of(vr.get("viewCountText")))
        .unwrap_or_default()
        .trim()
        .to_string();
    let published = vr
        .get("publishedTimeText")
        .and_then(|v| v.get("simpleText"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    Some(VideoResult {
        video_id,
        title,
        channel,
        duration,
        views,
        published,
    })
}

/// `simpleText` or the concatenation of `runs[].text`.
fn text_of(v: Option<&Json>) -> Option<String> {
    let v = v?;
    if let Some(simple) = v.get("simpleText").and_then(|v| v.as_str()) {
        if !simple.is_empty() {
            return Some(simple.to_string());
        }
    }
    let runs = v.get("runs")?.as_arr()?;
    let mut out = String::new();
    for r in runs {
        if let Some(t) = r.get("text").and_then(|v| v.as_str()) {
            out.push_str(t);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH_SAMPLE: &str = r#"{
      "responseContext": {"visitorData": "abc"},
      "contents": {
        "twoColumnSearchResultsRenderer": {
          "primaryContents": {
            "sectionListRenderer": {
              "contents": [
                {
                  "itemSectionRenderer": {
                    "contents": [
                      {"adSlotRenderer": {"adSlot": {"renderer": {}}}},
                      {"videoRenderer": {
                        "videoId": "dQw4w9WgXcQ",
                        "title": {"runs": [{"text": "Rick Astley - "}, {"text": "Never Gonna Give You Up"}]},
                        "ownerText": {"runs": [{"text": "Rick Astley", "navigationEndpoint": {}}]},
                        "lengthText": {"simpleText": "3:33"},
                        "shortViewCountText": {"simpleText": "1.6B views"},
                        "publishedTimeText": {"simpleText": "16 years ago"}
                      }},
                      {"videoRenderer": {
                        "videoId": "9bZkp7q19f0",
                        "title": {"simpleText": "PSY - GANGNAM STYLE"},
                        "longBylineText": {"runs": [{"text": "officialpsy"}]},
                        "lengthText": {"simpleText": "4:13"},
                        "viewCountText": {"simpleText": "5,280,000,000 views"}
                      }},
                      {"videoRenderer": {
                        "videoId": "dQw4w9WgXcQ",
                        "title": {"simpleText": "Duplicate should be dropped"},
                        "ownerText": {"runs": [{"text": "dup"}]}
                      }}
                    ]
                  }
                },
                {
                  "itemSectionRenderer": {
                    "contents": [
                      {"shelfRenderer": {"content": {"richShelfRenderer": {"contents": [
                        {"richItemRenderer": {"content": {"videoRenderer": {
                          "videoId": "kJQP7kiw5Fk",
                          "title": {"runs": [{"text": "Luis Fonsi - Despacito"}]},
                          "ownerText": {"runs": [{"text": "Luis Fonsi"}]},
                          "lengthText": {"simpleText": "4:42"},
                          "shortViewCountText": {"simpleText": "8.5B views"}
                        }}}}
                      ]}}}}
                    ]
                  }
                }
              ]
            }
          }
        }
      }
    }"#;

    #[test]
    fn parse_search_results_reads_video_renderers_in_order() {
        let items = parse_search_results(SEARCH_SAMPLE);
        assert_eq!(items.len(), 3);
        let first = &items[0];
        assert_eq!(first.video_id, "dQw4w9WgXcQ");
        assert_eq!(first.title, "Rick Astley - Never Gonna Give You Up");
        assert_eq!(first.channel, "Rick Astley");
        assert_eq!(first.duration, "3:33");
        assert_eq!(first.views, "1.6B views");
        assert_eq!(first.published, "16 years ago");

        let second = &items[1];
        assert_eq!(second.video_id, "9bZkp7q19f0");
        assert_eq!(second.title, "PSY - GANGNAM STYLE");
        assert_eq!(second.channel, "officialpsy");
        assert_eq!(second.duration, "4:13");
        assert_eq!(second.views, "5,280,000,000 views");

        let third = &items[2];
        assert_eq!(third.video_id, "kJQP7kiw5Fk");
        assert_eq!(third.title, "Luis Fonsi - Despacito");
        assert_eq!(third.channel, "Luis Fonsi");
        assert_eq!(third.duration, "4:42");
    }

    #[test]
    fn parse_search_results_supports_continuation_layout() {
        let json = r#"{"onResponseReceivedCommands":[{"appendContinuationItemsAction":{"continuationItems":[
          {"itemSectionRenderer":{"contents":[
            {"videoRenderer":{"videoId":"abcdefghijk","title":{"runs":[{"text":"One"}]},"ownerText":{"runs":[{"text":"Chan"}]},"lengthText":{"simpleText":"1:00"}}}
          ]}}
        ]}}]}"#;
        let items = parse_search_results(json);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].video_id, "abcdefghijk");
        assert_eq!(items[0].title, "One");
        assert_eq!(items[0].duration, "1:00");
    }

    #[test]
    fn parse_search_results_returns_empty_on_garbage() {
        assert!(parse_search_results("not json").is_empty());
        assert!(parse_search_results("{}").is_empty());
        assert!(parse_search_results("[1,2,3]").is_empty());
    }

    #[test]
    fn parse_search_results_ignores_short_or_missing_ids() {
        let json = r#"{"contents":{"twoColumnSearchResultsRenderer":{"primaryContents":{"sectionListRenderer":{"contents":[
          {"itemSectionRenderer":{"contents":[
            {"videoRenderer":{"videoId":"short","title":{"simpleText":"Bad"}}},
            {"videoRenderer":{"title":{"simpleText":"No id"}}},
            {"videoRenderer":{"videoId":"abcdefghijk","title":{"simpleText":"   "}}}
          ]}}
        ]}}}}}"#;
        assert!(parse_search_results(json).is_empty());
    }

    #[test]
    fn extract_yt_initial_data_pulls_balanced_json_from_html() {
        let html = r#"<!DOCTYPE html><html><head><script nonce="x">var ytInitialData = {"contents":{"a":1},"s":"closing } brace"};</script></head></html>"#;
        let json = extract_yt_initial_data(html).expect("ytInitialData extracted");
        let obj = parse_json(&json).expect("valid json");
        assert_eq!(obj.get("s").and_then(|v| v.as_str()), Some("closing } brace"));
        assert!(extract_yt_initial_data("<html>no data here</html>").is_none());
    }

    #[test]
    fn extract_video_id_accepts_every_link_shape() {
        let id = "dQw4w9WgXcQ";
        for input in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42s",
            "https://youtu.be/dQw4w9WgXcQ?t=42",
            "https://www.youtube.com/shorts/dQw4w9WgXcQ?si=abc",
            "https://m.youtube.com/watch?v=dQw4w9WgXcQ&list=PL123",
            "https://www.youtube.com/live/dQw4w9WgXcQ?si=xyz",
            "https://www.youtube.com/embed/dQw4w9WgXcQ",
            "watch this https://youtu.be/dQw4w9WgXcQ lol",
            "dQw4w9WgXcQ",
        ] {
            assert_eq!(extract_video_id(input).as_deref(), Some(id), "{input:?}");
        }
        for input in [
            "https://example.com/watch?v=dQw4w9WgXcQ",
            "https://www.youtube.com/watch?v=short",
            "not a link at all",
            "",
        ] {
            assert_eq!(extract_video_id(input), None, "{input:?}");
        }
    }

    #[test]
    fn parse_youtube_input_separates_links_from_search_phrases() {
        let vid = "dQw4w9WgXcQ";
        assert_eq!(
            parse_youtube_input("https://www.youtube.com/watch?v=dQw4w9WgXcQ"),
            YouTubeInput::Video(vid.into())
        );
        assert_eq!(
            parse_youtube_input("youtu.be/dQw4w9WgXcQ"),
            YouTubeInput::Video(vid.into())
        );
        assert_eq!(
            parse_youtube_input("  dQw4w9WgXcQ  "),
            YouTubeInput::Video(vid.into())
        );
        assert_eq!(
            parse_youtube_input("lofi hip hop radio"),
            YouTubeInput::Search("lofi hip hop radio".into())
        );
        assert_eq!(
            parse_youtube_input("  how   youtube works  "),
            YouTubeInput::Search("how youtube works".into())
        );
        assert_eq!(
            parse_youtube_input("آموزش پایتون"),
            YouTubeInput::Search("آموزش پایتون".into())
        );
        assert_eq!(
            parse_youtube_input("Dr. Robot trailer"),
            YouTubeInput::Search("Dr. Robot trailer".into())
        );
        // Malformed or non-YouTube links must not turn into searches.
        assert_eq!(
            parse_youtube_input("https://www.youtube.com/watch?v=short"),
            YouTubeInput::Invalid
        );
        assert_eq!(
            parse_youtube_input("https://example.com/watch?v=dQw4w9WgXcQ"),
            YouTubeInput::Invalid
        );
        assert_eq!(parse_youtube_input("example.com/page"), YouTubeInput::Invalid);
        assert_eq!(parse_youtube_input("www.google.com"), YouTubeInput::Invalid);
        assert_eq!(parse_youtube_input("   "), YouTubeInput::Invalid);
        assert_eq!(parse_youtube_input(""), YouTubeInput::Invalid);
    }
}
