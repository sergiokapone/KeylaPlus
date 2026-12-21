// Оновлення з релізу GitHub: перевірка за кнопкою в меню (самі нічого не надсилаємо), завантаження
// KeylaPlus.exe з останнього релізу, підміна запущеного exe (його можна перейменувати, але не перезаписати) і перезапуск.
use crate::cfg;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const REPO: &str = "sergiokapone/KeylaPlus";
const ASSET: &str = "KeylaPlus.exe";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const WM_UPDATE_DONE: u32 = WM_APP + 4;

pub struct Release { pub tag: String, pub url: String }

/// "v2.0.1" -> [2,0,1]
pub fn parse_ver(s: &str) -> Vec<u32> {
    s.trim().trim_start_matches(|c| c == 'v' || c == 'V').split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).filter_map(|p| p.parse().ok()).collect()
}
pub fn is_newer(tag: &str, current: &str) -> bool {
    let (mut a, mut b) = (parse_ver(tag), parse_ver(current));
    let n = a.len().max(b.len());
    a.resize(n, 0); b.resize(n, 0);
    !a.is_empty() && a > b
}

fn json_str(s: &str, key: &str, from: usize) -> Option<(String, usize)> {
    let pat = format!("\"{}\"", key);
    let i = s[from..].find(&pat)? + from + pat.len();
    let rest = &s[i..];
    let q = rest.find('"')? + 1;
    let end = rest[q..].find('"')?;
    Some((rest[q..q + end].replace("\\/", "/"), i + q + end))
}
/// З відповіді api.github.com/.../releases/latest: тег і посилання на KeylaPlus.exe.
pub fn parse_release(json: &str) -> Option<Release> {
    let (tag, _) = json_str(json, "tag_name", 0)?;
    let mut pos = 0;
    while let Some((u, next)) = json_str(json, "browser_download_url", pos) {
        if u.ends_with(&format!("/{}", ASSET)) { return Some(Release { tag, url: u }); }
        pos = next;
    }
    None
}

fn http_get(url: &str, limit: usize) -> Result<Vec<u8>, String> {
    let rest = url.strip_prefix("https://").ok_or("лише https")?;
    let (host, path) = match rest.find('/') { Some(i) => (&rest[..i], &rest[i..]), None => (rest, "/") };
    unsafe {
        let ses = WinHttpOpen(&HSTRING::from(format!("KeylaPlus/{}", VERSION)), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        if ses.is_null() { return Err("WinHttpOpen".into()); }
        let r = (|| {
            let con = WinHttpConnect(ses, &HSTRING::from(host), 443, 0);
            if con.is_null() { return Err("з'єднання".to_string()); }
            let req = WinHttpOpenRequest(con, w!("GET"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE);
            if req.is_null() { let _ = WinHttpCloseHandle(con); return Err("запит".to_string()); }
            let out = (|| {
                let hdr: Vec<u16> = "Accept: application/vnd.github+json\r\n".encode_utf16().collect();
                WinHttpSendRequest(req, Some(&hdr), None, 0, 0, 0).map_err(|e| format!("надсилання: {e}"))?;
                WinHttpReceiveResponse(req, std::ptr::null_mut()).map_err(|e| format!("відповідь: {e}"))?;
                let mut code = 0u32;
                let mut len = 4u32;
                WinHttpQueryHeaders(req, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut code as *mut _ as *mut _), &mut len, std::ptr::null_mut()).map_err(|e| format!("код: {e}"))?;
                if code != 200 { return Err(format!("HTTP {}", code)); }
                let mut data = vec![];
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    let mut n = 0u32;
                    WinHttpReadData(req, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut n).map_err(|e| format!("читання: {e}"))?;
                    if n == 0 { break; }
                    data.extend_from_slice(&buf[..n as usize]);
                    if data.len() > limit { return Err("завелика відповідь".to_string()); }
                }
                Ok(data)
            })();
            let _ = WinHttpCloseHandle(req);
            let _ = WinHttpCloseHandle(con);
            out
        })();
        let _ = WinHttpCloseHandle(ses);
        r
    }
}

pub fn latest() -> Result<Release, String> {
    let b = http_get(&format!("https://api.github.com/repos/{}/releases/latest", REPO), 2 << 20)?;
    parse_release(&String::from_utf8_lossy(&b)).ok_or_else(|| format!("у релізі немає {}", ASSET))
}

fn say(owner: isize, text: &str, flags: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    unsafe { MessageBoxW(Some(windows::Win32::Foundation::HWND(owner as *mut _)), &HSTRING::from(text), w!("KeylaPlus"), flags | MB_TOPMOST) }
}

/// Прибрати залишок попереднього оновлення (старий exe, який не можна було видалити, поки він працював).
pub fn cleanup() {
    let d = cfg::dir();
    let _ = std::fs::remove_file(d.join("KeylaPlus.old.exe"));
    let _ = std::fs::remove_file(d.join("KeylaPlus.new.exe"));
}

/// Запускається в окремому потоці з меню. hwnd - головне вікно (отримає WM_UPDATE_DONE для перезапуску).
pub fn check_and_install(hwnd: isize) {
    let rel = match latest() {
        Ok(r) => r,
        Err(e) => { say(0, &format!("Не вдалося перевірити оновлення:\n{}", e), MB_OK | MB_ICONWARNING); return; }
    };
    if !is_newer(&rel.tag, VERSION) {
        say(0, &format!("У вас остання версія ({}).", VERSION), MB_OK | MB_ICONINFORMATION);
        return;
    }
    let q = format!("Доступна версія {} (у вас {}).\nЗавантажити й встановити? Програма перезапуститься.", rel.tag, VERSION);
    if say(0, &q, MB_YESNO | MB_ICONQUESTION).0 != 6 { return; }
    match install(&rel) {
        Ok(()) => unsafe { let _ = PostMessageW(Some(windows::Win32::Foundation::HWND(hwnd as *mut _)), WM_UPDATE_DONE, windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0)); },
        Err(e) => { say(0, &format!("Оновлення не встановлено:\n{}", e), MB_OK | MB_ICONERROR); }
    }
}

fn install(rel: &Release) -> Result<(), String> {
    let data = http_get(&rel.url, 64 << 20)?;
    if data.len() < 100_000 || &data[..2] != b"MZ" { return Err("завантажений файл не схожий на exe".into()); }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("немає теки")?;
    let (new, old) = (dir.join("KeylaPlus.new.exe"), dir.join("KeylaPlus.old.exe"));
    std::fs::write(&new, &data).map_err(|e| format!("запис у {}: {}", dir.display(), e))?;
    let _ = std::fs::remove_file(&old);
    if let Err(e) = std::fs::rename(&exe, &old) { let _ = std::fs::remove_file(&new); return Err(format!("перейменування: {}", e)); }
    if let Err(e) = std::fs::rename(&new, &exe) { let _ = std::fs::rename(&old, &exe); let _ = std::fs::remove_file(&new); return Err(format!("підміна: {}", e)); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        assert_eq!(parse_ver("v2.0.10"), vec![2, 0, 10]);
        assert!(is_newer("v2.0.1", "2.0.0") && is_newer("2.1", "2.0.9") && is_newer("v10.0.0", "9.9.9"));
        assert!(!is_newer("v2.0.0", "2.0.0") && !is_newer("1.9.9", "2.0.0") && !is_newer("garbage", "2.0.0"));
        assert!(!is_newer("2.0", "2.0.0"));
    }
    #[test]
    fn release_json() {
        let j = r#"{"tag_name":"v2.1.0","assets":[{"name":"KeylaPlus.zip","browser_download_url":"https://github.com/o/r/releases/download/v2.1.0/KeylaPlus.zip"},{"name":"KeylaPlus.exe","browser_download_url":"https:\/\/github.com/o/r/releases/download/v2.1.0/KeylaPlus.exe"}]}"#;
        let r = parse_release(j).unwrap();
        assert_eq!(r.tag, "v2.1.0");
        assert_eq!(r.url, "https://github.com/o/r/releases/download/v2.1.0/KeylaPlus.exe");
        assert!(parse_release(r#"{"tag_name":"v1","assets":[]}"#).is_none());
    }
    /// Мережевий: cargo test --release live -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live() { println!("{:?}", latest().map(|r| (r.tag, r.url))); }
}
