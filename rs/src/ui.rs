// Діалоги (Налаштування, Винятки, Програми-винятки) на нативних контролах Win32.
use crate::cfg::{self, cfg, update_cfg, KEY_NAMES, LANG_CODES, LANG_IDS, ORDER_PRESETS};
use crate::sys::*;
use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use windows::core::{w, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

// Стилі й повідомлення (власні u32, щоб не залежати від типів у крейті)
const WS_CHILD_: u32 = 0x4000_0000;
const WS_VISIBLE_: u32 = 0x1000_0000;
const WS_TABSTOP_: u32 = 0x0001_0000;
const WS_VSCROLL_: u32 = 0x0020_0000;
const WS_BORDER_: u32 = 0x0080_0000;
const WS_GROUP_: u32 = 0x0002_0000;
const BS_PUSH: u32 = 0;
const BS_DEF: u32 = 1;
const BS_CHECK: u32 = 3;
const CBS_LIST: u32 = 3;
const CBS_EDIT: u32 = 2;
const CBS_AUTOH: u32 = 0x40;
const ES_MULTI: u32 = 4;
const ES_AUTOV: u32 = 0x40;
const ES_WANTRET: u32 = 0x1000;
const ES_NUM: u32 = 0x2000;
const LBS_NOTIFY_: u32 = 1;
const LBS_SORT_: u32 = 2;
const LBS_EXT: u32 = 0x800;
const LBS_NOINT: u32 = 0x100;
const UDS_BUDDYINT: u32 = 2;
const UDS_RIGHT: u32 = 4;
const UDS_ARROW: u32 = 0x20;
const UDS_NOTH: u32 = 0x80;
const WS_EX_CLIENTEDGE_: u32 = 0x200;
const CB_ADDSTRING_: u32 = 0x143;
const CB_GETCURSEL_: u32 = 0x147;
const CB_SETCURSEL_: u32 = 0x14E;
const CB_GETLBTEXT_: u32 = 0x148;
const CB_GETLBTEXTLEN_: u32 = 0x149;
const LB_ADDSTRING_: u32 = 0x180;
const LB_DELETESTRING_: u32 = 0x182;
const LB_GETTEXT_: u32 = 0x189;
const LB_GETTEXTLEN_: u32 = 0x18A;
const LB_GETCOUNT_: u32 = 0x18B;
const LB_GETSELCOUNT_: u32 = 0x190;
const LB_GETSELITEMS_: u32 = 0x191;
const LB_FINDSTRINGEXACT_: u32 = 0x1A2;
const BM_GETCHECK_: u32 = 0xF0;
const BM_SETCHECK_: u32 = 0xF1;
const TCM_GETCURSEL_: u32 = 0x130B;
const TCM_ADJUSTRECT_: u32 = 0x1328;
const TCM_INSERTITEMW_: u32 = 0x133E;
const TCN_SELCHANGE_: u32 = (-551i32) as u32;
const UDM_SETBUDDY_: u32 = 0x469;
const UDM_SETACCEL_: u32 = 0x46B;
const UDM_SETRANGE32_: u32 = 0x46F;
const UDM_SETPOS32_: u32 = 0x471;
const TTM_SETMAXTIPWIDTH_: u32 = 0x418;
const TTM_ADDTOOLW_: u32 = 0x432;
const ID_OK: i32 = 1;
const ID_CANCEL: i32 = 2;

fn msg(h: HWND, m: u32, w: usize, l: isize) -> isize { unsafe { SendMessageW(h, m, Some(WPARAM(w)), Some(LPARAM(l))).0 } }
fn text_of(h: HWND) -> String {
    unsafe {
        let n = GetWindowTextLengthW(h);
        if n <= 0 { return String::new(); }
        let mut b = vec![0u16; n as usize + 1];
        let k = GetWindowTextW(h, &mut b);
        String::from_utf16_lossy(&b[..k.max(0) as usize])
    }
}

#[allow(dead_code)]
pub enum Ev { Cmd(i32, u32), TabChanged }
struct Slot { handler: Option<Box<dyn FnMut(Ev)>> }

unsafe extern "system" fn dlg_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let ev = match m {
        WM_COMMAND => Some(Ev::Cmd((w.0 & 0xFFFF) as i32, ((w.0 >> 16) & 0xFFFF) as u32)),
        WM_NOTIFY => {
            let nh = &*(l.0 as *const NMHDR);
            if nh.code == TCN_SELCHANGE_ { Some(Ev::TabChanged) } else { None }
        }
        WM_CLOSE => Some(Ev::Cmd(ID_CANCEL, 0)),
        _ => None,
    };
    if let Some(ev) = ev {
        let p = GetWindowLongPtrW(h, GWLP_USERDATA) as *mut Slot;
        if !p.is_null() {
            if let Some(mut f) = (*p).handler.take() { f(ev); (*p).handler = Some(f); }
        }
        if m == WM_CLOSE { return LRESULT(0); }
        if m != WM_NOTIFY { return LRESULT(0); }
    }
    DefWindowProcW(h, m, w, l)
}

fn hinst() -> HINSTANCE { unsafe { HINSTANCE(GetModuleHandleW(None).unwrap_or_default().0) } }

fn register_class() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        let hi = hinst();
        let icon = LoadIconW(Some(hi), PCWSTR(1 as *const u16)).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(dlg_proc),
            hInstance: hi,
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH((COLOR_BTNFACE.0 + 1) as isize as *mut _),
            lpszClassName: w!("KeylaPlusDlg"),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let icc = INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: INITCOMMONCONTROLSEX_ICC(0x3FFF) };
        let _ = InitCommonControlsEx(&icc);
    });
}

struct Dlg {
    hwnd: HWND,
    dpi: i32,
    font: HFONT,
    done: Rc<Cell<bool>>,
    tips: HWND,
    keep: Vec<Vec<u16>>,
    slot: *mut Slot,
}

impl Dlg {
    fn new(title: &str, cw: i32, ch: i32) -> Dlg {
        register_class();
        unsafe {
            let dpi = GetDpiForSystem() as i32;
            let s = |v: i32| v * dpi / 96;
            let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
            let ex = WS_EX_DLGMODALFRAME | WS_EX_TOPMOST | WS_EX_CONTROLPARENT;
            let mut r = RECT { left: 0, top: 0, right: s(cw), bottom: s(ch) };
            let _ = AdjustWindowRectEx(&mut r, style, false, ex);
            let (ww, wh) = (r.right - r.left, r.bottom - r.top);
            let mut wa = RECT::default();
            let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut wa as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            let x = wa.left + ((wa.right - wa.left) - ww) / 2;
            let y = wa.top + ((wa.bottom - wa.top) - wh) / 2;
            let hwnd = CreateWindowExW(ex, w!("KeylaPlusDlg"), &HSTRING::from(title), style, x, y, ww, wh, None, None, Some(hinst()), None).unwrap_or_default();
            let font = CreateFontW(-(dpi * 85 / 720), 0, 0, 0, 400, 0, 0, 0, FONT_CHARSET(1), FONT_OUTPUT_PRECISION(0), FONT_CLIP_PRECISION(0), FONT_QUALITY(5), 0, w!("Segoe UI"));
            let slot = Box::into_raw(Box::new(Slot { handler: None }));
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, slot as isize);
            let tips = CreateWindowExW(WS_EX_TOPMOST, w!("tooltips_class32"), PCWSTR::null(), WINDOW_STYLE(0x8000_0001), CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, Some(hwnd), None, Some(hinst()), None).unwrap_or_default();
            msg(tips, TTM_SETMAXTIPWIDTH_, 0, s(300) as isize);
            Dlg { hwnd, dpi, font, done: Rc::new(Cell::new(false)), tips, keep: vec![], slot }
        }
    }
    fn s(&self, v: i32) -> i32 { v * self.dpi / 96 }
    fn dp(&self, px: i32) -> i32 { px * 96 / self.dpi }

    fn ctl_raw(&self, class: &str, text: &str, style: u32, ex: u32, x: i32, y: i32, w: i32, h: i32, id: i32) -> HWND {
        unsafe {
            let hw = CreateWindowExW(
                WINDOW_EX_STYLE(ex), &HSTRING::from(class), &HSTRING::from(text), WINDOW_STYLE(style | WS_CHILD_ | WS_VISIBLE_),
                x, y, w, h, Some(self.hwnd), Some(HMENU(id as isize as *mut _)), Some(hinst()), None,
            ).unwrap_or_default();
            msg(hw, WM_SETFONT, self.font.0 as usize, 1);
            hw
        }
    }
    fn ctl(&self, class: &str, text: &str, style: u32, ex: u32, x: i32, y: i32, w: i32, h: i32, id: i32) -> HWND {
        self.ctl_raw(class, text, style, ex, self.s(x), self.s(y), self.s(w), self.s(h), id)
    }
    fn label(&self, t: &str, x: i32, y: i32, w: i32, h: i32) -> HWND { self.ctl("STATIC", t, 0, 0, x, y, w, h, -1) }
    fn button(&self, t: &str, x: i32, y: i32, w: i32, h: i32, id: i32, def: bool) -> HWND {
        self.ctl("BUTTON", t, WS_TABSTOP_ | if def { BS_DEF } else { BS_PUSH }, 0, x, y, w, h, id)
    }
    fn check(&self, t: &str, on: bool, x: i32, y: i32, w: i32, id: i32) -> HWND {
        let h = self.ctl("BUTTON", t, WS_TABSTOP_ | BS_CHECK, 0, x, y, w, 22, id);
        msg(h, BM_SETCHECK_, on as usize, 0);
        h
    }
    fn combo(&self, items: &[String], sel: Option<usize>, x: i32, y: i32, w: i32, id: i32) -> HWND {
        let h = self.ctl("COMBOBOX", "", WS_TABSTOP_ | WS_VSCROLL_ | CBS_LIST, 0, x, y, w, 200, id);
        for it in items { let t = HSTRING::from(it.as_str()); msg(h, CB_ADDSTRING_, 0, t.as_ptr() as isize); }
        msg(h, CB_SETCURSEL_, sel.unwrap_or(0), 0);
        h
    }
    fn tip(&mut self, ctl: HWND, text: &str) {
        let mut v: Vec<u16> = text.encode_utf16().collect();
        v.push(0);
        let ti = TTTOOLINFOW {
            cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
            uFlags: TOOLTIP_FLAGS(0x11), // TTF_IDISHWND | TTF_SUBCLASS
            hwnd: self.hwnd,
            uId: ctl.0 as usize,
            lpszText: PWSTR(v.as_mut_ptr()),
            ..Default::default()
        };
        msg(self.tips, TTM_ADDTOOLW_, 0, &ti as *const _ as isize);
        self.keep.push(v);
    }
    fn set_handler(&self, f: impl FnMut(Ev) + 'static) { unsafe { (*self.slot).handler = Some(Box::new(f)); } }

    /// Модальний цикл повідомлень; повертає, коли done == true.
    fn run(self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
            let mut m = MSG::default();
            while !self.done.get() {
                let r = GetMessageW(&mut m, None, 0, 0);
                if r.0 == 0 { PostQuitMessage(m.wParam.0 as i32); break; } // вихід із програми, поки відкритий діалог
                if r.0 < 0 { break; }
                if !IsDialogMessageW(self.hwnd, &m).as_bool() { let _ = TranslateMessage(&m); DispatchMessageW(&m); }
            }
            let _ = DestroyWindow(self.hwnd);
            let _ = DeleteObject(self.font.into());
            drop(Box::from_raw(self.slot));
            trim_memory();
        }
    }
}

thread_local! { static OPEN: [Cell<isize>; 3] = [Cell::new(0), Cell::new(0), Cell::new(0)]; }
/// Якщо діалог уже відкритий - показати його і повернути true.
fn already_open(i: usize) -> bool {
    OPEN.with(|o| {
        let h = HWND(o[i].get() as *mut _);
        if o[i].get() != 0 && unsafe { IsWindow(Some(h)) }.as_bool() { unsafe { let _ = SetForegroundWindow(h); } true } else { false }
    })
}
fn mark_open(i: usize, h: HWND) { OPEN.with(|o| o[i].set(h.0 as isize)); }

// ---------- Налаштування ----------
pub fn show_settings() {
    if already_open(0) { return; }
    let c = cfg();
    let mut d = Dlg::new("Налаштування KeylaPlus", 360, 444);
    mark_open(0, d.hwnd);
    let full = ["EN - англійська (США)", "RU - російська", "UA - українська"];
    let keys: Vec<String> = KEY_NAMES.iter().map(|s| s.to_string()).collect();
    let mut cb_keys = vec![];
    let mut lists: Vec<Vec<String>> = vec![];
    for i in 0..3 {
        d.label(full[i], 12, 18 + i as i32 * 30, 178, 20);
        // акорд з ini (Ctrl+Space...) показуємо в списку як є, щоб "OK" його не стер
        let mut l = keys.clone();
        if !c.lang_key[i].is_empty() && !l.contains(&c.lang_key[i]) { l.push(c.lang_key[i].clone()); }
        let sel = l.iter().position(|k| *k == c.lang_key[i]);
        cb_keys.push(d.combo(&l, sel, 196, 14 + i as i32 * 30, 150, 10 + i as i32));
        lists.push(l);
    }
    d.label("Виправити текст", 12, 108, 178, 20);
    let mut conv: Vec<String> = ["Pause", "Scroll", "F9", "F10", "F11", "F12"].iter().map(|s| s.to_string()).collect();
    if !c.convert_name.is_empty() && !conv.contains(&c.convert_name) { conv.push(c.convert_name.clone()); }
    let cb_conv = d.combo(&conv, conv.iter().position(|x| *x == c.convert_name), 196, 104, 150, 20);
    d.tip(cb_conv, "Останнє набране слово, а якщо його немає - виділений текст");
    d.label("Головна мова", 12, 138, 178, 20);
    let langs: Vec<String> = LANG_CODES.iter().map(|s| s.to_string()).collect();
    let cb_main = d.combo(&langs, cfg::lang_idx(c.main_lang), 196, 134, 150, 21);
    d.label("Порядок мов (пріоритет)", 12, 168, 178, 20);
    let presets: Vec<String> = ORDER_PRESETS.iter().map(|s| s.to_string()).collect();
    let cb_order = d.combo(&presets, ORDER_PRESETS.iter().position(|p| *p == c.order_text(", ")), 196, 164, 150, 22);
    d.tip(cb_order, "У якому порядку перевіряються мови при автовиправленні та перемикаються по Pause");
    let lt = d.label("Тривалість натискання (мс)", 12, 198, 178, 20);
    let ed = d.ctl("EDIT", &c.tap_ms.clamp(100, 3000).to_string(), WS_TABSTOP_ | ES_NUM | 0x80, WS_EX_CLIENTEDGE_, 196, 194, 150, 22, 23);
    let ud = d.ctl("msctls_updown32", "", UDS_BUDDYINT | UDS_RIGHT | UDS_ARROW | UDS_NOTH, 0, 0, 0, 0, 0, 24);
    msg(ud, UDM_SETBUDDY_, ed.0 as usize, 0);
    msg(ud, UDM_SETRANGE32_, 100, 3000);
    msg(ud, UDM_SETPOS32_, 0, c.tap_ms.clamp(100, 3000) as isize);
    let acc = UDACCEL { nSec: 0, nInc: 50 };
    msg(ud, UDM_SETACCEL_, 1, &acc as *const _ as isize);
    let _ = lt;
    d.tip(ed, "Максимальна тривалість одиночного натискання Shift/Ctrl/Alt для перемикання мови (мс)");

    let ca = d.check("Автоматично виправляти слово при пробілі", c.auto, 12, 228, 336, 30);
    d.tip(ca, "Якщо слово хибне в поточній мові, а в іншій розкладці стає правильним (словники Windows), воно перенабирається саме");
    let ct = d.check("Виправляти опечатки (найближче слово)", c.typo, 12, 252, 336, 31);
    d.tip(ct, "Слово з опечаткою при пробілі замінюється на найближче зі словника Windows. Слова з великої літери, коротші за 4 літери і винятки не чіпає. Pause відразу після заміни - скасувати й запам'ятати слово.");
    let c1 = d.check("Pause повертає в головну мову", c.main_pause, 12, 276, 336, 32);
    let c2 = d.check("Не виправляти опечатки в головній мові", c.main_no_typo, 12, 300, 336, 33);
    let c3 = d.check("Не автовиправляти в полях пароля і терміналах", c.skip_secure, 12, 324, 336, 34);
    d.tip(c3, "Поля пароля і програми зі списку «Без автовиправлення» (кнопка «Програми...»). Ручний Pause працює скрізь.");
    let c4 = d.check("Значок мови в треї - прапорці (інакше літери)", c.tray_flags, 12, 348, 336, 35);
    let c5 = d.check("У полях пароля вмикати головну мову", c.pwd_switch, 12, 372, 336, 36);
    d.button("Винятки...", 12, 406, 78, 28, 40, false);
    d.button("Програми...", 94, 406, 86, 28, 41, false);
    d.button("OK", 194, 406, 72, 28, ID_OK, true);
    d.button("Скасувати", 270, 406, 78, 28, ID_CANCEL, false);

    let (done, hwnd) = (d.done.clone(), d.hwnd);
    d.set_handler(move |ev| {
        let Ev::Cmd(id, _) = ev else { return };
        match id {
            40 => show_exceptions(),
            41 => show_apps(0),
            ID_CANCEL => done.set(true),
            ID_OK => {
                let sel = |h: HWND| msg(h, CB_GETCURSEL_, 0, 0).max(0) as usize;
                let keys: Vec<String> = (0..3).map(|i| lists[i][sel(cb_keys[i]).min(lists[i].len() - 1)].clone()).collect();
                let mut used: Vec<&str> = vec![];
                for k in &keys {
                    if !k.is_empty() && used.contains(&k.as_str()) {
                        unsafe { MessageBoxW(Some(hwnd), &HSTRING::from(format!("Клавіша {} вказана двічі.", k)), w!("KeylaPlus"), MB_OK | MB_ICONWARNING); }
                        return;
                    }
                    used.push(k);
                }
                let chk = |h: HWND| msg(h, BM_GETCHECK_, 0, 0) == 1;
                let conv_name = { let h = cb_conv; let i = sel(h); let n = msg(h, CB_GETLBTEXTLEN_, i, 0).max(0) as usize; let mut b = vec![0u16; n + 1]; msg(h, CB_GETLBTEXT_, i, b.as_mut_ptr() as isize); String::from_utf16_lossy(&b[..n]) };
                let tap_ms = text_of(ed).trim().parse::<u32>().unwrap_or(700).clamp(100, 3000);
                update_cfg(|c| {
                    for i in 0..3 { c.lang_key[i] = keys[i].clone(); }
                    if let Some(vk) = cfg::key_vk(&conv_name) { c.convert_name = conv_name.clone(); c.convert_vk = vk; }
                    c.main_lang = LANG_IDS[sel(cb_main).min(2)];
                    c.lang_order = cfg::parse_order(ORDER_PRESETS[sel(cb_order).min(ORDER_PRESETS.len() - 1)]);
                    c.tap_ms = tap_ms;
                    c.auto = chk(ca); c.typo = chk(ct); c.main_pause = chk(c1); c.main_no_typo = chk(c2);
                    c.skip_secure = chk(c3); c.tray_flags = chk(c4); c.pwd_switch = chk(c5);
                });
                cfg::load_cfg();
                crate::engine::after_load();
                crate::tray::refresh();
                done.set(true);
            }
            _ => {}
        }
    });
    d.run();
}

// ---------- Винятки ----------
fn tab_page_rect(d: &Dlg, tab: HWND) -> (i32, i32, i32, i32) {
    // видима область сторінки вкладок у dp відносно діалогу
    unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(tab, &mut r);
        let mut tl = POINT { x: r.left, y: r.top };
        let _ = ScreenToClient(d.hwnd, &mut tl);
        let mut a = RECT { left: 0, top: 0, right: r.right - r.left, bottom: r.bottom - r.top };
        msg(tab, TCM_ADJUSTRECT_, 0, &mut a as *mut _ as isize);
        (d.dp(tl.x + a.left), d.dp(tl.y + a.top), d.dp(a.right - a.left), d.dp(a.bottom - a.top))
    }
}
fn add_tab(tab: HWND, i: usize, title: &str) {
    let mut v: Vec<u16> = title.encode_utf16().collect();
    v.push(0);
    let it = TCITEMW { mask: TCITEMHEADERA_MASK(1), pszText: PWSTR(v.as_mut_ptr()), ..Default::default() };
    msg(tab, TCM_INSERTITEMW_, i, &it as *const _ as isize);
}

pub fn show_exceptions() {
    if already_open(1) { return; }
    let d = Dlg::new("Винятки автовиправлення", 300, 360);
    mark_open(1, d.hwnd);
    d.label("Слова, які не чіпати (по одному в рядку).\nМова - у якій розкладці слово набране.", 10, 8, 280, 34);
    let tab = d.ctl("SysTabControl32", "", WS_TABSTOP_ | WS_CLIPSIBLINGS_, 0, 10, 46, 280, 262, 100);
    let titles = ["Усі мови", "EN", "RU", "UA"];
    for (i, t) in titles.iter().enumerate() { add_tab(tab, i, t); }
    let (px, py, pw, ph) = tab_page_rect(&d, tab);
    let mut edits = vec![];
    for i in 0..4 {
        let words = cfg::exc_words(cfg::EXC_IDS[i]).join("\r\n");
        let e = d.ctl("EDIT", &words, WS_TABSTOP_ | WS_VSCROLL_ | ES_MULTI | ES_AUTOV | ES_WANTRET, WS_EX_CLIENTEDGE_, px + 2, py + 2, pw - 4, ph - 4, 110 + i as i32);
        if i != 0 { unsafe { let _ = ShowWindow(e, SW_HIDE); } }
        msg(e, 0xB1 /* EM_SETSEL */, 0, 0);
        edits.push(e);
    }
    d.button("OK", 130, 320, 76, 28, ID_OK, true);
    d.button("Скасувати", 212, 320, 76, 28, ID_CANCEL, false);
    let done = d.done.clone();
    d.set_handler(move |ev| match ev {
        Ev::TabChanged => {
            let cur = msg(tab, TCM_GETCURSEL_, 0, 0).max(0) as usize;
            for (i, e) in edits.iter().enumerate() { unsafe { let _ = ShowWindow(*e, if i == cur { SW_SHOW } else { SW_HIDE }); } }
        }
        Ev::Cmd(ID_CANCEL, _) => done.set(true),
        Ev::Cmd(ID_OK, _) => {
            let mut lines: Vec<String> = vec![];
            for i in 0..4 {
                lines.push(format!("[{}]", cfg::EXC_NAMES[i]));
                lines.extend(text_of(edits[i]).split('\n').map(|s| s.to_string()));
            }
            cfg::set_exc(cfg::parse_exc(&lines));
            cfg::save_exc();
            done.set(true);
        }
        _ => {}
    });
    d.run();
}

// ---------- Програми-винятки ----------
unsafe extern "system" fn enum_cb(h: HWND, l: LPARAM) -> BOOL {
    let v = &mut *(l.0 as *mut Vec<String>);
    if IsWindowVisible(h).as_bool() && GetWindowTextLengthW(h) > 0 && GetWindow(h, GW_OWNER).map_or(true, |o| o.0.is_null()) && pid_of(h) != my_pid() {
        let n = proc_name_by_wnd(h);
        if !n.is_empty() && !v.contains(&n) { v.push(n); }
    }
    TRUE
}

unsafe extern "system" fn del_subclass(h: HWND, m: u32, w: WPARAM, l: LPARAM, uid: usize, parent: usize) -> LRESULT {
    if m == WM_KEYDOWN && w.0 == 0x2E {
        let _ = PostMessageW(Some(HWND(parent as *mut _)), WM_COMMAND, WPARAM(uid), LPARAM(0));
        return LRESULT(0);
    }
    DefSubclassProc(h, m, w, l)
}

fn list_items(l: HWND) -> Vec<String> {
    let n = msg(l, LB_GETCOUNT_, 0, 0).max(0) as usize;
    (0..n).map(|i| {
        let len = msg(l, LB_GETTEXTLEN_, i, 0).max(0) as usize;
        let mut b = vec![0u16; len + 1];
        msg(l, LB_GETTEXT_, i, b.as_mut_ptr() as isize);
        String::from_utf16_lossy(&b[..len])
    }).collect()
}
fn list_has(l: HWND, s: &str) -> bool { let t = HSTRING::from(s); msg(l, LB_FINDSTRINGEXACT_, usize::MAX, t.as_ptr() as isize) >= 0 }
fn list_add(l: HWND, raw: &str) {
    let a = cfg::app_name(raw);
    if !a.is_empty() && !list_has(l, &a) { let t = HSTRING::from(a.as_str()); msg(l, LB_ADDSTRING_, 0, t.as_ptr() as isize); }
}

fn pick_files(owner: HWND) -> Vec<String> {
    unsafe {
        let mut buf = vec![0u16; 32768];
        let filter: Vec<u16> = "Програми (*.exe)\0*.exe\0\0".encode_utf16().collect();
        let mut o = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: owner,
            lpstrFilter: PCWSTR(filter.as_ptr()),
            lpstrFile: PWSTR(buf.as_mut_ptr()),
            nMaxFile: buf.len() as u32,
            Flags: OFN_ALLOWMULTISELECT | OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
            ..Default::default()
        };
        if !GetOpenFileNameW(&mut o).as_bool() { return vec![]; }
        let mut parts: Vec<String> = vec![];
        let mut i = 0;
        while i < buf.len() && buf[i] != 0 {
            let j = buf[i..].iter().position(|&c| c == 0).unwrap_or(0) + i;
            parts.push(String::from_utf16_lossy(&buf[i..j]));
            i = j + 1;
        }
        if parts.len() <= 1 { return parts; }
        let dir = parts[0].clone();
        parts[1..].iter().map(|f| format!("{}\\{}", dir.trim_end_matches('\\'), f)).collect()
    }
}

pub fn show_apps(initial: usize) {
    if already_open(2) { return; }
    let c = cfg();
    let d = Dlg::new("Програми-винятки", 340, 430);
    mark_open(2, d.hwnd);
    let mut run: Vec<String> = vec![];
    unsafe { let _ = EnumWindows(Some(enum_cb), LPARAM(&mut run as *mut _ as isize)); }
    run.sort();
    let hints = [
        "Тут мова сама не перемикається (при пробілі й у паролях).\nКлавіші мов і Pause працюють.",
        "Тут вимкнене автовиправлення й опечатки при пробілі\n(термінали, редактори коду). Ручний Pause працює.",
    ];
    let hint = d.label(hints[0], 10, 8, 320, 36);
    let tab = d.ctl("SysTabControl32", "", WS_TABSTOP_ | WS_CLIPSIBLINGS_, 0, 10, 48, 320, 320, 100);
    add_tab(tab, 0, "Без автоперемикання");
    add_tab(tab, 1, "Без автовиправлення");
    let (px, py, pw, ph) = tab_page_rect(&d, tab);
    let src = [c.no_switch_apps.clone(), c.no_auto_apps.clone()];
    struct Page { combo: HWND, add: HWND, list: HWND, file: HWND, del: HWND }
    let mut pages: Vec<Page> = vec![];
    for t in 0..2 {
        let b = 200 + t as i32 * 10;
        let combo = d.ctl("COMBOBOX", "", WS_TABSTOP_ | WS_VSCROLL_ | CBS_EDIT | CBS_AUTOH | 0x100 /* CBS_SORT is 0x100 */, 0, px + 4, py + 4, pw - 96, 200, b);
        for r in &run { let t = HSTRING::from(r.as_str()); msg(combo, CB_ADDSTRING_, 0, t.as_ptr() as isize); }
        let add = d.button("Додати", px + pw - 88, py + 3, 84, 26, b + 1, false);
        let list = d.ctl("LISTBOX", "", WS_TABSTOP_ | WS_VSCROLL_ | LBS_NOTIFY_ | LBS_SORT_ | LBS_EXT | LBS_NOINT, WS_EX_CLIENTEDGE_, px + 4, py + 36, pw - 8, ph - 36 - 40, b + 2);
        for a in &src[t] { let s = HSTRING::from(a.as_str()); msg(list, LB_ADDSTRING_, 0, s.as_ptr() as isize); }
        let file = d.button("Файл...", px + 4, py + ph - 34, 78, 28, b + 3, false);
        let del = d.button("Видалити", px + 88, py + ph - 34, 84, 28, b + 4, false);
        unsafe { let _ = SetWindowSubclass(list, Some(del_subclass), (b + 4) as usize, d.hwnd.0 as usize); }
        if t == 1 { for h in [combo, add, list, file, del] { unsafe { let _ = ShowWindow(h, SW_HIDE); } } }
        pages.push(Page { combo, add, list, file, del });
    }
    d.button("OK", 172, 392, 74, 28, ID_OK, true);
    d.button("Скасувати", 252, 392, 78, 28, ID_CANCEL, false);
    if initial < 2 && initial != 0 { msg(tab, 0x130C /* TCM_SETCURSEL */, initial, 0); }
    let (done, hwnd) = (d.done.clone(), d.hwnd);
    let cur_tab = move || msg(tab, TCM_GETCURSEL_, 0, 0).max(0) as usize;
    d.set_handler(move |ev| match ev {
        Ev::TabChanged => {
            let cur = cur_tab();
            for (i, p) in pages.iter().enumerate() {
                for h in [p.combo, p.add, p.list, p.file, p.del] { unsafe { let _ = ShowWindow(h, if i == cur { SW_SHOW } else { SW_HIDE }); } }
            }
            unsafe { let _ = SetWindowTextW(hint, &HSTRING::from(hints[cur.min(1)])); }
        }
        Ev::Cmd(ID_CANCEL, _) => done.set(true),
        Ev::Cmd(ID_OK, _) => {
            let cur = cur_tab().min(1);
            let f = unsafe { GetFocus() };
            let in_combo = unsafe { f == pages[cur].combo || GetParent(f).map_or(false, |p| p == pages[cur].combo) };
            if in_combo { // Enter у полі вводу - додати (як кнопка «Додати»)
                list_add(pages[cur].list, &text_of(pages[cur].combo));
                unsafe { let _ = SetWindowTextW(pages[cur].combo, w!("")); }
                return;
            }
            let mut sets: Vec<Vec<String>> = vec![];
            for p in &pages {
                list_add(p.list, &text_of(p.combo));
                sets.push(cfg::parse_apps(list_items(p.list).iter().map(|s| s.as_str())));
            }
            update_cfg(|c| { c.no_switch_apps = sets[0].clone(); c.no_auto_apps = sets[1].clone(); });
            done.set(true);
        }
        Ev::Cmd(id, _) => {
            let t = ((id - 200) / 10) as usize;
            if t > 1 || id < 200 { return; }
            let p = &pages[t];
            match (id - 200) % 10 {
                1 => { list_add(p.list, &text_of(p.combo)); unsafe { let _ = SetWindowTextW(p.combo, w!("")); } }
                3 => { for f in pick_files(hwnd) { list_add(p.list, &f); } }
                4 => {
                    let n = msg(p.list, LB_GETSELCOUNT_, 0, 0).max(0) as usize;
                    if n > 0 {
                        let mut idx = vec![0i32; n];
                        msg(p.list, LB_GETSELITEMS_, n, idx.as_mut_ptr() as isize);
                        for i in idx.iter().rev() { msg(p.list, LB_DELETESTRING_, *i as usize, 0); }
                    }
                }
                _ => {}
            }
        }
    });
    let _ = HashSet::<u8>::new();
    d.run();
}
const WS_CLIPSIBLINGS_: u32 = 0x0400_0000;
const _: u32 = WS_GROUP_ | WS_BORDER_;
