// Значок мови в треї, його меню, одиночний/подвійний клік, автозапуск.
use crate::cfg::{self, cfg, update_cfg};
use crate::sys::*;
use crate::{engine, ui};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetDoubleClickTime, GetKeyboardLayout};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_TRAY: u32 = WM_APP + 1;
pub const TIMER_UPDATE: usize = 1;
pub const TIMER_CLICK: usize = 2;
pub static RESTART: AtomicBool = AtomicBool::new(false);

struct St {
    hwnd: HWND,
    icon: HICON,
    added: bool,
    shown_lang: i32,
    shown_paused: bool,
    last_fg: HWND,
    last_wnd: HWND,
    last_proc: String,
    proc_key: (isize, isize),
    dbl: bool,
}
thread_local! {
    static T: RefCell<St> = RefCell::new(St {
        hwnd: HWND::default(), icon: HICON::default(), added: false, shown_lang: -1, shown_paused: false,
        last_fg: HWND::default(), last_wnd: HWND::default(), last_proc: String::new(), proc_key: (0, 0), dbl: false,
    });
}

fn hinst() -> HINSTANCE { unsafe { HINSTANCE(GetModuleHandleW(None).unwrap_or_default().0) } }
fn small_icon_size() -> i32 { unsafe { GetSystemMetrics(SM_CXSMICON).max(16) } }

fn nid(hwnd: HWND, icon: HICON, tip: &str) -> NOTIFYICONDATAW {
    let mut n = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: icon,
        ..Default::default()
    };
    for (i, c) in tip.encode_utf16().take(120).enumerate() { n.szTip[i] = c; }
    n
}
fn put_icon(icon: HICON, tip: &str) {
    let (hwnd, added) = T.with(|t| { let t = t.borrow(); (t.hwnd, t.added) });
    let n = nid(hwnd, icon, tip);
    unsafe {
        if Shell_NotifyIconW(if added { NIM_MODIFY } else { NIM_ADD }, &n).as_bool() { T.with(|t| t.borrow_mut().added = true); }
    }
}

pub fn init(hwnd: HWND) {
    let s = small_icon_size();
    let icon = unsafe { LoadImageW(Some(hinst()), PCWSTR(1 as *const u16), IMAGE_ICON, s, s, LR_DEFAULTCOLOR) }
        .map(|h| HICON(h.0)).unwrap_or_default();
    T.with(|t| { let mut t = t.borrow_mut(); t.hwnd = hwnd; t.icon = icon; });
    put_icon(icon, "KeylaPlus");
}
/// Провідник перезапустився - додати значок знову.
pub fn readd() {
    let (icon, lang) = T.with(|t| { let mut t = t.borrow_mut(); t.added = false; (t.icon, t.shown_lang) });
    put_icon(icon, &format!("KeylaPlus: {}", lang_name(lang)));
}
pub fn remove() {
    let (hwnd, icon) = T.with(|t| { let t = t.borrow(); (t.hwnd, t.icon) });
    let n = nid(hwnd, HICON::default(), "");
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &n);
        if !icon.0.is_null() { let _ = DestroyIcon(icon); }
    }
}

fn is_shell_tray(h: HWND) -> bool {
    matches!(class_name(h).as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "NotifyIconOverflowWindow" | "TopLevelOverflowWindow")
}
fn lang_name(l: i32) -> String {
    match l { 0x409 => "EN".into(), 0x419 => "RU".into(), 0x422 => "UA".into(), _ => format!("{:03X}", l) }
}

pub fn refresh() { T.with(|t| t.borrow_mut().shown_lang = -1); update(); }

pub fn update() {
    let fg = fg_wnd();
    let mut is_app = false;
    if !null(fg) && pid_of(fg) != my_pid() && !is_shell_tray(fg) {
        is_app = true;
        let tw = target_wnd();
        let key = (fg.0 as isize, focus_wnd().0 as isize);
        let need = T.with(|t| t.borrow().proc_key != key);
        let p = if need { fg_process() } else { String::new() };
        T.with(|t| {
            let mut t = t.borrow_mut();
            t.last_fg = fg;
            t.last_wnd = tw;
            if need { t.proc_key = key; if !p.is_empty() { t.last_proc = p; } }
        });
    }
    let (last_wnd, last_fg, has_icon) = T.with(|t| { let t = t.borrow(); (t.last_wnd, t.last_fg, !t.icon.0.is_null()) });
    let mut l = if is_app { cur_lang() } else if !null(last_wnd) { lang_of_wnd(last_wnd, last_fg) } else { cur_lang() };
    let c = cfg();
    if l == 0 {
        if has_icon && T.with(|t| t.borrow().shown_lang != -1) { return; }
        l = hkl_lang(unsafe { GetKeyboardLayout(0) });
        if l == 0 { l = c.main_lang; }
    }
    let paused = engine::PAUSED.load(Relaxed);
    let same = T.with(|t| { let t = t.borrow(); t.shown_lang == l && t.shown_paused == paused });
    if same { return; }
    T.with(|t| { let mut t = t.borrow_mut(); t.shown_lang = l; t.shown_paused = paused; });
    let name = lang_name(l);
    let s = small_icon_size();
    let icon = if paused { draw_text_icon(s, &name, (90, 90, 90), (205, 205, 205), true) }
        else if c.tray_flags && matches!(l, 0x409 | 0x419 | 0x422) { draw_flag(s, l) }
        else {
            let bg = match l { 0x409 => (40, 90, 170), 0x419 => (170, 50, 50), 0x422 => (200, 150, 0), _ => (128, 128, 128) };
            draw_text_icon(s, &name, bg, (255, 255, 255), false)
        };
    let tip = if paused { format!("KeylaPlus: призупинено ({})", name) } else { format!("KeylaPlus: {}", name) };
    put_icon(icon, &tip);
    let old = T.with(|t| std::mem::replace(&mut t.borrow_mut().icon, icon));
    if !old.0.is_null() { unsafe { let _ = DestroyIcon(old); } }
}

// ---------- Малювання значків (чистий GDI, без GDI+) ----------
unsafe fn make_hicon(s: i32, draw: impl FnOnce(HDC, &mut [u32])) -> HICON {
    let hdc = CreateCompatibleDC(None);
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: s, biHeight: -s, biPlanes: 1, biBitCount: 32, biCompression: 0, ..Default::default() },
        ..Default::default()
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let Ok(color) = CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else { let _ = DeleteDC(hdc); return HICON::default() };
    let old = SelectObject(hdc, color.into());
    let px = std::slice::from_raw_parts_mut(bits as *mut u32, (s * s) as usize);
    px.fill(0);
    draw(hdc, px);
    let _ = GdiFlush();
    let mask_bytes = vec![0u8; (((s + 15) / 16) * 2 * s) as usize];
    let mask = CreateBitmap(s, s, 1, 1, Some(mask_bytes.as_ptr() as *const _));
    let ii = ICONINFO { fIcon: TRUE, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
    let icon = CreateIconIndirect(&ii).unwrap_or_default();
    SelectObject(hdc, old);
    let _ = DeleteObject(mask.into());
    let _ = DeleteObject(color.into());
    let _ = DeleteDC(hdc);
    icon
}
fn argb(r: u32, g: u32, b: u32) -> u32 { 0xFF00_0000 | (r << 16) | (g << 8) | b }

/// Згладжена лінія (покриття пікселя за відстанню до відрізка), змішується з тим, що вже намальовано.
fn aa_line(px: &mut [u32], s: i32, a: (f32, f32), b: (f32, f32), width: f32, col: (u32, u32, u32)) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    for y in 0..s {
        for x in 0..s {
            let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
            let t = (((cx - a.0) * dx + (cy - a.1) * dy) / len2).clamp(0.0, 1.0);
            let d = ((cx - (a.0 + t * dx)).powi(2) + (cy - (a.1 + t * dy)).powi(2)).sqrt();
            let cov = (width / 2.0 + 0.5 - d).clamp(0.0, 1.0);
            if cov <= 0.0 { continue; }
            let p = &mut px[(y * s + x) as usize];
            let m = |c: u32, n: u32| ((c as f32) * (1.0 - cov) + (n as f32) * cov).round() as u32;
            *p = argb(m((*p >> 16) & 0xFF, col.0), m((*p >> 8) & 0xFF, col.1), m(*p & 0xFF, col.2));
        }
    }
}

fn draw_text_icon(s: i32, text: &str, bg: (u32, u32, u32), fg: (u32, u32, u32), crossed: bool) -> HICON {
    unsafe {
        make_hicon(s, |hdc, px| {
            px.fill(argb(bg.0, bg.1, bg.2));
            let font = CreateFontW(-(s * 10 / 16), 0, 0, 0, 700, 0, 0, 0, FONT_CHARSET(1), FONT_OUTPUT_PRECISION(0), FONT_CLIP_PRECISION(0), FONT_QUALITY(3), 0, w!("Segoe UI"));
            let of = SelectObject(hdc, font.into());
            SetBkMode(hdc, TRANSPARENT);
            SetTextColor(hdc, COLORREF(fg.0 | (fg.1 << 8) | (fg.2 << 16)));
            let mut t: Vec<u16> = text.encode_utf16().collect();
            let mut r = RECT { left: 0, top: 0, right: s, bottom: s };
            DrawTextW(hdc, &mut t, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
            SelectObject(hdc, of);
            let _ = DeleteObject(font.into());
            let _ = GdiFlush();
            for p in px.iter_mut() { *p |= 0xFF00_0000; } // GDI не пише альфу
            if crossed {
                let k = s as f32 / 16.0;
                aa_line(px, s, (1.5 * k, 14.5 * k), (14.5 * k, 1.5 * k), 1.5 * k, (220, 70, 70));
            }
        })
    }
}

fn flag16(lang: i32) -> [u32; 256] {
    let mut b = [0u32; 256];
    let (top, h) = (2usize, 12usize);
    match lang {
        0x422 => { for y in 0..h { for x in 0..16 { b[(top + y) * 16 + x] = if y < 6 { argb(0, 87, 183) } else { argb(255, 215, 0) }; } } }
        0x419 => { for y in 0..h { for x in 0..16 { b[(top + y) * 16 + x] = if y < 4 { argb(255, 255, 255) } else if y < 8 { argb(0, 57, 166) } else { argb(213, 43, 30) }; } } }
        _ => {
            for y in 0..h { for x in 0..16 { b[(top + y) * 16 + x] = if (y / 2) % 2 == 0 { argb(200, 30, 50) } else { argb(255, 255, 255) }; } }
            for y in 0..6 { for x in 0..8 { b[(top + y) * 16 + x] = argb(40, 60, 140); } }
            for (x, y) in [(2usize, 2usize), (5, 2), (3, 4)] { b[(top + y) * 16 + x] = argb(255, 255, 255); }
        }
    }
    // напівпрозора темна рамка (alpha 120 з 255)
    for y in top..top + h {
        for x in 0..16 {
            if x == 0 || x == 15 || y == top || y == top + h - 1 {
                let p = b[y * 16 + x];
                let m = |c: u32| (c * 135 + 60 * 120) / 255;
                b[y * 16 + x] = argb(m((p >> 16) & 0xFF), m((p >> 8) & 0xFF), m(p & 0xFF));
            }
        }
    }
    b
}
fn draw_flag(s: i32, lang: i32) -> HICON {
    let f = flag16(lang);
    unsafe {
        make_hicon(s, |_, px| {
            for y in 0..s { for x in 0..s { px[(y * s + x) as usize] = f[((y * 16 / s) * 16 + x * 16 / s) as usize]; } }
        })
    }
}

// ---------- Меню і кліки ----------
const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
fn run_value(exe: &str) -> String { format!("\"{}\"", exe) }
/// Запис автозапуску вказує саме на цей exe (без урахування регістру й слеша).
pub fn run_matches(val: &str, exe: &str) -> bool {
    let n = |s: &str| s.trim().trim_matches('"').replace('/', "\\").to_lowercase();
    n(val) == n(exe)
}
fn cur_exe() -> String { std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default() }
/// true лише якщо в реєстрі шлях саме до цього exe: після перенесення теки запис застарів і галочки немає.
pub fn autostart() -> bool {
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, None, KEY_READ, &mut k).is_err() { return false; }
        let mut size = 0u32;
        let mut ok = false;
        if RegQueryValueExW(k, w!("KeylaPlus"), None, None, None, Some(&mut size)).is_ok() && size >= 2 {
            let mut buf = vec![0u16; size as usize / 2 + 1];
            let mut sz = (buf.len() * 2) as u32;
            if RegQueryValueExW(k, w!("KeylaPlus"), None, None, Some(buf.as_mut_ptr() as *mut u8), Some(&mut sz)).is_ok() {
                let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                ok = run_matches(&String::from_utf16_lossy(&buf[..n]), &cur_exe());
            }
        }
        let _ = RegCloseKey(k);
        ok
    }
}
fn set_autostart(on: bool) {
    unsafe {
        let mut k = HKEY::default();
        if RegCreateKeyExW(HKEY_CURRENT_USER, RUN_KEY, None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut k, None).is_err() { return; }
        if on {
            let v: Vec<u8> = run_value(&cur_exe()).encode_utf16().chain([0u16]).flat_map(|x| x.to_le_bytes()).collect();
            let _ = RegSetValueExW(k, w!("KeylaPlus"), None, REG_SZ, Some(&v));
        } else {
            let _ = RegDeleteValueW(k, w!("KeylaPlus"));
        }
        let _ = RegCloseKey(k);
    }
}

pub fn on_callback(hwnd: HWND, lparam: LPARAM) {
    match (lparam.0 & 0xFFFF) as u32 {
        WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
        WM_LBUTTONUP => {
            let skip = T.with(|t| std::mem::replace(&mut t.borrow_mut().dbl, false));
            if !skip {
                let ms = (unsafe { GetDoubleClickTime() } / 2).clamp(180, 300);
                unsafe { SetTimer(Some(hwnd), TIMER_CLICK, ms, None); }
            }
        }
        WM_LBUTTONDBLCLK => {
            unsafe { let _ = KillTimer(Some(hwnd), TIMER_CLICK); }
            T.with(|t| t.borrow_mut().dbl = true);
            ui::show_settings();
        }
        _ => {}
    }
}

pub fn switch_last_app_next() {
    let c = cfg();
    if c.cycle.len() < 2 { return; }
    let (lw, lf) = T.with(|t| { let t = t.borrow(); (t.last_wnd, t.last_fg) });
    let w = if !null(lw) { lw } else { lf };
    if null(w) { return; }
    let cur = lang_of_wnd(w, lf);
    let next = match c.cycle.iter().position(|&x| x == cur) { Some(i) => c.cycle[(i + 1) % c.cycle.len()], None => c.cycle[0] };
    if let Some(h) = find_hkl(next) { post_lang(w, h); T.with(|t| t.borrow_mut().shown_lang = -1); }
}

fn show_menu(hwnd: HWND) {
    let c = cfg();
    let app = T.with(|t| t.borrow().last_proc.clone());
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let chk = |b: bool| if b { MF_CHECKED } else { MF_UNCHECKED };
        let add = |flags: MENU_ITEM_FLAGS, id: usize, t: &str| { let _ = AppendMenuW(m, MF_STRING | flags, id, &HSTRING::from(t)); };
        let sep = || { let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()); };
        add(chk(engine::PAUSED.load(Relaxed)), 1, "Призупинити KeylaPlus");
        add(chk(c.auto), 2, "Автовиправлення при пробілі");
        if !app.is_empty() { add(chk(c.no_switch_apps.contains(&app)), 3, &format!("Не автоперемикати в {}", app)); }
        sep();
        add(MENU_ITEM_FLAGS(0), 5, "Налаштування...");
        add(MENU_ITEM_FLAGS(0), 6, "Програми-винятки...");
        add(chk(autostart()), 4, "Автозапуск");
        sep();
        add(MENU_ITEM_FLAGS(0), 7, "Відкрити ini");
        add(MENU_ITEM_FLAGS(0), 8, "Перечитати ini");
        sep();
        add(MENU_ITEM_FLAGS(0), 12, &format!("Перевірити оновлення (v{})...", crate::update::VERSION));
        add(MENU_ITEM_FLAGS(0), 9, "Перезапустити");
        sep();
        add(MENU_ITEM_FLAGS(0), 10, "Вихід");
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(m, TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_BOTTOMALIGN, pt.x, pt.y, None, hwnd, None).0;
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(m);
        run_cmd(cmd);
    }
}

pub fn run_cmd(cmd: i32) {
    match cmd {
        1 => {
            let p = !engine::PAUSED.load(Relaxed);
            engine::PAUSED.store(p, Relaxed);
            if p { engine::reset_hook_state(); }
            refresh();
        }
        2 => update_cfg(|c| c.auto = !c.auto),
        3 => {
            let app = T.with(|t| t.borrow().last_proc.clone());
            if !app.is_empty() {
                update_cfg(|c| {
                    if let Some(p) = c.no_switch_apps.iter().position(|a| *a == app) { c.no_switch_apps.remove(p); } else { c.no_switch_apps.push(app.clone()); }
                });
            }
        }
        4 => set_autostart(!autostart()),
        5 => ui::show_settings(),
        6 => ui::show_apps(0),
        7 => unsafe {
            let p = format!("\"{}\"", cfg::ini_path().display());
            ShellExecuteW(None, w!("open"), w!("notepad.exe"), &HSTRING::from(p), PCWSTR::null(), SW_SHOWNORMAL);
        },
        8 => { cfg::load_cfg(); cfg::load_exceptions(); engine::after_load(); refresh(); }
        9 => { RESTART.store(true, Relaxed); unsafe { PostQuitMessage(0); } }
        10 => unsafe { PostQuitMessage(0); },
        12 => {
            let h = T.with(|t| t.borrow().hwnd).0 as isize;
            let _ = std::thread::Builder::new().stack_size(512 * 1024).spawn(move || crate::update::check_and_install(h));
        }
        11 => ui::show_exceptions(), // лише для --open=exceptions
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn autostart_path_match() {
        let exe = "D:\\Programs\\Utility\\KeylaPlus\\KeylaPlus.exe";
        assert!(run_matches(&run_value(exe), exe));
        assert!(run_matches("\"d:/programs/utility/keylaplus/KEYLAPLUS.exe\"", exe));
        assert!(!run_matches("\"E:\\Old\\KeylaPlus.exe\"", exe));
        assert!(!run_matches("", exe));
    }
}
