//! Instância do mpv (libmpv) com thread própria de eventos.
//! Todas as funções são seguras de chamar de qualquer thread (a API cliente do
//! mpv é thread-safe); só `mpv_wait_event` fica restrito à thread de eventos.

use super::mpv_ffi::{
    MpvApi, MpvEventClientMessage, MpvEventEndFile, MpvEventLogMessage, MpvEventProperty, MpvEventRaw,
    MpvHandle, MpvNode, cstr_to_string, event_id, format, node_to_json,
};
use serde_json::Value;
use std::ffi::{CString, c_char, c_int};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

#[derive(Debug, Clone)]
pub enum MpvEvent {
    Property { name: String, value: Value },
    #[allow(dead_code)] // mensagens de script; úteis para depuração
    ClientMessage(Vec<String>),
    EndFile { reason: i32, error: i32 },
    FileLoaded,
    PlaybackRestart,
    Shutdown,
    Log { level: String, text: String },
}

pub type EventCallback = Box<dyn Fn(MpvEvent) + Send + Sync>;

struct RawHandle(MpvHandle);
// SAFETY: a API cliente do libmpv é thread-safe para um mesmo handle.
unsafe impl Send for RawHandle {}
unsafe impl Sync for RawHandle {}

struct Shared {
    api: Arc<MpvApi>,
    handle: RawHandle,
    stop: AtomicBool,
}

pub struct MpvPlayer {
    shared: Arc<Shared>,
    events: Mutex<Option<JoinHandle<()>>>,
}

fn c(s: &str) -> Result<CString, String> {
    CString::new(s).map_err(|_| format!("texto com NUL: {s:?}"))
}

fn set_option(api: &MpvApi, handle: MpvHandle, name: &str, value: &str) -> Result<(), String> {
    let (n, v) = (c(name)?, c(value)?);
    // SAFETY: handle válido (criado por mpv_create) e strings C válidas.
    let rc = unsafe { (api.set_option_string)(handle, n.as_ptr(), v.as_ptr()) };
    if rc < 0 { Err(format!("opção {name}={value}: {}", api.error_text(rc))) } else { Ok(()) }
}

impl MpvPlayer {
    /// Cria e inicializa o mpv. Opções desconhecidas (builds antigos) são ignoradas;
    /// só `wid` é obrigatória quando informada.
    pub fn new(api: Arc<MpvApi>, wid: Option<i64>, opts: &[(&str, &str)], on_event: EventCallback) -> Result<MpvPlayer, String> {
        // SAFETY: mpv_create não tem pré-condições.
        let handle = unsafe { (api.create)() };
        if handle.is_null() {
            return Err("mpv_create falhou".into());
        }
        let fail = |msg: String| -> String {
            // SAFETY: handle criado acima e ainda não destruído.
            unsafe { (api.terminate_destroy)(handle) };
            msg
        };
        for (k, v) in opts {
            if let Err(e) = set_option(&api, handle, k, v) {
                eprintln!("[player] {e}");
            }
        }
        if let Some(w) = wid {
            set_option(&api, handle, "wid", &w.to_string()).map_err(fail)?;
        }
        // SAFETY: handle válido; opções já aplicadas.
        let rc = unsafe { (api.initialize)(handle) };
        if rc < 0 {
            return Err(fail(format!("mpv_initialize falhou: {}", api.error_text(rc))));
        }
        let level = c("warn")?;
        // SAFETY: handle inicializado; string C válida.
        unsafe { (api.request_log_messages)(handle, level.as_ptr()) };
        let shared = Arc::new(Shared { api, handle: RawHandle(handle), stop: AtomicBool::new(false) });
        let sh = shared.clone();
        let thread = std::thread::Builder::new()
            .name("yozora-mpv-events".into())
            .spawn(move || event_loop(sh, on_event))
            .map_err(|e| e.to_string())?;
        Ok(MpvPlayer { shared, events: Mutex::new(Some(thread)) })
    }

    fn with_args<T>(args: &[&str], f: impl FnOnce(*mut *const c_char) -> T) -> Result<T, String> {
        let owned: Vec<CString> = args.iter().map(|a| c(a)).collect::<Result<_, _>>()?;
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        Ok(f(ptrs.as_mut_ptr()))
    }

    fn check(&self, rc: c_int, what: &str) -> Result<(), String> {
        if rc < 0 { Err(format!("mpv {what}: {}", self.shared.api.error_text(rc))) } else { Ok(()) }
    }

    /// Comando síncrono (ex.: `["loadfile", url]`, `["seek", "10"]`).
    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        let sh = &self.shared;
        // SAFETY: handle vivo enquanto `self` existir; lista terminada em NULL.
        let rc = Self::with_args(args, |p| unsafe { (sh.api.command)(sh.handle.0, p) })?;
        self.check(rc, args.first().copied().unwrap_or(""))
    }

    /// Comando sem esperar o resultado (não bloqueia quem chama).
    pub fn command_async(&self, args: &[&str]) -> Result<(), String> {
        let sh = &self.shared;
        // SAFETY: idem `command`; o mpv copia os argumentos antes de retornar.
        let rc = Self::with_args(args, |p| unsafe { (sh.api.command_async)(sh.handle.0, 0, p) })?;
        self.check(rc, args.first().copied().unwrap_or(""))
    }

    pub fn set_property(&self, name: &str, value: &str) -> Result<(), String> {
        let (n, v) = (c(name)?, c(value)?);
        // SAFETY: handle vivo; strings C válidas.
        let rc = unsafe { (self.shared.api.set_property_string)(self.shared.handle.0, n.as_ptr(), v.as_ptr()) };
        self.check(rc, name)
    }

    /// Diagnóstico (spike/testes ao vivo de debug).
    #[cfg_attr(not(debug_assertions), allow(dead_code))]
    pub fn get_property(&self, name: &str) -> Option<String> {
        let n = c(name).ok()?;
        // SAFETY: handle vivo; a string devolvida é liberada com mpv_free.
        unsafe {
            let p = (self.shared.api.get_property_string)(self.shared.handle.0, n.as_ptr());
            let s = cstr_to_string(p);
            if !p.is_null() {
                (self.shared.api.free)(p.cast());
            }
            s
        }
    }

    /// Passa a receber `MpvEvent::Property` quando a propriedade mudar.
    pub fn observe(&self, name: &str) -> Result<(), String> {
        let n = c(name)?;
        // SAFETY: handle vivo; string C válida.
        let rc = unsafe { (self.shared.api.observe_property)(self.shared.handle.0, 0, n.as_ptr(), format::NODE) };
        self.check(rc, name)
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        // SAFETY: handle vivo; acorda a thread presa em mpv_wait_event.
        unsafe { (self.shared.api.wakeup)(self.shared.handle.0) };
        if let Some(t) = self.events.lock().ok().and_then(|mut g| g.take()) {
            let _ = t.join();
        }
        // SAFETY: a thread de eventos terminou; ninguém mais usa o handle.
        unsafe { (self.shared.api.terminate_destroy)(self.shared.handle.0) };
    }
}

fn event_loop(sh: Arc<Shared>, on_event: EventCallback) {
    while !sh.stop.load(Ordering::SeqCst) {
        // SAFETY: só esta thread chama mpv_wait_event neste handle.
        let ev = unsafe { (sh.api.wait_event)(sh.handle.0, 1.0) };
        if ev.is_null() {
            continue;
        }
        // SAFETY: o evento é válido até a próxima chamada de mpv_wait_event.
        match unsafe { convert_event(&*ev) } {
            Some(MpvEvent::Shutdown) => {
                on_event(MpvEvent::Shutdown);
                break;
            }
            Some(e) => on_event(e),
            None => {}
        }
    }
}

/// SAFETY: `e` precisa vir de mpv_wait_event e ainda estar válido.
unsafe fn convert_event(e: &MpvEventRaw) -> Option<MpvEvent> {
    unsafe {
        match e.event_id {
            event_id::NONE => None,
            event_id::SHUTDOWN => Some(MpvEvent::Shutdown),
            event_id::FILE_LOADED => Some(MpvEvent::FileLoaded),
            event_id::PLAYBACK_RESTART => Some(MpvEvent::PlaybackRestart),
            event_id::LOG_MESSAGE => {
                let m = &*(e.data as *const MpvEventLogMessage);
                Some(MpvEvent::Log {
                    level: cstr_to_string(m.level).unwrap_or_default(),
                    text: cstr_to_string(m.text).unwrap_or_default().trim_end().to_string(),
                })
            }
            event_id::END_FILE => {
                let m = &*(e.data as *const MpvEventEndFile);
                Some(MpvEvent::EndFile { reason: m.reason, error: m.error })
            }
            event_id::CLIENT_MESSAGE => {
                let m = &*(e.data as *const MpvEventClientMessage);
                let args = (0..m.num_args.max(0) as usize).filter_map(|i| cstr_to_string(*m.args.add(i))).collect();
                Some(MpvEvent::ClientMessage(args))
            }
            event_id::PROPERTY_CHANGE => {
                let p = &*(e.data as *const MpvEventProperty);
                let name = cstr_to_string(p.name)?;
                let value = match p.format {
                    format::NONE => Value::Null,
                    format::NODE => node_to_json(p.data as *const MpvNode),
                    format::FLAG => Value::Bool(*(p.data as *const c_int) != 0),
                    format::INT64 => Value::from(*(p.data as *const i64)),
                    format::DOUBLE => serde_json::Number::from_f64(*(p.data as *const f64)).map(Value::Number).unwrap_or(Value::Null),
                    format::STRING => cstr_to_string(*(p.data as *const *const c_char)).map(Value::String).unwrap_or(Value::Null),
                    _ => Value::Null,
                };
                Some(MpvEvent::Property { name, value })
            }
            _ => None,
        }
    }
}
