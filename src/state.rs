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
}

impl LangChoice {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim() {
            "fa" => Some(Self::Fa),
            "en" => Some(Self::En),
            "auto" => Some(Self::Auto),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fa => "fa",
            Self::En => "en",
            Self::Auto => "auto",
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

pub fn ready_line(hk: HotkeyChoice) -> String {
    match hk {
        HotkeyChoice::LeftAlt => "Ready — hold Left Alt, speak, release".to_string(),
        HotkeyChoice::RightAlt => "Ready — hold Right Alt, speak, release".to_string(),
        HotkeyChoice::CtrlSpace => "Ready — hold Ctrl + Space, speak, release".to_string(),
        HotkeyChoice::F8 => "Ready — hold F8, speak, release".to_string(),
    }
}

pub fn lang_label(l: LangChoice) -> &'static str {
    match l {
        LangChoice::Fa => "Persian",
        LangChoice::En => "English",
        LangChoice::Auto => "Auto",
    }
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

pub struct AppState {
    pub phase: Phase,
    pub dl_file: String,
    pub dl_frac: f32,
    pub dl_detail: String,
    pub lang: LangChoice,
    pub hotkey: HotkeyChoice,
    pub auto_paste: bool,
    pub last_text: String,
    pub status_line: String,
    pub overlay: Option<String>,
    pub overlay_until: Option<Instant>,
    pub recording_since: Option<Instant>,
    pub model_ready: bool,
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
            auto_paste: true,
            last_text: String::new(),
            status_line: String::new(),
            overlay: None,
            overlay_until: None,
            recording_since: None,
            model_ready: false,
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
            "autopaste" => st.auto_paste = v.trim() != "0",
            _ => {}
        }
    }
}

pub fn save_settings(st: &AppState) {
    let dir = data_dir();
    let _ = fs::create_dir_all(&dir);
    let body = format!(
        "lang={}\nhotkey={}\nautopaste={}\n",
        st.lang.as_str(),
        st.hotkey.as_str(),
        if st.auto_paste { 1 } else { 0 }
    );
    let _ = fs::write(settings_path(), body);
}
