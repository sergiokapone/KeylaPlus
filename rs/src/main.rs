// KeylaPlus - портативний перемикач розкладки + виправлення тексту, набраного не в тій розкладці.
// Rust, чистий Win32. Налаштування: KeylaPlus.ini поруч з exe. Збірка: build.cmd.
#![windows_subsystem = "windows"]

mod cfg;
mod clip;
mod engine;
mod sys;
mod tray;
mod update;
mod ui;

use std::sync::atomic::Ordering::Relaxed;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::*;

static mut MSG_TASKBAR: u32 = 0;

unsafe extern "system" fn wnd_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_TIMER => {
            match w.0 {
                tray::TIMER_UPDATE => tray::update(),
                tray::TIMER_CLICK => { let _ = KillTimer(Some(h), tray::TIMER_CLICK); tray::switch_last_app_next(); }
                _ => {}
            }
            return LRESULT(0);
        }
        update::WM_UPDATE_DONE => { tray::RESTART.store(true, Relaxed); PostQuitMessage(0); return LRESULT(0); }
        tray::WM_TRAY => { tray::on_callback(h, l); return LRESULT(0); }
        _ => {}
    }
    if m != 0 && m == MSG_TASKBAR { tray::readd(); return LRESULT(0); }
    DefWindowProcW(h, m, w, l)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let test = args.iter().any(|a| a == "--test");
    let open = args.iter().find_map(|a| a.strip_prefix("--open=")).map(|s| s.to_string());
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_default();
    cfg::init_dir(exe_dir);
    engine::TEST_MODE.store(test, Relaxed);
    engine::SIM_MODE.store(args.iter().any(|a| a == "--sim"), Relaxed);

    unsafe {
        let name = if test { w!("KeylaPlus_single_instance_test") } else { w!("KeylaPlus_single_instance") };
        let mx = CreateMutexW(None, false, name);
        if windows::Win32::Foundation::GetLastError() == ERROR_ALREADY_EXISTS { return; }

        update::cleanup();
        cfg::load_cfg();
        cfg::load_exceptions();

        let hi = HINSTANCE(GetModuleHandleW(None).unwrap_or_default().0);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hi,
            lpszClassName: w!("KeylaPlusMain"),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), w!("KeylaPlusMain"), w!("KeylaPlus"), WS_POPUP, 0, 0, 0, 0, None, None, Some(hi), None).unwrap_or_default();
        MSG_TASKBAR = RegisterWindowMessageW(w!("TaskbarCreated"));
        clip::set_owner(hwnd);

        if !test {
            engine::start_hooks();
            let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(engine::pwd_loop);
        }
        tray::init(hwnd);
        engine::after_load();
        tray::refresh();
        SetTimer(Some(hwnd), tray::TIMER_UPDATE, 150, None);
        sys::trim_memory();
        if let Some(o) = open { let _ = PostMessageW(Some(hwnd), WM_APP + 2, WPARAM(match o.as_str() { "settings" => 5, "apps" => 6, "exceptions" => 11, _ => 0 }), LPARAM(0)); }

        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            if m.message == WM_APP + 2 && m.hwnd == hwnd { tray::run_cmd(m.wParam.0 as i32); continue; }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }

        let _ = KillTimer(Some(hwnd), tray::TIMER_UPDATE);
        engine::stop_hooks();
        tray::remove();
        let _ = DestroyWindow(hwnd);
        if let Ok(h) = mx { let _ = CloseHandle(h); }
        if tray::RESTART.load(Relaxed) {
            if let Ok(exe) = std::env::current_exe() { let _ = std::process::Command::new(exe).spawn(); }
        }
    }
    let _ = PCWSTR::null();
}
