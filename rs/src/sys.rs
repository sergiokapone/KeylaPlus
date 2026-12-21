// Обгортки над WinAPI: розкладки, вікна, SendInput, процеси, UI Automation, журнал.
use crate::cfg::{self, lock};
use std::cell::Cell;
use std::mem::size_of;
use std::sync::Mutex;
use windows::core::PWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_INPUTLANGCHANGEREQUEST: u32 = 0x0050;
/// Маркер у dwExtraInfo для клавіш, які надсилаємо самі (щоб хук у режимі --sim їх ігнорував).
pub const MAGIC: usize = 0x4B50_4C31;

pub fn null(h: HWND) -> bool { h.0.is_null() }
/// Скинути з working set сторінки, які зараз не потрібні (у диспетчері завдань - кілька МБ замість десятка).
pub fn trim_memory() { unsafe { let _ = windows::Win32::System::ProcessStatus::EmptyWorkingSet(GetCurrentProcess()); } }
pub fn tick() -> u32 { unsafe { GetTickCount() } }
pub fn sleep(ms: u64) { std::thread::sleep(std::time::Duration::from_millis(ms)); }

// ---------- Розкладки ----------
pub fn focus_wnd() -> HWND {
    unsafe {
        let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        if GetGUIThreadInfo(0, &mut g).is_ok() && !null(g.hwndFocus) { g.hwndFocus } else { HWND::default() }
    }
}
pub fn fg_wnd() -> HWND { unsafe { GetForegroundWindow() } }
/// Запит зміни мови, надісланий самому діалогу (#32770), ігнорується - треба слати елементу з фокусом.
pub fn target_wnd() -> HWND { let f = focus_wnd(); if !null(f) { f } else { fg_wnd() } }

pub fn find_hkl(lang: i32) -> Option<HKL> {
    unsafe {
        let n = GetKeyboardLayoutList(None);
        if n <= 0 { return None; }
        let mut v = vec![HKL::default(); n as usize];
        let n2 = GetKeyboardLayoutList(Some(&mut v));
        v.truncate(n2.max(0) as usize);
        v.into_iter().find(|h| (h.0 as usize & 0xFFFF) as i32 == lang)
    }
}
pub fn hkl_lang(h: HKL) -> i32 { (h.0 as usize & 0xFFFF) as i32 }

pub fn lang_of_wnd(w: HWND, fallback: HWND) -> i32 {
    unsafe {
        let mut hkl = HKL::default();
        if !null(w) { let th = GetWindowThreadProcessId(w, None); if th != 0 { hkl = GetKeyboardLayout(th); } }
        if hkl.0.is_null() && !null(fallback) && fallback != w {
            let th = GetWindowThreadProcessId(fallback, None);
            if th != 0 { hkl = GetKeyboardLayout(th); }
        }
        hkl_lang(hkl)
    }
}
pub fn cur_lang() -> i32 { lang_of_wnd(target_wnd(), fg_wnd()) }

pub fn post_lang(w: HWND, h: HKL) {
    unsafe { let _ = PostMessageW(Some(w), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(h.0 as isize)); }
}

pub fn switch_to(lang: i32) {
    let Some(h) = find_hkl(lang) else { return };
    let w = target_wnd();
    if null(w) { return; }
    post_lang(w, h);
    let fg = fg_wnd();
    if !null(fg) && fg != w {
        // запасний варіант: якщо елемент з фокусом не відреагував - надіслати вікну
        let fgv = fg.0 as isize;
        let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || {
            sleep(150);
            if cur_lang() != lang { if let Some(h) = find_hkl(lang) { post_lang(HWND(fgv as *mut _), h); } }
        });
    }
}
pub fn switch_to_and_wait(lang: i32, h: HKL) -> bool {
    let fg = fg_wnd();
    let focus = focus_wnd();
    let primary = target_wnd();
    if null(primary) { return false; }
    let alt = if primary == fg { focus } else { fg };
    post_lang(primary, h);
    for i in 0..20 {
        if cur_lang() == lang { return true; }
        if i == 5 && !null(alt) && alt != primary { post_lang(alt, h); }
        sleep(15);
    }
    cur_lang() == lang
}

// ---------- Надсилання клавіш ----------
pub fn key_in(vk: u16, scan: u16, up: bool, use_scan: bool, ext: bool) -> INPUT {
    let flags = (if up { 2 } else { 0 }) | (if use_scan { 8 } else { 0 }) | (if ext { 1 } else { 0 });
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(if use_scan { 0 } else { vk }), wScan: scan, dwFlags: KEYBD_EVENT_FLAGS(flags), time: 0, dwExtraInfo: MAGIC },
        },
    }
}
pub fn uni_in(c: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: c, dwFlags: KEYBD_EVENT_FLAGS(4 | if up { 2 } else { 0 }), time: 0, dwExtraInfo: MAGIC } },
    }
}
pub fn send(v: &[INPUT]) {
    if v.is_empty() { return; }
    unsafe { SendInput(v, size_of::<INPUT>() as i32); }
}
pub fn tap(vk: u16) { send(&[key_in(vk, 0, false, false, false), key_in(vk, 0, true, false, false)]); }
pub fn combo(m: u16, vk: u16) {
    send(&[key_in(m, 0, false, false, false), key_in(vk, 0, false, false, false), key_in(vk, 0, true, false, false), key_in(m, 0, true, false, false)]);
}
pub fn backspaces(l: &mut Vec<INPUT>, n: usize) {
    for _ in 0..n { l.push(key_in(0x08, 0, false, false, false)); l.push(key_in(0x08, 0, true, false, false)); }
}

/// Стерти n символів і лише потім надіслати решту. Пауза обов'язкова: деякі редактори (Lite XL) гублять
/// першу літеру, якщо вона приходить менш ніж за ~20 мс після останнього Backspace.
pub fn retype(n_backspaces: usize, rest: &[INPUT]) {
    let mut bs = vec![];
    backspaces(&mut bs, n_backspaces);
    send(&bs);
    if !rest.is_empty() { sleep(30); send(rest); }
}

pub fn key_state(vk: i32) -> i16 { unsafe { GetKeyState(vk) } }
pub fn async_down(vk: u32) -> bool { unsafe { GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 } }

// ---------- Процеси ----------
pub fn my_pid() -> u32 { unsafe { GetCurrentProcessId() } }
pub fn pid_of(w: HWND) -> u32 { let mut p = 0u32; unsafe { GetWindowThreadProcessId(w, Some(&mut p)); } p }

pub fn proc_path(pid: u32) -> String {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(h);
        if ok { String::from_utf16_lossy(&buf[..n as usize]) } else { String::new() }
    }
}
pub fn proc_name_by_wnd(w: HWND) -> String {
    if null(w) { return String::new(); }
    let pid = pid_of(w);
    if pid == 0 { return String::new(); }
    let p = proc_path(pid);
    if p.is_empty() { String::new() } else { cfg::app_name(&p) }
}
/// Ім'я процесу активного вікна без .exe (для UWP ApplicationFrameHost бере процес вікна у фокусі).
pub fn fg_process() -> String {
    let a = proc_name_by_wnd(fg_wnd());
    if a == "applicationframehost" { let b = proc_name_by_wnd(focus_wnd()); if !b.is_empty() { return b; } }
    a
}

pub fn class_name(h: HWND) -> String {
    let mut b = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

// ---------- UI Automation: чи поле пароля у фокусі ----------
struct SendUia(IUIAutomation);
unsafe impl Send for SendUia {}
static UIA: Mutex<Option<SendUia>> = Mutex::new(None);
thread_local! { static COM_OK: Cell<bool> = const { Cell::new(false) }; }
pub fn com_init() {
    COM_OK.with(|c| if !c.get() { unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); } c.set(true); });
}
pub fn password_focused() -> bool {
    com_init();
    let mut g = lock(&UIA);
    if g.is_none() {
        *g = unsafe { CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.ok().map(SendUia);
    }
    match g.as_ref() {
        Some(u) => unsafe { u.0.GetFocusedElement().and_then(|e| e.CurrentIsPassword()).map(|b| b.as_bool()).unwrap_or(false) },
        None => false,
    }
}

// ---------- Журнал: створіть порожній файл KeylaPlus.debug поруч з exe ----------
static LOG_LOCK: Mutex<()> = Mutex::new(());
pub fn log(s: &str) {
    let d = cfg::dir();
    if !d.join("KeylaPlus.debug").exists() { return; }
    let _g = lock(&LOG_LOCK);
    let p = d.join("KeylaPlus.log");
    if let Ok(m) = std::fs::metadata(&p) {
        if m.len() > 512 * 1024 { let old = d.join("KeylaPlus.log.old"); let _ = std::fs::remove_file(&old); let _ = std::fs::rename(&p, &old); }
    }
    let t = unsafe { GetLocalTime() };
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = write!(f, "{:02}:{:02}:{:02} {}\r\n", t.wHour, t.wMinute, t.wSecond, s);
    }
}
