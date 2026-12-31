//! Shared application state, settings persistence.

use std::fs;
use std::path::PathBuf;
use std::time::Instant;

pub const APP_NAME: &str = "Nava";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LangChoice {
    Fa = 0,
    En = 1,
    Auto = 2,
    Tr = 3,
    Auto3 = 4,
}

impl LangChoice {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim() {
            "fa" => Some(Self::Fa),
            "en" => Some(Self::En),
            "auto" => Some(Self::Auto),
            "tr" => Some(Self::Tr),
            "auto3" => Some(Self::Auto3),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fa => "fa",
            Self::En => "en",
            Self::Auto => "auto",
            Self::Tr => "tr",
            Self::Auto3 => "auto3",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HotkeyChoice {
    LeftAlt = 0,
    RightAlt = 1,
    CtrlSpace = 2,
    F8 = 3,
}

impl HotkeyChoice {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim() {
            "leftalt" => Some(Self::LeftAlt),
            "rightalt" => Some(Self::RightAlt),
            "ctrlspace" => Some(Self::CtrlSpace),
            "f8" => Some(Self::F8),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LeftAlt => "leftalt",
            Self::RightAlt => "rightalt",
            Self::CtrlSpace => "ctrlspace",
            Self::F8 => "f8",
        }
    }
    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            Self::LeftAlt => "Left Alt (default)",
            Self::RightAlt => "Right Alt",
            Self::CtrlSpace => "Ctrl + Space",
            Self::F8 => "F8",
        }
    }
}

/// Hold-to-translate hotkey (separate from the offline dictation hotkey).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TranslateHotkeyChoice {
    CtrlAlt = 0,
    CtrlShift = 1,
    F9 = 2,
    Off = 3,
}

impl TranslateHotkeyChoice {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim() {
            "ctrlalt" => Some(Self::CtrlAlt),
            "ctrlshift" => Some(Self::CtrlShift),
            "f9" => Some(Self::F9),
            "off" => Some(Self::Off),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CtrlAlt => "ctrlalt",
            Self::CtrlShift => "ctrlshift",
            Self::F9 => "f9",
            Self::Off => "off",
        }
    }
}

pub fn translate_hotkey_name(c: TranslateHotkeyChoice) -> &'static str {
    match c {
        TranslateHotkeyChoice::CtrlAlt => "Left Ctrl + Left Alt",
        TranslateHotkeyChoice::CtrlShift => "Left Ctrl + Left Shift",
        TranslateHotkeyChoice::F9 => "F9",
        TranslateHotkeyChoice::Off => "Off",
    }
}

/// Target language for Direct Speak-to-Translate.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TranslateTo {
    Tr = 0,
    En = 1,
    Fa = 2,
}

impl TranslateTo {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim() {
            "tr" => Some(Self::Tr),
            "en" => Some(Self::En),
            "fa" => Some(Self::Fa),
            _ => None,
        }
    }
    /// ISO code used for the translation request and the history tag.
    pub fn code(self) -> &'static str {
        match self {
            Self::Tr => "tr",
            Self::En => "en",
            Self::Fa => "fa",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Tr => "Turkish",
            Self::En => "English",
            Self::Fa => "Persian",
        }
    }
    /// Upper-case badge shown in the pill/status, e.g. `Listening (→ TR)…`.
    pub fn upper(self) -> &'static str {
        match self {
            Self::Tr => "TR",
            Self::En => "EN",
            Self::Fa => "FA",
        }
    }
}

pub fn ready_line(hk: HotkeyChoice) -> String {
    match hk {
        HotkeyChoice::LeftAlt => "Ready — hold Left Alt, speak, release".to_string(),
        HotkeyChoice::RightAlt => "Ready — hold Right Alt, speak, release".to_string(),
        HotkeyChoice::CtrlSpace => "Ready — hold Ctrl + Space, speak, release".to_string(),
        HotkeyChoice::F8 => "Ready — hold F8, speak, release".to_string(),
    }
}

/// Short name of the hold-to-talk key, e.g. "Left Alt" / "Ctrl + Space" / "F8".
pub fn hotkey_name(hk: HotkeyChoice) -> &'static str {
    match hk {
        HotkeyChoice::LeftAlt => "Left Alt",
        HotkeyChoice::RightAlt => "Right Alt",
        HotkeyChoice::CtrlSpace => "Ctrl + Space",
        HotkeyChoice::F8 => "F8",
    }
}

pub fn lang_label(l: LangChoice) -> &'static str {
    match l {
        LangChoice::Fa => "Persian",
        LangChoice::En => "English",
        LangChoice::Tr => "Turkish",
        LangChoice::Auto => "Auto (EN/FA)",
        LangChoice::Auto3 => "Auto (EN/FA/TR)",
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum UpdateState {
    Idle,
    Checking,
    Available { version: String, url: String },
    UpToDate(String),
    SignIn { url: String },
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Starting,
    Downloading,
    Loading,
    Ready,
    Recording,
    Transcribing,
    Error(String),
}

/// Status of the Live System-Audio Subtitles loopback stream.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LiveSubState {
    /// The WASAPI loopback stream is open and listening.
    Listening,
    /// No audio output device (or the stream could not be opened).
    NoAudioDevice,
    /// The stream stopped mid-playback (device removed / format change).
    StreamStopped,
}

pub struct AppState {
    pub phase: Phase,
    pub dl_file: String,
    pub dl_frac: f32,
    pub dl_detail: String,
    pub lang: LangChoice,
    pub hotkey: HotkeyChoice,
    pub translate_hotkey: TranslateHotkeyChoice,
    pub translate_to: TranslateTo,
    pub auto_paste: bool,
    /// Selected microphone device name; empty = system default.
    pub mic: String,
    /// Optional translation proxy (raw setting text). Empty = direct connection.
    pub proxy: String,
    /// Optional user-provided Gemini API key for natural, context-aware translation.
    /// Empty = use only the free translation chain. Never logged.
    pub gemini_key: String,
    /// Mirrors the HKCU Run registry value (the registry itself is the source of truth).
    pub start_with_windows: bool,
    pub update: UpdateState,
    pub last_text: String,
    pub status_line: String,
    pub overlay: Option<String>,
    pub overlay_until: Option<Instant>,
    pub recording_since: Option<Instant>,
    pub model_ready: bool,
    /// Live System-Audio Subtitles: ALWAYS starts false on every launch (never persisted).
    pub live_on: bool,
    /// Current subtitle line shown on the floating dock.
    pub live_sub_text: String,
    /// True when `live_sub_text` contains Persian/Arabic script (render RTL with Vazirmatn).
    pub live_sub_rtl: bool,
    /// Translation failed (offline / rate-limited): original line is shown with `• offline`.
    pub live_sub_offline: bool,
    pub live_sub_state: LiveSubState,
    /// Saved floating dock position (physical px, top-left of the dock window); None = default.
    pub sub_x: Option<i32>,
    pub sub_y: Option<i32>,

    /// YouTube caption translator view state (never persisted):
    /// phase 0 idle · 1 fetching captions · 2 translating · 3 ready · 4 error.
    pub yt_phase: u8,
    pub yt_progress: f32,
    pub yt_status: String,
    pub yt_detail: String,
    pub yt_video_id: String,
    pub yt_target: String,
    /// Last YouTube link typed / pasted in the YouTube view.
    pub yt_url: String,
    /// Direct YouTube search (no API key): running flag, latest results and last error.
    pub yt_searching: bool,
    pub yt_results: Vec<crate::ytsearch::VideoResult>,
    pub yt_search_error: String,
    pub rev: u64,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            phase: Phase::Starting,
            dl_file: String::new(),
            dl_frac: 0.0,
            dl_detail: String::new(),
            lang: LangChoice::Fa,
            hotkey: HotkeyChoice::LeftAlt,
            translate_hotkey: TranslateHotkeyChoice::CtrlAlt,
            translate_to: TranslateTo::Tr,
            auto_paste: true,
            mic: String::new(),
            proxy: String::new(),
            gemini_key: String::new(),
            start_with_windows: false,
            update: UpdateState::Idle,
            last_text: String::new(),
            status_line: String::new(),
            overlay: None,
            overlay_until: None,
            recording_since: None,
            model_ready: false,
            live_on: false,
            live_sub_text: String::new(),
            live_sub_rtl: false,
            live_sub_offline: false,
            live_sub_state: LiveSubState::Listening,
            sub_x: None,
            sub_y: None,
            yt_phase: 0,
            yt_progress: 0.0,
            yt_status: String::new(),
            yt_detail: String::new(),
            yt_video_id: String::new(),
            yt_target: String::new(),
            yt_url: String::new(),
            yt_searching: false,
            yt_results: Vec::new(),
            yt_search_error: String::new(),
            rev: 0,
        }
    }
    pub fn bump(&mut self) {
        self.rev = self.rev.wrapping_add(1);
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join(APP_NAME)
}

pub fn models_dir() -> PathBuf {
    data_dir().join("models")
}

pub fn settings_path() -> PathBuf {
    data_dir().join("settings.ini")
}

pub fn load_settings(st: &mut AppState) {
    let Ok(text) = fs::read_to_string(settings_path()) else {
        return;
    };
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k.trim() {
            "lang" => {
                if let Some(l) = LangChoice::from_str(v) {
                    st.lang = l;
                }
            }
            "hotkey" => {
                if let Some(h) = HotkeyChoice::from_str(v) {
                    st.hotkey = h;
                }
            }
            "translate_hotkey" => {
                if let Some(t) = TranslateHotkeyChoice::from_str(v) {
                    st.translate_hotkey = t;
                }
            }
            "translate_to" => {
                if let Some(t) = TranslateTo::from_str(v) {
                    st.translate_to = t;
                }
            }
            "autopaste" => st.auto_paste = v.trim() != "0",
            "mic" => st.mic = v.trim().to_string(),
            "proxy" => st.proxy = v.trim().to_string(),
            "gemini_key" => st.gemini_key = v.trim().to_string(),
            "sub_x" => {
                if let Ok(x) = v.trim().parse::<i32>() {
                    st.sub_x = Some(x);
                }
            }
            "sub_y" => {
                if let Ok(y) = v.trim().parse::<i32>() {
                    st.sub_y = Some(y);
                }
            }
            _ => {}
        }
    }
}

pub fn save_settings(st: &AppState) {
    let dir = data_dir();
    let _ = fs::create_dir_all(&dir);
    let mic: String = st.mic.replace(['\r', '\n'], " ").trim().to_string();
    let proxy: String = st.proxy.replace(['\r', '\n'], " ").trim().to_string();
    let gemini_key: String = st.gemini_key.replace(['\r', '\n'], "").trim().to_string();
    let mut body = format!(
        "lang={}\nhotkey={}\ntranslate_hotkey={}\ntranslate_to={}\nautopaste={}\nmic={}\nproxy={}\ngemini_key={}\n",
        st.lang.as_str(),
        st.hotkey.as_str(),
        st.translate_hotkey.as_str(),
        st.translate_to.code(),
        if st.auto_paste { 1 } else { 0 },
        mic,
        proxy,
        gemini_key
    );
    // Only the floating subtitle dock's position is saved — never whether subtitles were on.
    if let (Some(x), Some(y)) = (st.sub_x, st.sub_y) {
        body.push_str(&format!("sub_x={x}\nsub_y={y}\n"));
    }
    let _ = fs::write(settings_path(), body);
}
