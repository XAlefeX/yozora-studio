//! Janela nativa (host) do vídeo, filha da janela principal e POR CIMA da WebView.
//! Os controles HTML aparecem porque recortamos a região do host (`SetWindowRgn`).
//! Regras (ver docs/ESTADO.md): `WS_CLIPSIBLINGS` no host e na `WRY_WEBVIEW`,
//! mpv com `d3d11-flip=no`, e toda chamada na thread dona da janela principal.

use super::layout::{HoleRect, Rect, holes_in_host_space};
use serde::Serialize;
use serde_json::{Value, json};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BLACK_BRUSH, ClientToScreen, CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, FillRect,
    GetRegionData, GetStockObject, GetWindowRgn, HBRUSH, HDC, RGN_DIFF, RGNDATAHEADER, SetWindowRgn,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, CreateWindowExW, GetCursorPos, HTCLIENT, SetCursor, SetTimer,
    WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER, DefWindowProcW, DestroyWindow, GW_CHILD, GW_HWNDNEXT, GWL_STYLE,
    GetClassNameW, GetClientRect, GetWindow, GetWindowLongPtrW, HWND_TOP, IDC_ARROW, LoadCursorW, RegisterClassExW,
    SW_HIDE, SW_SHOWNA, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_ERASEBKGND, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN,
    WS_CLIPSIBLINGS, WS_EX_NOPARENTNOTIFY, WindowFromPoint,
};

const CLASS_NAME: &str = "YozoraPlayerHost";
/// Cursor some sobre o vídeo depois deste tempo parado.
const CURSOR_IDLE_MS: u64 = 2_500;

/// Entrada do usuário sobre o vídeo (o mpv embutido não recebe mouse; o host sim).
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum HostInput {
    Move,
    Click,
    DoubleClick,
    /// Posição na área do vídeo (pixels físicos), onde o menu abre.
    RightClick { x: i32, y: i32 },
    Wheel { delta: i32 },
    Key { key: String },
}

type InputHandler = Box<dyn Fn(HostInput) + Send + Sync>;
static INPUT_HANDLER: Mutex<Option<InputHandler>> = Mutex::new(None);
static LAST_MOVE_MS: AtomicU64 = AtomicU64::new(0);
static LAST_MOVE_EMIT_MS: AtomicU64 = AtomicU64::new(0);
static CURSOR_HIDDEN: AtomicBool = AtomicBool::new(false);

/// Quem recebe a entrada do vídeo (o player emite como evento Tauri).
pub fn set_input_handler(handler: Option<InputHandler>) {
    if let Ok(mut g) = INPUT_HANDLER.lock() {
        *g = handler;
    }
}

fn dispatch(input: HostInput) {
    if let Ok(g) = INPUT_HANDLER.lock()
        && let Some(h) = g.as_ref()
    {
        h(input);
    }
}

fn now_ms() -> u64 {
    static BASE: OnceLock<Instant> = OnceLock::new();
    BASE.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn key_name(vk: u32) -> Option<String> {
    Some(match vk {
        0x20 => " ".into(),
        0x25 => "ArrowLeft".into(),
        0x26 => "ArrowUp".into(),
        0x27 => "ArrowRight".into(),
        0x28 => "ArrowDown".into(),
        0x1B => "Escape".into(),
        0x0D => "Enter".into(),
        0x7A => "F11".into(),
        0x30..=0x39 => char::from_u32(vk)?.to_string(),
        0x41..=0x5A => char::from_u32(vk + 32)?.to_string(),
        _ => return None,
    })
}

/// `GET_X_LPARAM`/`GET_Y_LPARAM`: coordenadas com sinal (monitores à esquerda/acima).
fn client_point(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam & 0xFFFF) as u16 as i16 as i32;
    let y = ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32;
    (x, y)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe extern "system" fn host_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: chamado pelo Windows com parâmetros válidos para este HWND.
    unsafe {
        match msg {
            WM_ERASEBKGND => {
                // fundo preto: evita o flash branco antes do primeiro quadro do mpv
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                FillRect(wparam as HDC, &rc, GetStockObject(BLACK_BRUSH) as HBRUSH);
                return 1;
            }
            WM_MOUSEMOVE => {
                let now = now_ms();
                LAST_MOVE_MS.store(now, Ordering::Relaxed);
                if CURSOR_HIDDEN.swap(false, Ordering::Relaxed) {
                    SetCursor(LoadCursorW(null_mut(), IDC_ARROW));
                }
                if now.saturating_sub(LAST_MOVE_EMIT_MS.load(Ordering::Relaxed)) >= 60 {
                    LAST_MOVE_EMIT_MS.store(now, Ordering::Relaxed);
                    dispatch(HostInput::Move);
                }
                return 0;
            }
            WM_LBUTTONUP => {
                dispatch(HostInput::Click);
                return 0;
            }
            WM_LBUTTONDBLCLK => {
                dispatch(HostInput::DoubleClick);
                return 0;
            }
            WM_RBUTTONUP => {
                let (x, y) = client_point(lparam);
                dispatch(HostInput::RightClick { x, y });
                return 0;
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam >> 16) & 0xFFFF) as u16 as i16 as i32;
                dispatch(HostInput::Wheel { delta });
                return 0;
            }
            WM_KEYDOWN => {
                if let Some(key) = key_name(wparam as u32) {
                    dispatch(HostInput::Key { key });
                }
                return 0;
            }
            WM_SETCURSOR => {
                let idle = now_ms().saturating_sub(LAST_MOVE_MS.load(Ordering::Relaxed)) > CURSOR_IDLE_MS;
                if (lparam & 0xFFFF) as u32 == HTCLIENT && idle {
                    SetCursor(null_mut());
                    CURSOR_HIDDEN.store(true, Ordering::Relaxed);
                    return 1;
                }
            }
            WM_TIMER => {
                let idle = now_ms().saturating_sub(LAST_MOVE_MS.load(Ordering::Relaxed)) > CURSOR_IDLE_MS;
                if idle && !CURSOR_HIDDEN.load(Ordering::Relaxed) {
                    let mut pt = POINT { x: 0, y: 0 };
                    if GetCursorPos(&mut pt) != 0 && WindowFromPoint(pt) == hwnd {
                        SetCursor(null_mut());
                        CURSOR_HIDDEN.store(true, Ordering::Relaxed);
                    }
                }
                return 0;
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

fn register_class() -> Result<(), String> {
    static REGISTERED: OnceLock<Result<(), String>> = OnceLock::new();
    REGISTERED
        .get_or_init(|| {
            let name = wide(CLASS_NAME);
            // SAFETY: estrutura preenchida por completo; o nome vive até o fim da chamada
            // (RegisterClassExW copia a string).
            unsafe {
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
                    lpfnWndProc: Some(host_wndproc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: GetModuleHandleW(null()),
                    hIcon: null_mut(),
                    hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                    hbrBackground: GetStockObject(BLACK_BRUSH) as HBRUSH,
                    lpszMenuName: null(),
                    lpszClassName: name.as_ptr(),
                    hIconSm: null_mut(),
                };
                if RegisterClassExW(&wc) == 0 {
                    return Err(format!("RegisterClassExW falhou ({})", GetLastError()));
                }
            }
            Ok(())
        })
        .clone()
}

/// Liga `WS_CLIPSIBLINGS` em todos os filhos diretos da janela principal (host e
/// `WRY_WEBVIEW`). Sem isso dois irmãos sobrepostos pintam um por cima do outro.
fn ensure_clip_siblings(parent: HWND) {
    // SAFETY: percorre só HWNDs devolvidos pelo próprio Windows.
    unsafe {
        let mut child = GetWindow(parent, GW_CHILD);
        while !child.is_null() {
            let style = GetWindowLongPtrW(child, GWL_STYLE);
            if style & (WS_CLIPSIBLINGS as isize) == 0 {
                SetWindowLongPtrW(child, GWL_STYLE, style | WS_CLIPSIBLINGS as isize);
                SetWindowPos(
                    child,
                    null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
            child = GetWindow(child, GW_HWNDNEXT);
        }
    }
}

/// Handles crus da janela host e da janela principal. Copiável para poder ser
/// levado para dentro de `run_on_main_thread`.
#[derive(Debug, Clone, Copy)]
pub struct HostWindow {
    hwnd: isize,
    // Só o diagnóstico `probe` (spike de debug) usa.
    #[cfg_attr(not(debug_assertions), allow(dead_code))]
    parent: isize,
}

impl HostWindow {
    /// Cria o host (oculto). Rodar na thread dona da janela principal.
    pub fn create(parent: isize) -> Result<HostWindow, String> {
        register_class()?;
        let class = wide(CLASS_NAME);
        // SAFETY: classe registrada; `parent` é o HWND da janela principal.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOPARENTNOTIFY,
                class.as_ptr(),
                null(),
                WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
                0,
                0,
                1,
                1,
                parent as HWND,
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            )
        };
        if hwnd.is_null() {
            // SAFETY: leitura do último erro da thread.
            return Err(format!("CreateWindowExW falhou ({})", unsafe { GetLastError() }));
        }
        ensure_clip_siblings(parent as HWND);
        LAST_MOVE_MS.store(now_ms(), Ordering::Relaxed);
        // SAFETY: HWND recém-criado; o timer do cursor morre junto com a janela.
        unsafe { SetTimer(hwnd, 1, 500, None) };
        Ok(HostWindow { hwnd: hwnd as isize, parent })
    }

    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    /// Posiciona o host sobre o retângulo do vídeo e recorta os controles.
    pub fn set_layout(&self, video: Rect, holes: &[HoleRect]) {
        let hwnd = self.hwnd as HWND;
        let (w, h) = (video.w.max(1), video.h.max(1));
        // SAFETY: HWND do host vivo; regiões GDI criadas e liberadas aqui, exceto a
        // final, que passa a pertencer ao sistema quando SetWindowRgn tem sucesso.
        unsafe {
            SetWindowPos(hwnd, HWND_TOP, video.x, video.y, w, h, SWP_NOACTIVATE | SWP_NOOWNERZORDER);
            let rgn = CreateRectRgn(0, 0, w, h);
            for hole in holes_in_host_space(video, holes) {
                let cut = if hole.radius > 0 {
                    CreateRoundRectRgn(hole.x, hole.y, hole.x + hole.w + 1, hole.y + hole.h + 1, hole.radius * 2, hole.radius * 2)
                } else {
                    CreateRectRgn(hole.x, hole.y, hole.x + hole.w, hole.y + hole.h)
                };
                CombineRgn(rgn, rgn, cut, RGN_DIFF);
                DeleteObject(cut);
            }
            if SetWindowRgn(hwnd, rgn, 1) == 0 {
                DeleteObject(rgn);
            }
        }
    }

    pub fn show(&self, visible: bool) {
        let hwnd = self.hwnd as HWND;
        // SAFETY: HWND do host vivo.
        unsafe {
            ShowWindow(hwnd, if visible { SW_SHOWNA } else { SW_HIDE });
            if visible {
                SetWindowPos(hwnd, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
    }

    pub fn destroy(&self) {
        // SAFETY: HWND do host; destruir uma janela já destruída só falha.
        unsafe { DestroyWindow(self.hwnd as HWND) };
    }

    /// Diagnóstico: retângulos da região do host e a classe da janela que o
    /// Windows realmente vê em cada ponto (coordenadas da área cliente).
    #[cfg_attr(not(debug_assertions), allow(dead_code))]
    pub fn probe(&self, client_points: &[(i32, i32)]) -> Value {
        let hwnd = self.hwnd as HWND;
        // SAFETY: HWNDs vivos; buffers dimensionados pelo próprio GetRegionData.
        unsafe {
            let rgn = CreateRectRgn(0, 0, 0, 0);
            let mut rects = Vec::new();
            if GetWindowRgn(hwnd, rgn) != 0 {
                let size = GetRegionData(rgn, 0, null_mut());
                let mut buf = vec![0u8; size as usize];
                if size > 0 && GetRegionData(rgn, size, buf.as_mut_ptr().cast()) == size {
                    let header = &*(buf.as_ptr() as *const RGNDATAHEADER);
                    let first = buf.as_ptr().add(header.dwSize as usize) as *const RECT;
                    for i in 0..header.nCount as usize {
                        let r = &*first.add(i);
                        rects.push(json!([r.left, r.top, r.right, r.bottom]));
                    }
                }
            }
            DeleteObject(rgn);
            let hits: Vec<Value> = client_points
                .iter()
                .map(|&(x, y)| {
                    let mut pt = POINT { x, y };
                    ClientToScreen(self.parent as HWND, &mut pt);
                    let target = WindowFromPoint(pt);
                    let mut name = [0u16; 128];
                    let n = GetClassNameW(target, name.as_mut_ptr(), name.len() as i32);
                    json!({ "client": [x, y], "class": String::from_utf16_lossy(&name[..n.max(0) as usize]) })
                })
                .collect();
            json!({ "regionRects": rects, "hits": hits })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_point_reads_signed_client_coordinates() {
        let lp = |x: i16, y: i16| ((y as u16 as u32) << 16 | x as u16 as u32) as LPARAM;
        assert_eq!(client_point(lp(120, 45)), (120, 45));
        assert_eq!(client_point(lp(-5, 300)), (-5, 300), "monitor à esquerda dá x negativo");
        assert_eq!(client_point(lp(1919, -2)), (1919, -2));
    }

    #[test]
    fn right_click_reports_where_the_menu_opens() {
        let v = serde_json::to_value(HostInput::RightClick { x: 640, y: 360 }).unwrap();
        assert_eq!(v, json!({ "kind": "rightClick", "x": 640, "y": 360 }));
    }
}
