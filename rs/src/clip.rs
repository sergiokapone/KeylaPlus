// Буфер обміну: знімок і відновлення вмісту, вставка тексту без запису в історію буфера.
use crate::sys::sleep;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;

const CF_UNICODETEXT: u32 = 13;
static OWNER: AtomicIsize = AtomicIsize::new(0);
/// Вікно-власник буфера (EmptyClipboard з NULL-власником ламає SetClipboardData).
pub fn set_owner(h: HWND) { OWNER.store(h.0 as isize, Relaxed); }

fn open() -> bool {
    for _ in 0..30 {
        if unsafe { OpenClipboard(Some(HWND(OWNER.load(Relaxed) as *mut _))) }.is_ok() { return true; }
        sleep(10);
    }
    false
}
fn close() { unsafe { let _ = CloseClipboard(); } }

/// ok == false: знімок невдалий (буфер не відкрився або завеликий) - відновлювати нічим, буфер не чіпаємо.
pub struct Snap { items: Vec<(u32, Vec<u8>)>, ok: bool }

unsafe fn read_hglobal(h: HANDLE) -> Option<Vec<u8>> {
    let hg = HGLOBAL(h.0);
    let sz = GlobalSize(hg);
    if sz == 0 { return None; }
    let p = GlobalLock(hg);
    if p.is_null() { return None; }
    let v = std::slice::from_raw_parts(p as *const u8, sz).to_vec();
    let _ = GlobalUnlock(hg);
    Some(v)
}
unsafe fn put(fmt: u32, data: &[u8]) -> bool {
    let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1)) else { return false };
    let p = GlobalLock(h);
    if p.is_null() { let _ = GlobalFree(Some(h)); return false; }
    std::ptr::copy_nonoverlapping(data.as_ptr(), p as *mut u8, data.len());
    let _ = GlobalUnlock(h);
    if SetClipboardData(fmt, Some(HANDLE(h.0))).is_err() { let _ = GlobalFree(Some(h)); return false; }
    true
}
fn skip(f: u32) -> bool {
    matches!(f, 1 | 2 | 3 | 7 | 9 | 14 | 16) || (0x80..=0x8E).contains(&f) || (0x200..=0x3FF).contains(&f)
}

pub fn capture() -> Snap {
    let mut s = Snap { items: vec![], ok: false };
    if !open() { return s; }
    s.ok = true;
    unsafe {
        let mut fmt = 0u32;
        let mut total = 0usize;
        loop {
            fmt = EnumClipboardFormats(fmt);
            if fmt == 0 { break; }
            if skip(fmt) { continue; }
            if let Ok(h) = GetClipboardData(fmt) {
                if let Some(v) = read_hglobal(h) {
                    total += v.len();
                    if total > 64 << 20 { s.ok = false; break; }
                    s.items.push((fmt, v));
                }
            }
        }
    }
    close();
    s
}

pub fn get_text() -> Option<String> {
    if !open() { return None; }
    let r = unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT).is_ok() {
            GetClipboardData(CF_UNICODETEXT).ok().and_then(|h| read_hglobal(h)).map(|v| {
                let w: Vec<u16> = v.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&x| x != 0).collect();
                String::from_utf16_lossy(&w)
            })
        } else { None }
    };
    close();
    r
}

unsafe fn put_nohist() {
    for n in [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("CanIncludeInClipboardHistory"), w!("CanUploadToCloudClipboard")] {
        let f = RegisterClipboardFormatW(n);
        if f != 0 { put(f, &[0, 0, 0, 0]); }
    }
}

pub fn set_text_nohist(t: &str) -> bool {
    if !open() { return false; }
    let ok = unsafe {
        let _ = EmptyClipboard();
        let mut b: Vec<u8> = t.encode_utf16().chain([0u16]).flat_map(|x| x.to_le_bytes()).collect();
        b.shrink_to_fit();
        let ok = put(CF_UNICODETEXT, &b);
        put_nohist();
        ok
    };
    close();
    ok
}

pub fn restore(s: Snap) {
    if !s.ok || !open() { return; } // невдалий знімок: краще лишити буфер як є, ніж стерти
    unsafe {
        let _ = EmptyClipboard();
        if !s.items.is_empty() {
            for (f, d) in &s.items { put(*f, d); }
            put_nohist();
        }
    }
    close();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn skip_formats() {
        for f in [2, 3, 9, 14, 0x80, 0x8E, 0x200, 0x3FF] { assert!(skip(f), "{f}"); }
        for f in [13, 15, 8, 17, 0xC001] { assert!(!skip(f), "{f}"); }
    }
    #[test]
    fn failed_snapshot_is_not_restored() {
        // повертається до відкриття буфера, тож справжній буфер не чіпається
        restore(Snap { items: vec![], ok: false });
    }
}
