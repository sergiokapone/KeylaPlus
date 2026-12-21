// Налаштування (KeylaPlus.ini), винятки (Exceptions.txt), імена клавіш і програм.
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, RwLock};

pub const LANG_CODES: [&str; 3] = ["EN", "RU", "UA"];
pub const LANG_IDS: [i32; 3] = [0x409, 0x419, 0x422];
pub const KEY_NAMES: [&str; 8] = ["", "CapsLock", "LShift", "RShift", "LCtrl", "RCtrl", "LAlt", "RAlt"];
pub const ORDER_PRESETS: [&str; 6] = ["EN, UA, RU", "EN, RU, UA", "UA, EN, RU", "UA, RU, EN", "RU, EN, UA", "RU, UA, EN"];
const NO_AUTO_DEFAULT: &str = "windowsterminal,cmd,powershell,pwsh,conhost,wsl,wslhost,mintty,putty,code,devenv,idea64,pycharm64,clion64,notepad++,sublime_text";

/// Термінали: Ctrl+C тут - переривання процесу, тому Pause без набраного слова (конвертація виділеного) там не працює.
const TERMINALS: &[&str] = &["windowsterminal", "cmd", "powershell", "pwsh", "conhost", "wsl", "wslhost", "mintty", "putty", "alacritty", "wezterm-gui", "kitty", "openconsole", "bash", "ubuntu"];
pub fn is_terminal(app: &str) -> bool { TERMINALS.contains(&app) }

static DIR: OnceLock<PathBuf> = OnceLock::new();
pub fn init_dir(p: PathBuf) { let _ = DIR.set(p); }
pub fn dir() -> &'static PathBuf { DIR.get().expect("dir") }
pub fn ini_path() -> PathBuf { dir().join("KeylaPlus.ini") }
fn exc_path() -> PathBuf { dir().join("Exceptions.txt") }

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

pub fn lang_idx(id: i32) -> Option<usize> { LANG_IDS.iter().position(|&x| x == id) }
pub fn lang_code(id: i32) -> &'static str { lang_idx(id).map(|i| LANG_CODES[i]).unwrap_or("") }

/// Біти модифікаторів акорду.
pub const M_SHIFT: u8 = 1;
pub const M_CTRL: u8 = 2;
pub const M_ALT: u8 = 4;
pub const M_WIN: u8 = 8;
/// Акорд: модифікатори + (звичайна клавіша | нічого, якщо лише модифікатори, напр. Ctrl+Shift).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Chord { pub mods: u8, pub key: u32 }
/// Що робить акорд: пряма мова або наступна по колу.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act { Lang(i32), Cycle }

#[derive(Clone)]
pub struct Config {
    pub lang_key: [String; 3],
    pub lang_order: Vec<i32>,
    pub convert_name: String,
    pub convert_vk: u32,
    pub caps_lang: i32,
    pub tap_ms: u32,
    pub tap_map: Vec<(u32, i32)>, // vk модифікатора -> мова
    pub cycle_key: String,         // клавіша/акорд "наступна мова по колу"
    pub chords: Vec<(Chord, Act)>,
    pub cycle: Vec<i32>,
    pub auto: bool,
    pub typo: bool,
    pub tray_flags: bool,
    pub pwd_switch: bool,
    pub main_pause: bool,
    pub main_no_typo: bool,
    pub skip_secure: bool,
    pub debug: bool,
    pub main_lang: i32,
    pub no_auto_apps: Vec<String>,
    pub no_switch_apps: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        let mut c = Config {
            lang_key: ["CapsLock".into(), "LShift".into(), "LCtrl".into()],
            lang_order: vec![0x409, 0x422, 0x419],
            convert_name: "Pause".into(),
            convert_vk: 0x13,
            caps_lang: 0,
            tap_ms: 700,
            tap_map: vec![],
            cycle_key: String::new(),
            chords: vec![],
            cycle: vec![],
            auto: false,
            typo: false,
            tray_flags: false,
            pwd_switch: true,
            main_pause: true,
            main_no_typo: true,
            skip_secure: true,
            debug: false,
            main_lang: 0x409,
            no_auto_apps: parse_apps(NO_AUTO_DEFAULT.split(',')),
            no_switch_apps: vec![],
        };
        c.recompute();
        c
    }
}

impl Config {
    pub fn main_name(&self) -> &'static str { let c = lang_code(self.main_lang); if c.is_empty() { "EN" } else { c } }
    pub fn order_text(&self, sep: &str) -> String {
        self.lang_order.iter().map(|&i| lang_code(i)).filter(|c| !c.is_empty()).collect::<Vec<_>>().join(sep)
    }
    /// Пріоритет мов: головна першою, далі за циклом.
    pub fn prio(&self) -> Vec<i32> {
        let mut l = self.cycle.clone();
        if let Some(p) = l.iter().position(|&x| x == self.main_lang) { l.remove(p); l.insert(0, self.main_lang); }
        l
    }
    pub fn recompute(&mut self) {
        let mut tap = vec![];
        let mut chords = vec![];
        let mut caps = 0;
        let mut bound = [false; 3];
        for i in 0..3 {
            let k = &self.lang_key[i];
            let vk = name_vk(k);
            if vk == 0x14 { caps = LANG_IDS[i]; bound[i] = true; }
            else if vk != 0 { tap.push((vk, LANG_IDS[i])); bound[i] = true; }
            else if let Some(ch) = parse_chord(k) { chords.push((ch, Act::Lang(LANG_IDS[i]))); bound[i] = true; }
        }
        let cyc_chord = parse_chord(&self.cycle_key);
        if let Some(ch) = cyc_chord { chords.push((ch, Act::Cycle)); }
        // Лише клавіша "по колу", без прямих клавіш: у цикл беремо всі мови (зайву вимикають порожнім значенням тільки поряд з прямими)
        if cyc_chord.is_some() && !bound.iter().any(|&b| b) { bound = [true; 3]; }
        let mut cyc: Vec<i32> = vec![];
        for &id in &self.lang_order {
            if let Some(i) = lang_idx(id) { if bound[i] && !cyc.contains(&id) { cyc.push(id); } }
        }
        self.tap_map = tap; self.caps_lang = caps; self.cycle = cyc; self.chords = chords;
    }
    pub fn no_switch(&self, app: &str) -> bool { !self.no_switch_apps.is_empty() && self.no_switch_apps.iter().any(|a| a == app) }
}

static CFG: RwLock<Option<Arc<Config>>> = RwLock::new(None);
pub fn cfg() -> Arc<Config> {
    if let Some(c) = CFG.read().unwrap_or_else(|e| e.into_inner()).as_ref() { return c.clone(); }
    let c = Arc::new(Config::default());
    *CFG.write().unwrap_or_else(|e| e.into_inner()) = Some(c.clone());
    c
}
pub fn set_cfg(c: Config) { *CFG.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(c)); }
/// Змінити налаштування й зберегти в ini.
pub fn update_cfg(f: impl FnOnce(&mut Config)) {
    let mut c = (*cfg()).clone();
    f(&mut c);
    c.recompute();
    set_cfg(c);
    save_cfg();
}

pub fn name_vk(n: &str) -> u32 {
    match n {
        "CapsLock" => 0x14, "LShift" => 0xA0, "RShift" => 0xA1, "LCtrl" => 0xA2, "RCtrl" => 0xA3, "LAlt" => 0xA4, "RAlt" => 0xA5,
        _ => 0,
    }
}

/// "Ctrl+Space", "Win+Space", "Alt+1", "Ctrl+Shift", "F9" -> акорд. Одиночні клавіші (LShift, CapsLock...) - не акорди.
/// Модифікатори: Shift, Ctrl, Alt, Win (без різниці лівий/правий). Лише модифікатори - не менше двох і без Win.
/// Звичайна клавіша без модифікатора дозволена лише для F1-F24, Pause, Scroll (щоб не перехопити набір тексту).
pub fn parse_chord(s: &str) -> Option<Chord> {
    let s = s.trim();
    if s.is_empty() || name_vk(s) != 0 { return None; }
    let parts: Vec<&str> = s.split('+').map(|p| p.trim()).collect();
    let (mut mods, mut key) = (0u8, 0u32);
    for (i, p) in parts.iter().enumerate() {
        let m = match p.to_lowercase().as_str() { "shift" => M_SHIFT, "ctrl" | "control" => M_CTRL, "alt" => M_ALT, "win" => M_WIN, _ => 0 };
        if m != 0 {
            if mods & m != 0 { return None; }
            mods |= m;
        } else {
            if i != parts.len() - 1 { return None; }
            key = key_vk(p)?;
            if matches!(key, 0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C | 0x14) { return None; }
        }
    }
    if key == 0 {
        if mods.count_ones() < 2 || mods & M_WIN != 0 { return None; }
    } else if mods == 0 && !(0x70..=0x87).contains(&key) && key != 0x13 && key != 0x91 {
        return None;
    }
    Some(Chord { mods, key })
}

/// Ім'я клавіші виправлення (як у System.Windows.Forms.Keys) -> VK.
pub fn key_vk(s: &str) -> Option<u32> {
    let l = s.trim().to_lowercase();
    if l.len() == 1 && l.as_bytes()[0].is_ascii_digit() { return Some(0x30 + (l.as_bytes()[0] - b'0') as u32); }
    if let Ok(n) = l.parse::<u32>() { return if n > 0 && n < 256 { Some(n) } else { None }; }
    if l.len() == 1 { let c = l.as_bytes()[0]; if c.is_ascii_lowercase() { return Some((c - b'a') as u32 + 0x41); } }
    if l.len() == 2 && l.starts_with('d') { if let Ok(n) = l[1..].parse::<u32>() { return Some(0x30 + n); } }
    if let Some(r) = l.strip_prefix("numpad") { if let Ok(n) = r.parse::<u32>() { if n < 10 { return Some(0x60 + n); } } }
    if let Some(r) = l.strip_prefix('f') { if let Ok(n) = r.parse::<u32>() { if (1..=24).contains(&n) { return Some(0x6F + n); } } }
    Some(match l.as_str() {
        "pause" => 0x13, "scroll" => 0x91, "insert" => 0x2D, "delete" => 0x2E, "home" => 0x24, "end" => 0x23,
        "pageup" | "prior" => 0x21, "pagedown" | "next" => 0x22, "printscreen" | "snapshot" => 0x2C, "apps" => 0x5D,
        "tab" => 0x09, "escape" | "esc" => 0x1B, "back" | "backspace" => 0x08, "space" => 0x20, "return" | "enter" => 0x0D,
        "numlock" => 0x90, "oemtilde" | "oem3" => 0xC0, "oemminus" => 0xBD, "oemplus" => 0xBB,
        "oemopenbrackets" | "oem4" => 0xDB, "oem6" | "oemclosebrackets" => 0xDD, "oem5" | "oempipe" => 0xDC,
        "oem1" | "oemsemicolon" => 0xBA, "oem7" | "oemquotes" => 0xDE, "oemcomma" => 0xBC, "oemperiod" => 0xBE,
        "oem2" | "oemquestion" => 0xBF,
        _ => return None,
    })
}

/// "C:\x\Game.exe", "game.exe", "Game" -> "game"
pub fn app_name(s: &str) -> String {
    let s = s.trim().trim_matches('"').to_lowercase();
    let s = match s.rfind('\\') { Some(i) => s[i + 1..].to_string(), None => s };
    s.strip_suffix(".exe").map(|x| x.to_string()).unwrap_or(s)
}
pub fn parse_apps<'a>(items: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut l: Vec<String> = vec![];
    for x in items { let a = app_name(x); if !a.is_empty() && !l.contains(&a) { l.push(a); } }
    l
}

pub fn parse_order(s: &str) -> Vec<i32> {
    let mut l: Vec<i32> = vec![];
    for part in s.split(',') {
        let p = part.trim().to_uppercase();
        if let Some(i) = LANG_CODES.iter().position(|&c| c == p) { if !l.contains(&LANG_IDS[i]) { l.push(LANG_IDS[i]); } }
    }
    for id in [0x409, 0x422, 0x419] { if !l.contains(&id) { l.push(id); } }
    l
}

fn b(v: bool) -> i32 { v as i32 }

pub fn save_cfg() {
    let c = cfg();
    let mut s = String::new();
    s.push_str("; KeylaPlus. Клавіші мов: CapsLock LShift RShift LCtrl RCtrl LAlt RAlt - одиночне натискання; або акорд: Ctrl+Space, Win+Space, Alt+1, Ctrl+Shift (порожнє = не використовувати).\r\n[Keys]\r\n");
    for i in 0..3 { s.push_str(&format!("{}={}\r\n", LANG_CODES[i], c.lang_key[i])); }
    s.push_str(&format!("; Наступна мова по колу (порядок LangOrder): клавіша або акорд, напр. Ctrl+Shift. Порожнє - вимкнено.\r\nCycle={}\r\n", c.cycle_key));
    s.push_str(&format!("; Клавіша виправлення: останнє слово, а якщо його немає - виділений текст.\r\nConvert={}\r\n", c.convert_name));
    s.push_str(&format!("; Автовиправлення слів при пробілі (1 - так, 0 - ні).\r\nAuto={}\r\n", b(c.auto)));
    s.push_str(&format!("; Виправляти опечатки на найближче слово зі словника (1 - так, 0 - ні).\r\nTypo={}\r\n", b(c.typo)));
    s.push_str(&format!("; Головна мова (EN/RU/UA): у ній не виправляються опечатки, Pause повертає в неї.\r\nMain={}\r\n", c.main_name()));
    s.push_str(&format!("; Порядок пріоритету мов для автовиправлення та циклу Pause (наприклад: EN,UA,RU).\r\nLangOrder={}\r\n", c.order_text(",")));
    s.push_str(&format!("; Опції головної мови (1 - так, 0 - ні): MainPause - Pause повертає в головну; MainNoTypo - без опечаткових виправлень у ній; SkipSecure - без автовиправлення в полях пароля і програмах зі списку нижче.\r\nMainPause={}\r\nMainNoTypo={}\r\nSkipSecure={}\r\n", b(c.main_pause), b(c.main_no_typo), b(c.skip_secure)));
    s.push_str(&format!("; Програми (імена процесів), де автовиправлення вимкнене; ручний Pause працює.\r\nNoAutoApps={}\r\n", c.no_auto_apps.join(",")));
    s.push_str(&format!("; Програми (імена процесів), у яких мова не перемикається автоматично; клавіші мов і Pause працюють.\r\nNoSwitchApps={}\r\n", c.no_switch_apps.join(",")));
    s.push_str(&format!("; У полях пароля автоматично вмикати головну мову (1 - так, 0 - ні).\r\nPwdSwitch={}\r\n", b(c.pwd_switch)));
    s.push_str(&format!("; Значок мови в треї: 1 - прапорці, 0 - літери EN/RU/UA.\r\nTrayFlags={}\r\n", b(c.tray_flags)));
    s.push_str(&format!("; Скільки мс найдовше може тривати \"одиночне\" натискання Shift/Ctrl/Alt.\r\nTapMs={}\r\n", c.tap_ms));
    s.push_str(&format!("; Журнал рішень у KeylaPlus.log поруч з exe (1 - писати, 0 - ні).\r\nDebug={}\r\n", b(c.debug)));
    write_utf8_bom(&ini_path(), &s);
}

fn write_utf8_bom(p: &std::path::Path, s: &str) {
    let mut v = vec![0xEF, 0xBB, 0xBF];
    v.extend_from_slice(s.as_bytes());
    let _ = std::fs::write(p, v);
}
fn read_utf8(p: &std::path::Path) -> Option<String> {
    let v = std::fs::read(p).ok()?;
    let s = String::from_utf8_lossy(&v).into_owned();
    Some(s.strip_prefix('\u{feff}').map(|x| x.to_string()).unwrap_or(s))
}

pub fn load_cfg() {
    if !ini_path().exists() { save_cfg(); }
    let text = read_utf8(&ini_path()).unwrap_or_default();
    let mut d: HashMap<String, String> = HashMap::new();
    for line in text.lines() {
        let s = line.trim();
        if s.is_empty() || s.starts_with(';') || s.starts_with('[') { continue; }
        if let Some(i) = s.find('=') { if i > 0 { d.insert(s[..i].trim().to_lowercase(), s[i + 1..].trim().to_string()); } }
    }
    let mut c = (*cfg()).clone();
    let get = |k: &str| d.get(&k.to_lowercase()).cloned();
    for i in 0..3 { if let Some(v) = get(LANG_CODES[i]) { c.lang_key[i] = v; } }
    if let Some(v) = get("Cycle") { c.cycle_key = v; }
    if let Some(v) = get("TapMs") { if let Ok(n) = v.parse::<u32>() { if n > 0 { c.tap_ms = n; } } }
    if let Some(v) = get("Auto") { c.auto = v == "1"; }
    if let Some(v) = get("Typo") { c.typo = v == "1"; }
    if let Some(v) = get("TrayFlags") { c.tray_flags = v == "1"; }
    if let Some(v) = get("PwdSwitch") { c.pwd_switch = v == "1"; }
    if let Some(v) = get("Main") { if let Some(i) = LANG_CODES.iter().position(|&x| x == v.to_uppercase()) { c.main_lang = LANG_IDS[i]; } }
    if let Some(v) = get("LangOrder") { c.lang_order = parse_order(&v); }
    if let Some(v) = get("MainPause") { c.main_pause = v == "1"; }
    if let Some(v) = get("MainNoTypo") { c.main_no_typo = v == "1"; }
    if let Some(v) = get("SkipSecure") { c.skip_secure = v == "1"; }
    if let Some(v) = get("Debug") { c.debug = v == "1"; }
    if let Some(v) = get("NoAutoApps") { c.no_auto_apps = parse_apps(v.split(',')); }
    if let Some(v) = get("NoSwitchApps") { c.no_switch_apps = parse_apps(v.split(',')); }
    if let Some(v) = get("Convert") { if !v.is_empty() { if let Some(vk) = key_vk(&v) { c.convert_vk = vk; c.convert_name = v; } } }
    c.recompute();
    set_cfg(c);
}

// ---------- Винятки: секції [ALL] [EN] [RU] [UA], під ними слова ----------
pub const EXC_NAMES: [&str; 4] = ["ALL", "EN", "RU", "UA"];
pub const EXC_IDS: [i32; 4] = [0, 0x409, 0x419, 0x422];
pub type ExcMap = HashMap<i32, HashSet<String>>;
static EXC: OnceLock<Mutex<ExcMap>> = OnceLock::new();
fn exc() -> &'static Mutex<ExcMap> { EXC.get_or_init(|| Mutex::new(parse_exc::<&str>(&[]))) }

pub fn trim_word(w: &str) -> &str {
    w.trim_matches(|c: char| " \t.,;:!?\"'()-/\\[]{}<>`~".contains(c))
}
pub fn is_exception(w: &str, lang: i32) -> bool {
    let w = trim_word(w).to_lowercase();
    let g = lock(exc());
    g.get(&0).map_or(false, |h| h.contains(&w)) || g.get(&lang).map_or(false, |h| h.contains(&w))
}
pub fn parse_exc<S: AsRef<str>>(lines: &[S]) -> ExcMap {
    let mut d: ExcMap = EXC_IDS.iter().map(|&i| (i, HashSet::new())).collect();
    let mut cur = 0;
    for line in lines {
        let s = line.as_ref().trim();
        if s.chars().count() > 2 && s.starts_with('[') && s.ends_with(']') {
            let name = s[1..s.len() - 1].to_uppercase();
            if let Some(i) = EXC_NAMES.iter().position(|&n| n == name) { cur = EXC_IDS[i]; }
            continue;
        }
        let w = trim_word(s).to_lowercase();
        if !w.is_empty() { d.get_mut(&cur).unwrap().insert(w); }
    }
    d
}
pub fn exc_words(id: i32) -> Vec<String> {
    let mut l: Vec<String> = lock(exc()).get(&id).map(|h| h.iter().cloned().collect()).unwrap_or_default();
    l.sort();
    l
}
pub fn set_exc(m: ExcMap) { *lock(exc()) = m; }
pub fn save_exc() {
    let mut s = String::new();
    for i in 0..4 {
        s.push_str(&format!("[{}]\r\n", EXC_NAMES[i]));
        for w in exc_words(EXC_IDS[i]) { s.push_str(&w); s.push_str("\r\n"); }
    }
    write_utf8_bom(&exc_path(), &s);
}
pub fn load_exceptions() {
    if !exc_path().exists() { write_utf8_bom(&exc_path(), "[RU]\r\nеще\r\n"); }
    let t = read_utf8(&exc_path()).unwrap_or_default();
    let lines: Vec<&str> = t.lines().collect();
    set_exc(parse_exc(&lines));
}
pub fn add_exception(w: &str, lang: i32) {
    let w = trim_word(w).to_lowercase();
    if w.is_empty() { return; }
    { let mut g = lock(exc()); match g.get_mut(&lang) { Some(h) => { h.insert(w); } None => return } }
    save_exc();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn order() { assert_eq!(parse_order("UA, RU"), vec![0x422, 0x419, 0x409]); assert_eq!(parse_order(""), vec![0x409, 0x422, 0x419]); }
    #[test]
    fn apps() { assert_eq!(app_name("\"C:\\x\\Game.EXE\""), "game"); assert_eq!(app_name("Code"), "code"); }
    #[test]
    fn keys() { assert_eq!(key_vk("Pause"), Some(0x13)); assert_eq!(key_vk("F9"), Some(0x78)); assert_eq!(key_vk("zzz"), None); }
    #[test]
    fn exc() {
        let m = parse_exc(&["еще", "[RU]", "коммиты", "[ua]", "забув"]);
        assert!(m[&0].contains("еще")); assert!(m[&0x419].contains("коммиты")); assert!(m[&0x422].contains("забув"));
        assert_eq!(trim_word("(слово)."), "слово");
    }
    #[test]
    fn recompute() {
        let c = Config::default();
        assert_eq!(c.caps_lang, 0x409);
        assert_eq!(c.cycle, vec![0x409, 0x422, 0x419]);
        assert!(c.tap_map.contains(&(0xA0, 0x419)) && c.tap_map.contains(&(0xA2, 0x422)));
    }

    #[test]
    fn terminals() { assert!(is_terminal("windowsterminal") && is_terminal("pwsh")); assert!(!is_terminal("code") && !is_terminal("notepad")); }
    #[test]
    fn keys_more() {
        assert_eq!(key_vk("  PAUSE "), Some(0x13));
        assert_eq!(key_vk("a"), Some(0x41));
        assert_eq!(key_vk("D5"), Some(0x35));
        assert_eq!(key_vk("Numpad3"), Some(0x63));
        assert_eq!(key_vk("F24"), Some(0x87));
        assert_eq!(key_vk("F25"), None);
        assert_eq!(key_vk("0"), Some(0x30));
        assert_eq!(key_vk("5"), Some(0x35));
        assert_eq!(key_vk("19"), Some(19)); // кілька цифр - числовий VK
        assert_eq!(key_vk("256"), None);
        assert_eq!(name_vk("RAlt"), 0xA5);
        assert_eq!(name_vk("nonsense"), 0);
    }
    #[test]
    fn apps_dedupe() {
        assert_eq!(parse_apps(["Code", "code.exe", " ", "\"C:\\a\\Code.EXE\"", "pwsh"]), vec!["code", "pwsh"]);
    }
    #[test]
    fn order_dedupe_and_unknown() {
        assert_eq!(parse_order("ua, UA, xx, ru"), vec![0x422, 0x419, 0x409]);
    }
    #[test]
    fn recompute_custom_keys() {
        let mut c = Config::default();
        c.lang_key = ["".into(), "RShift".into(), "CapsLock".into()];
        c.lang_order = vec![0x422, 0x409, 0x419];
        c.recompute();
        assert_eq!(c.caps_lang, 0x422);
        assert_eq!(c.tap_map, vec![(0xA1, 0x419)]);
        assert_eq!(c.cycle, vec![0x422, 0x419]); // EN без клавіші не потрапляє в цикл
        c.main_lang = 0x419;
        assert_eq!(c.prio(), vec![0x419, 0x422]);
    }
    #[test]
    fn chords_parse() {
        assert_eq!(parse_chord("Ctrl+Space"), Some(Chord { mods: M_CTRL, key: 0x20 }));
        assert_eq!(parse_chord(" win + space "), Some(Chord { mods: M_WIN, key: 0x20 }));
        assert_eq!(parse_chord("Alt+1"), Some(Chord { mods: M_ALT, key: 0x31 }));
        assert_eq!(parse_chord("Ctrl+Shift"), Some(Chord { mods: M_CTRL | M_SHIFT, key: 0 }));
        assert_eq!(parse_chord("Ctrl+Alt+F9"), Some(Chord { mods: M_CTRL | M_ALT, key: 0x78 }));
        assert_eq!(parse_chord("F9"), Some(Chord { mods: 0, key: 0x78 }));
        for bad in ["", "Space", "a", "Ctrl", "Ctrl+", "+", "Ctrl+Ctrl+A", "Win+Shift", "Ctrl+Space+A", "Ctrl+nonsense", "Ctrl+Shift+Ctrl", "LShift", "CapsLock"] {
            assert_eq!(parse_chord(bad), None, "{bad}");
        }
    }
    #[test]
    fn chords_in_config() {
        let mut c = Config::default();
        c.lang_key = ["Ctrl+Space".into(), "".into(), "LCtrl".into()];
        c.cycle_key = "Ctrl+Shift".into();
        c.recompute();
        assert_eq!(c.caps_lang, 0);
        assert_eq!(c.tap_map, vec![(0xA2, 0x422)]);
        assert!(c.chords.contains(&(Chord { mods: M_CTRL, key: 0x20 }, Act::Lang(0x409))));
        assert!(c.chords.contains(&(Chord { mods: M_CTRL | M_SHIFT, key: 0 }, Act::Cycle)));
        assert_eq!(c.cycle, vec![0x409, 0x422]); // RU без клавіші поза циклом
        // лише клавіша "по колу": у цикл усі мови
        c.lang_key = ["".into(), "".into(), "".into()];
        c.recompute();
        assert_eq!(c.cycle, vec![0x409, 0x422, 0x419]);
        // зіпсований акорд - як порожній
        c.cycle_key = "Ctrl+".into();
        c.recompute();
        assert!(c.cycle.is_empty() && c.chords.is_empty());
    }
    #[test]
    fn no_switch_empty_means_never() {
        let mut c = Config::default();
        assert!(!c.no_switch("code"));
        c.no_switch_apps = vec!["code".into()];
        assert!(c.no_switch("code") && !c.no_switch("pwsh"));
    }
    #[test]
    fn exceptions_trim_and_case() {
        let m = parse_exc(&["[ru]", "  \"Еще\"!  ", "", "[bogus]", "x"]);
        assert!(m[&0x419].contains("еще"));
        assert!(m[&0x419].contains("x")); // невідома секція не змінює поточну
    }
    /// Єдиний тест, що чіпає файлову систему й глобальний DIR: ini і Exceptions.txt у тимчасовій теці.
    #[test]
    fn files_roundtrip() {
        let d = std::env::temp_dir().join(format!("keylaplus_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        init_dir(d.clone());
        update_cfg(|c| {
            c.cycle_key = "Ctrl+Shift".into(); c.lang_key[0] = "Ctrl+Space".into();
            c.debug = true; c.auto = true; c.typo = true; c.tap_ms = 450; c.main_lang = 0x422;
            c.lang_key[1] = "RShift".into();
            c.lang_order = parse_order("UA, EN, RU");
            c.no_switch_apps = vec!["game".into()];
            c.convert_name = "F9".into(); c.convert_vk = 0x78;
        });
        set_cfg(Config::default());
        load_cfg();
        let c = cfg();
        assert!(c.debug && c.auto && c.typo && c.tap_ms == 450 && c.main_lang == 0x422);
        assert_eq!(c.lang_key[1], "RShift");
        assert_eq!(c.cycle_key, "Ctrl+Shift");
        assert_eq!(c.lang_key[0], "Ctrl+Space");
        assert_eq!(c.lang_order, vec![0x422, 0x409, 0x419]);
        assert_eq!(c.no_switch_apps, vec!["game"]);
        assert_eq!(c.convert_vk, 0x78);
        // кирилиця в ini - UTF-8 з BOM
        let raw = std::fs::read(ini_path()).unwrap();
        assert_eq!(&raw[..3], &[0xEF, 0xBB, 0xBF]);

        add_exception("Слово,", 0x419);
        set_exc(parse_exc::<&str>(&[]));
        load_exceptions();
        assert!(is_exception("слово", 0x419));
        assert!(!is_exception("слово", 0x409));
        assert!(is_exception("еще", 0x419) == false);
        let _ = std::fs::remove_dir_all(&d);
    }
}
