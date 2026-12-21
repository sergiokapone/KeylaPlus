// Серце програми: хуки клавіатури/миші, буфер набраних клавіш, перемикання мов,
// виправлення слів (Pause, автовиправлення, опечатки), перевірка правопису Windows.
use crate::cfg::{self, cfg, lock, Config};
use crate::{clip, sys::*};
use std::collections::HashSet;
use std::panic::catch_unwind;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub static PAUSED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy)]
pub struct Rec { pub scan: u16, pub shift: bool }

struct BufSt { recs: Vec<Rec>, ver: u32, pause_order: Option<Vec<i32>>, pause_pos: usize, pause_ver: u32 }
impl BufSt {
    fn reset(&mut self) { self.recs.clear(); self.ver = self.ver.wrapping_add(1); self.pause_order = None; }
    fn touch(&mut self) { self.ver = self.ver.wrapping_add(1); self.pause_order = None; }
}
static BUF: Mutex<BufSt> = Mutex::new(BufSt { recs: Vec::new(), ver: 0, pause_order: None, pause_pos: 0, pause_ver: u32::MAX });
static CONVERT: Mutex<()> = Mutex::new(());

#[derive(Clone)]
struct AutoFix { src_lang: i32, word: String, orig: Option<Vec<Rec>>, new_len: usize }
static LAST_AUTO: Mutex<Option<AutoFix>> = Mutex::new(None);
struct SelState { orig: String, orig_lang: i32, order: Vec<i32>, pos: usize, last_len: usize, hwnd: isize }
static LAST_SEL: Mutex<Option<SelState>> = Mutex::new(None);

static PWD_UNTIL: AtomicU32 = AtomicU32::new(0);
pub fn bump_pwd_check() { PWD_UNTIL.store(tick().wrapping_add(3000), Relaxed); }
pub fn buf_clear() {
    *lock(&LAST_AUTO) = None;
    *lock(&LAST_SEL) = None;
    lock(&BUF).reset();
}

// ---------- Хуки ----------
/// peak - які модифікатори були натиснуті разом за поточний "епізод" (для акордів Ctrl+Shift); dirty - у ньому була
/// звичайна клавіша чи клік мишею, тоді акорд з одних модифікаторів не спрацьовує.
#[derive(Default)]
struct HookSt { down: HashSet<u32>, swallow_up: HashSet<u32>, tap_vk: u32, tap_time: u32, peak: u8, peak_t: u32, dirty: bool }
static HS: OnceLock<Mutex<HookSt>> = OnceLock::new();
fn hs() -> &'static Mutex<HookSt> { HS.get_or_init(|| Mutex::new(HookSt::default())) }
static HOOK_TID: AtomicU32 = AtomicU32::new(0);
static HOOK_THREAD: Mutex<Option<std::thread::JoinHandle<()>>> = Mutex::new(None);

/// Тестовий запуск (--test): без хуків і без жодних дій з клавіатурою.
pub static TEST_MODE: AtomicBool = AtomicBool::new(false);
/// --sim: хук приймає чужі штучні натискання (для автоматичного тесту), власні ігнорує за маркером.
pub static SIM_MODE: AtomicBool = AtomicBool::new(false);

/// Після (пере)читання ini: якщо CapsLock призначено на мову - вимкнути вже ввімкнений Caps.
pub fn after_load() {
    let c = cfg();
    if !TEST_MODE.load(Relaxed) && c.caps_lang != 0 && key_state(0x14) & 1 != 0 { tap(0x14); }
}

/// Скинути стан клавіш (після паузи).
pub fn reset_hook_state() {
    buf_clear();
    let mut h = lock(hs());
    h.down.clear(); h.swallow_up.clear(); h.tap_vk = 0; h.peak = 0;
}

/// Хуки живуть в окремому потоці, який нічого більше не робить: якщо хук не відповідає ~300 мс
/// (а головний потік може затриматися на значку в треї чи діалозі), Windows мовчки його знімає.
pub fn start_hooks() {
    let h = std::thread::Builder::new().stack_size(256 * 1024).spawn(|| unsafe {
        let _ = windows::Win32::System::Threading::SetThreadPriority(windows::Win32::System::Threading::GetCurrentThread(), windows::Win32::System::Threading::THREAD_PRIORITY_HIGHEST);
        HOOK_TID.store(windows::Win32::System::Threading::GetCurrentThreadId(), Relaxed);
        let m = GetModuleHandleW(None).map(|m| HINSTANCE(m.0)).ok();
        let kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_proc), m, 0).ok();
        let ms = SetWindowsHookExW(WH_MOUSE_LL, Some(ms_proc), m, 0).ok();
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 { let _ = TranslateMessage(&msg); DispatchMessageW(&msg); }
        if let Some(h) = kb { let _ = UnhookWindowsHookEx(h); }
        if let Some(h) = ms { let _ = UnhookWindowsHookEx(h); }
    });
    if let Ok(h) = h { *lock(&HOOK_THREAD) = Some(h); }
}
pub fn stop_hooks() {
    let tid = HOOK_TID.swap(0, Relaxed);
    if tid != 0 { unsafe { let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0)); } }
    if let Some(h) = lock(&HOOK_THREAD).take() { let _ = h.join(); }
}

unsafe extern "system" fn ms_proc(n: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if n >= 0 && !PAUSED.load(Relaxed) {
        let m = w.0 as u32;
        if m == 0x201 || m == 0x204 || m == 0x207 {
            let _ = catch_unwind(|| {
                { let mut h = lock(hs()); h.tap_vk = 0; h.dirty = true; }
                buf_clear();
                bump_pwd_check();
            });
        }
    }
    CallNextHookEx(None, n, w, l)
}

unsafe extern "system" fn kb_proc(n: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if n >= 0 && !PAUSED.load(Relaxed) {
        let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
        let injected = k.flags.0 & 0x10 != 0;
        if !injected || (SIM_MODE.load(Relaxed) && k.dwExtraInfo != MAGIC) { // штучні натискання ігноруємо (у --sim - крім наших власних)
            let m = w.0 as u32;
            let is_down = m == WM_KEYDOWN || m == WM_SYSKEYDOWN;
            let (vk, scan, time) = (k.vkCode, k.scanCode, k.time);
            if let Ok(true) = catch_unwind(|| handle(vk, scan, time, is_down)) { return LRESULT(1); }
        }
    }
    CallNextHookEx(None, n, w, l)
}

fn is_shift(v: u32) -> bool { v == 0x10 || v == 0xA0 || v == 0xA1 }
fn is_ctrl(v: u32) -> bool { v == 0x11 || v == 0xA2 || v == 0xA3 }
fn is_alt(v: u32) -> bool { v == 0x12 || v == 0xA4 || v == 0xA5 }
fn is_win(v: u32) -> bool { v == 0x5B || v == 0x5C }
fn held(h: &HookSt, f: fn(u32) -> bool) -> bool { h.down.iter().any(|&v| f(v)) }

fn mod_bit(v: u32) -> u8 { if is_shift(v) { cfg::M_SHIFT } else if is_ctrl(v) { cfg::M_CTRL } else if is_alt(v) { cfg::M_ALT } else if is_win(v) { cfg::M_WIN } else { 0 } }
fn cur_mods(h: &HookSt) -> u8 { h.down.iter().fold(0, |a, &v| a | mod_bit(v)) }
fn find_chord(c: &Config, mods: u8, key: u32) -> Option<cfg::Act> { c.chords.iter().find(|(ch, _)| ch.key == key && ch.mods == mods).map(|(_, a)| *a) }

/// Наступна мова по колу LangOrder (з тих, що встановлені).
#[cfg_attr(test, allow(dead_code))]
fn cycle_next(c: &Config) {
    if c.cycle.len() < 2 { return; }
    let cur = cur_lang();
    let start = c.cycle.iter().position(|&x| x == cur).map_or(0, |i| i + 1);
    for k in 0..c.cycle.len() {
        let l = c.cycle[(start + k) % c.cycle.len()];
        if l != cur && find_hkl(l).is_some() { switch_to(l); buf_clear(); return; }
    }
}
/// Виконати дію акорду. mods - модифікатори, які ще затиснуті (Alt/Win без "іншої клавіші" відкрили б меню/Start).
#[allow(unused_variables)]
fn fire(c: &Config, a: cfg::Act, mods: u8) {
    #[cfg(test)]
    { FIRED.with(|f| f.borrow_mut().push(a)); return; }
    #[cfg(not(test))]
    {
        if mods & (cfg::M_ALT | cfg::M_WIN) != 0 { tap(0xE8); }
        match a { cfg::Act::Lang(l) => { switch_to(l); buf_clear(); } cfg::Act::Cycle => cycle_next(c) }
    }
}
#[cfg(test)]
thread_local! { static FIRED: std::cell::RefCell<Vec<cfg::Act>> = const { std::cell::RefCell::new(Vec::new()) }; }

fn prune_down(h: &mut HookSt, except: u32) {
    if cfg!(test) { return; } // у тестах клавіші штучні, GetAsyncKeyState їх не бачить
    let stale: Vec<u32> = h.down.iter().copied().filter(|&v| v != except && !h.swallow_up.contains(&v) && !async_down(v)).collect();
    for v in stale { h.down.remove(&v); }
}

fn handle(vk: u32, scan: u32, time: u32, is_down: bool) -> bool {
    let c = cfg();
    let mut h = lock(hs());
    handle_in(&c, &mut h, vk, scan, time, is_down)
}

fn handle_in(c: &Config, h: &mut HookSt, vk: u32, scan: u32, time: u32, is_down: bool) -> bool {
    prune_down(h, vk);
    if !is_down {
        h.down.remove(&vk);
        if h.swallow_up.remove(&vk) { return true; }
        if h.down.is_empty() && h.peak != 0 {
            // відпущено все: акорд з одних модифікаторів (Ctrl+Shift) - якщо між ними не було інших клавіш і вклалися в TapMs
            let (peak, ok) = (h.peak, !h.dirty && time.wrapping_sub(h.peak_t) <= c.tap_ms);
            h.peak = 0;
            if ok {
                if let Some(a) = find_chord(c, peak, 0) { h.tap_vk = 0; fire(c, a, 0); return false; }
            }
        }
        if h.tap_vk == vk && h.down.is_empty() && time.wrapping_sub(h.tap_time) <= c.tap_ms {
            if let Some(&(_, lang)) = c.tap_map.iter().find(|(v, _)| *v == vk) {
                if is_alt(vk) { tap(0xE8); } // щоб одиночний Alt не відкрив меню програми
                switch_to(lang);
                buf_clear();
            }
        }
        h.tap_vk = 0;
        return false;
    }
    let repeat = h.down.contains(&vk);

    // CapsLock - перемикає на свою мову і ніколи не вмикає Caps
    if vk == 0x14 && c.caps_lang != 0 {
        h.tap_vk = 0;
        if !repeat { h.down.insert(vk); switch_to(c.caps_lang); buf_clear(); }
        h.swallow_up.insert(vk);
        return true;
    }

    if is_shift(vk) || is_ctrl(vk) || is_alt(vk) {
        if !repeat {
            if (is_shift(vk) && (held(h, is_alt) || held(h, is_ctrl))) || ((is_alt(vk) || is_ctrl(vk)) && held(h, is_shift)) { buf_clear(); }
            if h.down.is_empty() { h.peak = mod_bit(vk); h.peak_t = time; h.dirty = false; }
            else if h.peak != 0 && !h.dirty { h.peak |= mod_bit(vk); }
            else { h.dirty = true; }
            h.tap_vk = if h.down.is_empty() { vk } else { 0 };
            h.tap_time = time;
            h.down.insert(vk);
        }
        return false;
    }
    h.down.insert(vk);
    h.tap_vk = 0;
    h.dirty = true;
    if is_win(vk) { return false; }

    // акорд "модифікатори + клавіша" (Ctrl+Space, Win+Space): клавішу поглинаємо, дію виконуємо один раз
    if let Some(a) = find_chord(c, cur_mods(h), vk) {
        let m = cur_mods(h);
        h.swallow_up.insert(vk);
        if !repeat { buf_clear(); fire(c, a, m); }
        return true;
    }

    if vk == c.convert_vk && !held(h, is_ctrl) && !held(h, is_alt) && !held(h, is_win) && !held(h, is_shift) {
        h.swallow_up.insert(vk);
        if !repeat { let _ = std::thread::Builder::new().stack_size(512 * 1024).spawn(do_convert); }
        return true;
    }

    if held(h, is_ctrl) || held(h, is_alt) || held(h, is_win) { buf_clear(); return false; }

    let shift = held(h, is_shift);
    let prev_auto = lock(&LAST_AUTO).take();
    *lock(&LAST_SEL) = None;
    if vk == 0x09 || vk == 0x0D || vk == 0x1B || (0x21..=0x28).contains(&vk) { bump_pwd_check(); }
    let mut check: Option<(Vec<Rec>, u32)> = None;
    {
        let mut b = lock(&BUF);
        if prev_auto.map_or(false, |a| a.orig.is_some()) { b.reset(); }
        if vk == 0x08 {
            if !b.recs.is_empty() { b.recs.pop(); b.touch(); }
        } else if vk == 0x20 {
            let n = b.recs.len();
            if n > 0 && n < 80 {
                let first = b.recs[n - 1].scan != 0x39;
                b.recs.push(Rec { scan: 0x39, shift: false });
                b.touch();
                if (c.auto || c.typo) && first { check = Some((b.recs.clone(), b.ver)); }
            } else if n >= 80 { b.reset(); }
        } else if (0x30..=0x5A).contains(&vk) || (0xBA..=0xC0).contains(&vk) || (0xDB..=0xDF).contains(&vk) || vk == 0xE2 {
            if b.recs.last().map_or(false, |r| r.scan == 0x39) { b.recs.clear(); } // новий рядок слів
            b.recs.push(Rec { scan: scan as u16, shift });
            if b.recs.len() > 80 { b.recs.remove(0); }
            b.touch();
        } else { b.reset(); }
    }
    if let Some((snap, ver)) = check {
        let _ = std::thread::Builder::new().stack_size(512 * 1024).spawn(move || { let _ = catch_unwind(|| auto_check(snap, ver)); });
    }
    false
}

// ---------- Виправлення ----------
fn build_pause_order(c: &Config, start: i32) -> Vec<i32> {
    let cyc = &c.cycle;
    let mut order = vec![start];
    if c.main_pause && start != c.main_lang && cyc.contains(&c.main_lang) && find_hkl(c.main_lang).is_some() { order.push(c.main_lang); }
    match cyc.iter().position(|&x| x == start) {
        None => { for &l in cyc { if !order.contains(&l) && find_hkl(l).is_some() { order.push(l); } } }
        Some(idx) => {
            for k in 1..cyc.len() {
                let l = cyc[(idx + k) % cyc.len()];
                if !order.contains(&l) && find_hkl(l).is_some() { order.push(l); }
            }
        }
    }
    order
}

fn do_convert() {
    let _ = catch_unwind(do_convert_in);
}
fn do_convert_in() {
    let c = cfg();
    if c.cycle.len() < 2 { return; }
    let _g = lock(&CONVERT);
    let (b, ver) = { let g = lock(&BUF); (g.recs.clone(), g.ver) };
    let cur = cur_lang();
    let la = lock(&LAST_AUTO).clone();
    if let (false, Some(la)) = (b.is_empty(), la.as_ref()) {
        *lock(&LAST_AUTO) = None;
        cfg::add_exception(&la.word, la.src_lang);
        if let Some(orig) = &la.orig {
            // Pause відразу після виправлення опечатки: повернути як було і запам'ятати слово
            let mut l = vec![];
            append_recs(&mut l, orig);
            retype(la.new_len, &l);
        } else {
            // Pause відразу після автовиправлення: скасувати і запам'ятати слово як виняток
            convert_typed_to(&b, la.src_lang, None);
        }
    } else if !b.is_empty() {
        convert_typed(&c, &b, cur, ver);
    } else {
        convert_selection(&c, cur);
    }
}

fn convert_typed(c: &Config, b: &[Rec], cur: i32, ver: u32) {
    let (order, next_pos);
    {
        let mut g = lock(&BUF);
        if g.pause_order.is_none() || g.pause_ver != ver {
            g.pause_order = Some(build_pause_order(c, cur));
            g.pause_pos = 0;
            g.pause_ver = ver;
        }
        let o = g.pause_order.as_ref().unwrap();
        if o.len() < 2 { return; }
        next_pos = (g.pause_pos + 1) % o.len();
        order = o.clone();
    }
    if convert_typed_to(b, order[next_pos], None) {
        let mut g = lock(&BUF);
        if g.pause_ver == ver && g.pause_order.as_ref() == Some(&order) { g.pause_pos = next_pos; }
    }
}

fn convert_typed_to(b: &[Rec], target: i32, expected_ver: Option<u32>) -> bool {
    let Some(h) = find_hkl(target) else { return false };
    if !switch_to_and_wait(target, h) { return false; }
    sleep(20);
    if let Some(v) = expected_ver { if lock(&BUF).ver != v { return false; } }
    let mut l = vec![];
    append_recs(&mut l, b);
    retype(b.len(), &l);
    true
}

fn append_recs(l: &mut Vec<windows::Win32::UI::Input::KeyboardAndMouse::INPUT>, b: &[Rec]) {
    for r in b {
        if r.shift { l.push(key_in(0, 0x2A, false, true, false)); }
        l.push(key_in(0, r.scan, false, true, false));
        l.push(key_in(0, r.scan, true, true, false));
        if r.shift { l.push(key_in(0, 0x2A, true, true, false)); }
    }
}

// ---------- Виділений текст ----------
fn caret_len(s: &str) -> usize {
    let u: Vec<u16> = s.encode_utf16().collect();
    let mut n = 0;
    for i in 0..u.len() {
        if u[i] == 0x0D && i + 1 < u.len() && u[i + 1] == 0x0A { continue; }
        if (0xDC00..=0xDFFF).contains(&u[i]) { continue; }
        n += 1;
    }
    n
}
fn select_left(count: usize) {
    if count == 0 { return; }
    let mut l = Vec::with_capacity(count * 2 + 2);
    l.push(key_in(0xA0, 0x2A, false, false, false)); // LShift down
    for _ in 0..count { l.push(key_in(0x25, 0x4B, false, false, true)); l.push(key_in(0x25, 0x4B, true, false, true)); }
    l.push(key_in(0xA0, 0x2A, true, false, false)); // LShift up
    send(&l);
}

fn convert_selection(c: &Config, cur: i32) {
    let fg = fg_wnd().0 as isize;
    // стан беремо з-під замка, щоб хук клавіатури не чекав на паузах нижче
    let taken = lock(&LAST_SEL).take();
    if let Some(mut ss) = taken {
        if ss.hwnd == fg && ss.order.len() >= 2 && ss.last_len > 0 && ss.last_len <= 300 {
            let next = (ss.pos + 1) % ss.order.len();
            let target = ss.order[next];
            let res = if next == 0 { ss.orig.clone() } else { convert_text(&ss.orig, ss.orig_lang, target) };
            let old = clip::capture();
            if !clip::set_text_nohist(&res) { clip::restore(old); return; }
            select_left(ss.last_len);
            sleep(30);
            combo(0x11, 0x56); // Ctrl+V
            sleep(200);
            clip::restore(old);
            switch_to(target);
            ss.pos = next;
            ss.last_len = caret_len(&res);
            *lock(&LAST_SEL) = Some(ss);
            return;
        }
    }
    let app = fg_process();
    if cfg::is_terminal(&app) { log(&format!("  selection convert skipped: terminal {}", app)); return; } // Ctrl+C тут перервав би процес
    let prev = clip::capture();
    const MARK: &str = "\u{1}keyla-plus-mark";
    if !clip::set_text_nohist(MARK) { clip::restore(prev); return; }
    combo(0x11, 0x43); // Ctrl+C
    let mut got: Option<String> = None;
    for _ in 0..25 {
        sleep(20);
        if let Some(t) = clip::get_text() { if t != MARK { got = Some(t); break; } }
    }
    let Some(got) = got.filter(|g| !g.is_empty()) else { clip::restore(prev); return };
    let src = detect_lang(c, &got, cur);
    let order = build_pause_order(c, src);
    if order.len() < 2 { clip::restore(prev); return; }
    let dst = order[1];
    let conv = convert_text(&got, src, dst);
    if !clip::set_text_nohist(&conv) { clip::restore(prev); return; }
    combo(0x11, 0x56); // Ctrl+V
    sleep(200);
    clip::restore(prev);
    switch_to(dst);
    let clen = caret_len(&conv);
    if clen > 0 && clen <= 300 {
        *lock(&LAST_SEL) = Some(SelState { orig: got, orig_lang: src, order, pos: 1, last_len: clen, hwnd: fg });
    }
}

fn detect_lang(c: &Config, text: &str, cur: i32) -> i32 {
    let mut best = cur;
    let mut best_score = -1i32;
    let mut order = c.cycle.clone();
    if let Some(p) = order.iter().position(|&x| x == cur) { order.remove(p); order.insert(0, cur); }
    for lang in order {
        let Some(h) = find_hkl(lang) else { continue };
        let score = text.chars().filter(|ch| ch.is_alphabetic() && (*ch as u32) < 0x10000 && unsafe { VkKeyScanExW(*ch as u16, h) } != -1).count() as i32;
        if score > best_score { best_score = score; best = lang; }
    }
    best
}

fn convert_text(text: &str, src: i32, dst: i32) -> String {
    let (Some(hs), Some(hd)) = (find_hkl(src), find_hkl(dst)) else { return text.to_string() };
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if (ch as u32) >= 0x10000 { out.push(ch); continue; }
        let r = unsafe { VkKeyScanExW(ch as u16, hs) };
        if r == -1 { out.push(ch); continue; }
        let vk = (r & 0xFF) as u32;
        let st = (r >> 8) & 0xFF;
        if st != 0 && st != 1 { out.push(ch); continue; }
        unsafe {
            let scan = MapVirtualKeyExW(vk, MAPVK_VK_TO_VSC, Some(hs));
            let mut dvk = if scan != 0 { MapVirtualKeyExW(scan, MAPVK_VSC_TO_VK_EX, Some(hd)) } else { vk };
            if dvk == 0 { dvk = vk; }
            let mut ks = [0u8; 256];
            if st == 1 { ks[0x10] = 0x80; }
            let mut o = [0u16; 8];
            let n = ToUnicodeEx(dvk, scan, &ks, &mut o, 4, Some(hd));
            if n == 1 { out.push(char::from_u32(o[0] as u32).unwrap_or(ch)); } else { out.push(ch); }
        }
    }
    out
}

fn buf_to_text(b: &[Rec], count: usize, lang: i32) -> String {
    let Some(h) = find_hkl(lang) else { return String::new() };
    let caps_on = key_state(0x14) & 1 != 0;
    let mut s = String::new();
    for r in &b[..count.min(b.len())] {
        unsafe {
            let vk = MapVirtualKeyExW(r.scan as u32, MAPVK_VSC_TO_VK_EX, Some(h));
            let mut ks = [0u8; 256];
            if r.shift { ks[0x10] = 0x80; }
            if caps_on { ks[0x14] = 0x01; }
            let mut o = [0u16; 8];
            if ToUnicodeEx(vk, r.scan as u32, &ks, &mut o, 4, Some(h)) == 1 { s.push(char::from_u32(o[0] as u32).unwrap_or('?')); } else { s.push('?'); }
        }
    }
    s
}

// ---------- Автовиправлення (словники перевірки правопису Windows) ----------
fn spell_tag(lang: i32) -> Option<&'static str> {
    match lang { 0x409 => Some("en-US"), 0x419 => Some("ru-RU"), 0x422 => Some("uk-UA"), _ => None }
}

/// (слово правильне або перевірити не можемо, є літери)
fn word_ok(f: &ISpellCheckerFactory, w: &str, lang: i32) -> (bool, bool) {
    let w = cfg::trim_word(w);
    let has = w.chars().any(|c| c.is_alphabetic());
    let Some(tag) = spell_tag(lang) else { return (true, has) };
    if !has { return (true, has); }
    unsafe {
        if !f.IsSupported(&HSTRING::from(tag)).map(|b| b.as_bool()).unwrap_or(false) { return (true, has); }
        let Ok(sc) = f.CreateSpellChecker(&HSTRING::from(tag)) else { return (true, has) };
        let Ok(err) = sc.Check(&HSTRING::from(w)) else { return (true, has) };
        // Next дає помилку (S_FALSE) коли помилок у слові немає
        let mut e: Option<ISpellingError> = None;
        (err.Next(&mut e).0 != 0, has)
    }
}

/// Відстань редагування (вставка/видалення/заміна/перестановка сусідніх).
pub fn dist(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (n, m) = (a.len(), b.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for i in 0..=n { d[i][0] = i; }
    for j in 0..=m { d[0][j] = j; }
    for i in 1..=n {
        for j in 1..=m {
            let c = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + c);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] { d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1); }
        }
    }
    d[n][m]
}

fn typo_check(c: &Config, f: &ISpellCheckerFactory, b: &[Rec], ver: u32, cur: i32, src: &str) {
    if src.chars().any(|ch| !ch.is_alphabetic()) { return; }
    if src.chars().count() < 4 || src.chars().next().map_or(false, |ch| ch.is_uppercase()) || (c.main_no_typo && cur == c.main_lang) { return; }
    let Some(tag) = spell_tag(cur) else { return };
    let mut best: Option<String> = None;
    let mut bd = 99usize;
    let lim = if src.chars().count() >= 7 { 2 } else { 1 };
    unsafe {
        if !f.IsSupported(&HSTRING::from(tag)).map(|b| b.as_bool()).unwrap_or(false) { return; }
        let Ok(sc) = f.CreateSpellChecker(&HSTRING::from(tag)) else { return };
        let Ok(e) = sc.Suggest(&HSTRING::from(src)) else { return };
        let low = src.to_lowercase();
        for _ in 0..8 {
            let mut a = [PWSTR::null()];
            let mut got = 0u32;
            if e.Next(&mut a, Some(&mut got)).0 != 0 || got == 0 { break; }
            let s = a[0].to_string().unwrap_or_default();
            CoTaskMemFree(Some(a[0].0 as *const _));
            if s.contains(' ') || s.contains('-') { continue; }
            let d = dist(&low, &s.to_lowercase());
            if d < bd { bd = d; best = Some(s); }
        }
    }
    let Some(best) = best.filter(|_| bd <= lim) else { log("  typo: no close suggestion"); return };
    let _g = lock(&CONVERT);
    if lock(&BUF).ver != ver { return; }
    log(&format!("  TYPO -> [{}]", best));
    *lock(&LAST_AUTO) = Some(AutoFix { src_lang: cur, word: src.to_string(), orig: Some(b.to_vec()), new_len: best.chars().count() + 1 });
    let mut l = vec![];
    for ch in best.encode_utf16().chain([0x20u16]) { l.push(uni_in(ch, false)); l.push(uni_in(ch, true)); }
    retype(b.len(), &l);
}

fn auto_check(b: Vec<Rec>, ver: u32) {
    sleep(40);
    let c = cfg();
    let n = b.len().saturating_sub(1); // без пробілу в кінці
    if n < 3 { return; }
    if lock(&BUF).ver != ver { return; }
    let cur = cur_lang();
    let src = buf_to_text(&b, n, cur);
    log(&format!("word len={} lang={:03X} text=[{}]", n, cur, src));
    if !c.cycle.contains(&cur) { log("  skip: language not in cycle"); return; }
    if c.skip_secure {
        let app = fg_process();
        if c.no_auto_apps.contains(&app) { log(&format!("  skip: app {}", app)); return; }
        if password_focused() { log("  skip: password field"); return; }
    }
    if src.chars().any(|ch| ch.is_numeric()) { return; }
    if cfg::is_exception(&src, cur) { log("  skip: exception"); return; }
    com_init();
    let Ok(f) = (unsafe { CoCreateInstance::<_, ISpellCheckerFactory>(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER) }) else { return };
    if word_ok(&f, &src, cur).0 { log("  skip: word ok in current language"); return; }
    let no_switch = c.auto && c.no_switch(&fg_process());
    if no_switch { log("  no auto switch in this app"); }
    for lang in c.prio() {
        if lang == cur || !c.auto || no_switch { continue; }
        if find_hkl(lang).is_none() { continue; }
        let t = buf_to_text(&b, n, lang);
        let (ok, hl) = word_ok(&f, &t, lang);
        if ok && hl {
            let _g = lock(&CONVERT);
            if lock(&BUF).ver != ver { return; } // користувач уже друкує далі
            log(&format!("  FIX -> {:03X} [{}]", lang, t));
            if convert_typed_to(&b, lang, Some(ver)) {
                *lock(&LAST_AUTO) = Some(AutoFix { src_lang: cur, word: src, orig: None, new_len: 0 });
            }
            return;
        }
    }
    if c.typo { typo_check(&c, &f, &b, ver, cur, &src); }
}

// ---------- Пароль: у полі пароля вмикати головну мову ----------
pub fn pwd_loop() {
    let mut was = false;
    let mut last_fg = HWND::default();
    bump_pwd_check();
    loop {
        sleep(300);
        let _ = catch_unwind(std::panic::AssertUnwindSafe(|| {
            let c = cfg();
            if PAUSED.load(Relaxed) || !c.pwd_switch { was = false; return; }
            let fg = fg_wnd();
            if fg != last_fg { last_fg = fg; was = false; bump_pwd_check(); }
            if (PWD_UNTIL.load(Relaxed).wrapping_sub(tick()) as i32) <= 0 { return; }
            if c.no_switch(&fg_process()) { was = false; return; }
            let now = password_focused();
            if now && !was && c.cycle.contains(&c.main_lang) && cur_lang() != c.main_lang { switch_to(c.main_lang); }
            was = now;
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distances() {
        assert_eq!(dist("слово", "слово"), 0);
        assert_eq!(dist("слво", "слово"), 1);
        assert_eq!(dist("торт", "тоцт"), 1);
        assert_eq!(dist("teh", "the"), 1); // перестановка
    }
    #[test]
    fn spell_com() {
        com_init();
        let f = unsafe { CoCreateInstance::<_, ISpellCheckerFactory>(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER) }.expect("factory");
        // англійська є завжди
        assert_eq!(word_ok(&f, "hello", 0x409), (true, true));
        assert_eq!(word_ok(&f, "helo", 0x409), (false, true));
        assert_eq!(word_ok(&f, "123", 0x409), (true, false));
        // слово, набране не в тій розкладці, хибне; а в потрібній - правильне
        println!("uk привіт={:?} ghbdsn={:?} руддщ(ru)={:?} hello(ru)={:?}", word_ok(&f, "привіт", 0x422), word_ok(&f, "ghbdsn", 0x409), word_ok(&f, "руддщ", 0x419), word_ok(&f, "привет", 0x419));
        assert!(word_ok(&f, "привіт", 0x422).0);
        assert!(!word_ok(&f, "ghbdsn", 0x409).0);
        // підказки для опечатки
        unsafe {
            let sc = f.CreateSpellChecker(&HSTRING::from("en-US")).unwrap();
            let e = sc.Suggest(&HSTRING::from("helo")).unwrap();
            let mut got_any = vec![];
            for _ in 0..8 {
                let mut a = [PWSTR::null()];
                let mut n = 0u32;
                if e.Next(&mut a, Some(&mut n)).0 != 0 || n == 0 { break; }
                got_any.push(a[0].to_string().unwrap());
                CoTaskMemFree(Some(a[0].0 as *const _));
            }
            println!("suggest helo: {:?}", got_any);
            assert!(got_any.iter().any(|s| s == "hello"));
        }
    }
    fn ws_mb() -> (f64, f64) {
        use windows::Win32::System::ProcessStatus::*;
        use windows::Win32::System::Threading::GetCurrentProcess;
        let mut c = PROCESS_MEMORY_COUNTERS::default();
        unsafe { let _ = K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32); }
        (c.WorkingSetSize as f64 / 1048576.0, c.PagefileUsage as f64 / 1048576.0)
    }
    /// cargo test --release bench -- --ignored --nocapture
    #[test]
    #[ignore]
    fn bench() {
        use std::time::Instant;
        let c = Config::default();
        let mut h = HookSt::default();
        let n = 200_000u32;
        let t = Instant::now();
        for i in 0..n { handle_in(&c, &mut h, 0x41 + (i % 26), 0x1E, i, true); handle_in(&c, &mut h, 0x41 + (i % 26), 0x1E, i, false); }
        let per = t.elapsed().as_nanos() as f64 / (n as f64 * 2.0);
        println!("hook: {:.0} ns per key event (letters, buffer path)", per);
        println!("mem start: ws={:.1} MB private={:.1} MB", ws_mb().0, ws_mb().1);
        com_init();
        let t = Instant::now();
        let f = unsafe { CoCreateInstance::<_, ISpellCheckerFactory>(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER) }.unwrap();
        println!("spell: factory cold create {:?}", t.elapsed());
        let t = Instant::now(); let _ = word_ok(&f, "hello", 0x409); println!("spell: first word_ok en {:?}", t.elapsed());
        let t = Instant::now(); let _ = word_ok(&f, "привіт", 0x422); println!("spell: first word_ok uk {:?}", t.elapsed());
        let t = Instant::now(); let _ = word_ok(&f, "привет", 0x419); println!("spell: first word_ok ru {:?}", t.elapsed());
        let t = Instant::now();
        for _ in 0..200 { let _ = word_ok(&f, "hello", 0x409); }
        println!("spell: warm word_ok en {:?} each", t.elapsed() / 200);
        let t = Instant::now();
        for _ in 0..200 { let f2 = unsafe { CoCreateInstance::<_, ISpellCheckerFactory>(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER) }.unwrap(); let _ = word_ok(&f2, "ghbdsn", 0x409); }
        println!("spell: new factory + word_ok each (what auto_check does) {:?}", t.elapsed() / 200);
        println!("mem after spell: ws={:.1} MB private={:.1} MB", ws_mb().0, ws_mb().1);
        let t = Instant::now(); let _ = password_focused(); println!("uia: first password_focused {:?}", t.elapsed());
        let t = Instant::now();
        for _ in 0..50 { let _ = password_focused(); }
        println!("uia: warm password_focused {:?} each", t.elapsed() / 50);
        println!("mem after uia: ws={:.1} MB private={:.1} MB", ws_mb().0, ws_mb().1);
        trim_memory();
        println!("mem after trim: ws={:.1} MB private={:.1} MB", ws_mb().0, ws_mb().1);
        let t = Instant::now(); for _ in 0..2000 { let _ = find_hkl(0x409); } println!("find_hkl: {:?} each", t.elapsed() / 2000);
        let t = Instant::now(); for _ in 0..2000 { let _ = cur_lang(); } println!("cur_lang: {:?} each", t.elapsed() / 2000);
        let t = Instant::now(); for _ in 0..2000 { let _ = fg_process(); } println!("fg_process: {:?} each", t.elapsed() / 2000);
        let t = Instant::now(); for _ in 0..20000 { let _ = dist("превелике", "превеликий"); } println!("dist: {:?} each", t.elapsed() / 20000);
    }
    #[test]
    fn uia_no_crash() { let _ = password_focused(); }
    #[test]
    fn caret() {
        assert_eq!(caret_len("a\r\nb"), 3);
        assert_eq!(caret_len("a😀"), 2);
    }

    // ---- буфер набраних клавіш (глобальний, тому тести йдуть по черзі) ----
    static SERIAL: Mutex<()> = Mutex::new(());
    fn fresh() -> (Config, HookSt) {
        lock(&BUF).reset();
        *lock(&LAST_AUTO) = None;
        (Config::default(), HookSt::default())
    }
    fn press(c: &Config, h: &mut HookSt, vk: u32, scan: u32) {
        handle_in(c, h, vk, scan, 0, true);
        handle_in(c, h, vk, scan, 0, false);
    }
    fn recs() -> Vec<u16> { lock(&BUF).recs.iter().map(|r| r.scan).collect() }
    #[test]
    fn buffer_letters_backspace_space() {
        let _g = lock(&SERIAL);
        let (c, mut h) = fresh();
        press(&c, &mut h, 0x41, 0x1E);
        press(&c, &mut h, 0x42, 0x30);
        assert_eq!(recs(), vec![0x1E, 0x30]);
        press(&c, &mut h, 0x08, 0x0E);
        assert_eq!(recs(), vec![0x1E]);
        press(&c, &mut h, 0x20, 0x39); // auto/typo вимкнені - потік перевірки не стартує
        assert_eq!(recs(), vec![0x1E, 0x39]);
        press(&c, &mut h, 0x43, 0x2E); // нове слово після пробілу починає буфер заново
        assert_eq!(recs(), vec![0x2E]);
    }
    #[test]
    fn buffer_reset_by_navigation_and_limit() {
        let _g = lock(&SERIAL);
        let (c, mut h) = fresh();
        press(&c, &mut h, 0x41, 0x1E);
        press(&c, &mut h, 0x25, 0x4B); // стрілка вліво
        assert!(recs().is_empty());
        for _ in 0..85 { press(&c, &mut h, 0x41, 0x1E); }
        assert_eq!(recs().len(), 80);
    }
    #[test]
    fn buffer_ignores_space_in_empty_buffer() {
        let _g = lock(&SERIAL);
        let (c, mut h) = fresh();
        press(&c, &mut h, 0x20, 0x39);
        assert!(recs().is_empty());
    }
    #[test]
    fn caps_lang_key_is_swallowed_never_toggles() {
        // CapsLock, призначений на мову, ніколи не доходить до системи (switch_to без target_wnd нічого не робить)
        let _g = lock(&SERIAL);
        let (c, mut h) = fresh();
        assert_eq!(c.caps_lang, 0x409);
        assert!(handle_in(&c, &mut h, 0x14, 0x3A, 0, true));
        assert!(handle_in(&c, &mut h, 0x14, 0x3A, 0, false)); // і відпускання теж
    }
    // ---- акорди ----
    fn chord_cfg(keys: [&str; 3], cycle: &str) -> Config {
        let mut c = Config::default();
        c.lang_key = keys.map(|s| s.to_string());
        c.cycle_key = cycle.to_string();
        c.recompute();
        c
    }
    fn fired() -> Vec<cfg::Act> { FIRED.with(|f| std::mem::take(&mut *f.borrow_mut())) }
    #[test]
    fn chord_with_key_is_swallowed_and_fires_once() {
        let _g = lock(&SERIAL);
        let (_, mut h) = fresh();
        let c = chord_cfg(["Ctrl+Space", "", ""], "");
        handle_in(&c, &mut h, 0xA2, 0x1D, 0, true);
        assert!(handle_in(&c, &mut h, 0x20, 0x39, 5, true));
        assert!(handle_in(&c, &mut h, 0x20, 0x39, 6, true)); // автоповтор: поглинається, але не стріляє знову
        assert!(handle_in(&c, &mut h, 0x20, 0x39, 7, false));
        assert!(!handle_in(&c, &mut h, 0xA2, 0x1D, 8, false));
        assert_eq!(fired(), vec![cfg::Act::Lang(0x409)]);
        assert!(recs().is_empty()); // пробіл не потрапив у буфер слів
    }
    #[test]
    fn chord_needs_exact_modifiers() {
        let _g = lock(&SERIAL);
        let (_, mut h) = fresh();
        let c = chord_cfg(["Ctrl+Space", "", ""], "");
        handle_in(&c, &mut h, 0xA2, 0x1D, 0, true);
        handle_in(&c, &mut h, 0xA0, 0x2A, 1, true); // Ctrl+Shift+Space - не наш акорд
        assert!(!handle_in(&c, &mut h, 0x20, 0x39, 2, true));
        assert!(fired().is_empty());
        // а Space без модифікаторів - звичайний пробіл
        let (_, mut h2) = fresh();
        assert!(!handle_in(&c, &mut h2, 0x20, 0x39, 0, true));
        assert!(fired().is_empty());
    }
    #[test]
    fn modifier_only_chord_cycle() {
        let _g = lock(&SERIAL);
        let (_, mut h) = fresh();
        let c = chord_cfg(["", "", ""], "Ctrl+Shift");
        handle_in(&c, &mut h, 0xA2, 0x1D, 0, true);
        handle_in(&c, &mut h, 0xA0, 0x2A, 10, true);
        handle_in(&c, &mut h, 0xA0, 0x2A, 20, false);
        assert!(fired().is_empty()); // ще тримається Ctrl
        handle_in(&c, &mut h, 0xA2, 0x1D, 30, false);
        assert_eq!(fired(), vec![cfg::Act::Cycle]);
        // у зворотному порядку теж
        handle_in(&c, &mut h, 0xA0, 0x2A, 100, true);
        handle_in(&c, &mut h, 0xA2, 0x1D, 110, true);
        handle_in(&c, &mut h, 0xA0, 0x2A, 120, false);
        handle_in(&c, &mut h, 0xA2, 0x1D, 130, false);
        assert_eq!(fired(), vec![cfg::Act::Cycle]);
    }
    #[test]
    fn modifier_only_chord_cancelled_by_key_or_slow() {
        let _g = lock(&SERIAL);
        let (_, mut h) = fresh();
        let c = chord_cfg(["", "", ""], "Ctrl+Shift");
        // між модифікаторами натиснули літеру (Ctrl+Shift+A)
        handle_in(&c, &mut h, 0xA2, 0x1D, 0, true);
        handle_in(&c, &mut h, 0xA0, 0x2A, 1, true);
        handle_in(&c, &mut h, 0x41, 0x1E, 2, true);
        handle_in(&c, &mut h, 0x41, 0x1E, 3, false);
        handle_in(&c, &mut h, 0xA0, 0x2A, 4, false);
        handle_in(&c, &mut h, 0xA2, 0x1D, 5, false);
        assert!(fired().is_empty());
        // надто довго (> TapMs)
        handle_in(&c, &mut h, 0xA2, 0x1D, 1000, true);
        handle_in(&c, &mut h, 0xA0, 0x2A, 1001, true);
        handle_in(&c, &mut h, 0xA0, 0x2A, 3000, false);
        handle_in(&c, &mut h, 0xA2, 0x1D, 3001, false);
        assert!(fired().is_empty());
        // Ctrl+Shift+Alt - не наш акорд
        handle_in(&c, &mut h, 0xA2, 0x1D, 5000, true);
        handle_in(&c, &mut h, 0xA0, 0x2A, 5001, true);
        handle_in(&c, &mut h, 0xA4, 0x38, 5002, true);
        for (v, t) in [(0xA4, 5003), (0xA0, 5004), (0xA2, 5005)] { handle_in(&c, &mut h, v, 0, t, false); }
        assert!(fired().is_empty());
    }
    #[test]
    fn single_ctrl_tap_unaffected_by_ctrl_shift_chord() {
        // Ctrl і Shift, натиснуті разом, не вважаються одиночним тапом жодної з них
        let _g = lock(&SERIAL);
        let (_, mut h) = fresh();
        let c = chord_cfg(["", "", ""], "Ctrl+Shift");
        handle_in(&c, &mut h, 0xA2, 0x1D, 0, true);
        assert_eq!(h.tap_vk, 0xA2);
        handle_in(&c, &mut h, 0xA0, 0x2A, 1, true);
        assert_eq!(h.tap_vk, 0);
    }
    #[test]
    fn dist_edge_cases() {
        assert_eq!(dist("", "abc"), 3);
        assert_eq!(dist("abc", ""), 3);
        assert_eq!(dist("ab", "ba"), 1);
        assert_eq!(dist("привіт", "привет"), 1);
    }
    #[test]
    fn caret_len_counts_crlf_once() {
        assert_eq!(caret_len(""), 0);
        assert_eq!(caret_len("\r\n\r\n"), 2);
        assert_eq!(caret_len("😀😀"), 2);
    }
    #[test]
    fn convert_text_roundtrip_en_ua() {
        // потрібні встановлені розкладки EN і UA; інакше тест нічого не перевіряє
        if find_hkl(0x409).is_none() || find_hkl(0x422).is_none() { return; }
        assert_eq!(convert_text("ghbdsn", 0x409, 0x422), "привіт");
        assert_eq!(convert_text("Ghbdsn", 0x409, 0x422), "Привіт");
        assert_eq!(convert_text("привіт", 0x422, 0x409), "ghbdsn");
        assert_eq!(convert_text("123 😀", 0x409, 0x422), "123 😀");
    }
}
