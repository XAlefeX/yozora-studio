//! Carregamento dinâmico do libmpv (`libmpv-2.dll`) e os tipos C mínimos da
//! API cliente (client.h). Sem a DLL o app continua funcionando: só o player avisa.

use std::ffi::{CStr, c_char, c_double, c_int, c_ulong, c_void};
use std::path::Path;

pub type MpvHandle = *mut c_void;

/// `mpv_format`
pub mod format {
    use std::ffi::c_int;
    pub const NONE: c_int = 0;
    pub const STRING: c_int = 1;
    pub const OSD_STRING: c_int = 2;
    pub const FLAG: c_int = 3;
    pub const INT64: c_int = 4;
    pub const DOUBLE: c_int = 5;
    pub const NODE: c_int = 6;
    pub const NODE_ARRAY: c_int = 7;
    pub const NODE_MAP: c_int = 8;
}

/// `mpv_event_id`
pub mod event_id {
    use std::ffi::c_int;
    pub const NONE: c_int = 0;
    pub const SHUTDOWN: c_int = 1;
    pub const LOG_MESSAGE: c_int = 2;
    pub const END_FILE: c_int = 7;
    pub const FILE_LOADED: c_int = 8;
    pub const CLIENT_MESSAGE: c_int = 16;
    pub const PLAYBACK_RESTART: c_int = 21;
    pub const PROPERTY_CHANGE: c_int = 22;
}

#[repr(C)]
pub struct MpvEventRaw {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct MpvEventProperty {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct MpvEventLogMessage {
    pub prefix: *const c_char,
    pub level: *const c_char,
    pub text: *const c_char,
    pub log_level: c_int,
}

#[repr(C)]
pub struct MpvEventEndFile {
    pub reason: c_int,
    pub error: c_int,
    pub playlist_entry_id: i64,
    pub playlist_insert_id: i64,
    pub playlist_insert_num_entries: c_int,
}

#[repr(C)]
pub struct MpvEventClientMessage {
    pub num_args: c_int,
    pub args: *const *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union MpvNodeUnion {
    pub string: *mut c_char,
    pub flag: c_int,
    pub int64: i64,
    pub double_: c_double,
    pub list: *mut MpvNodeList,
    pub ba: *mut c_void,
}

#[repr(C)]
pub struct MpvNode {
    pub u: MpvNodeUnion,
    pub format: c_int,
}

#[repr(C)]
pub struct MpvNodeList {
    pub num: c_int,
    pub values: *mut MpvNode,
    pub keys: *mut *mut c_char,
}

type FnCreate = unsafe extern "C" fn() -> MpvHandle;
type FnInitialize = unsafe extern "C" fn(MpvHandle) -> c_int;
type FnTerminateDestroy = unsafe extern "C" fn(MpvHandle);
type FnSetOptionString = unsafe extern "C" fn(MpvHandle, *const c_char, *const c_char) -> c_int;
type FnCommand = unsafe extern "C" fn(MpvHandle, *mut *const c_char) -> c_int;
type FnCommandAsync = unsafe extern "C" fn(MpvHandle, u64, *mut *const c_char) -> c_int;
type FnSetPropertyString = unsafe extern "C" fn(MpvHandle, *const c_char, *const c_char) -> c_int;
type FnGetPropertyString = unsafe extern "C" fn(MpvHandle, *const c_char) -> *mut c_char;
type FnObserveProperty = unsafe extern "C" fn(MpvHandle, u64, *const c_char, c_int) -> c_int;
type FnRequestLogMessages = unsafe extern "C" fn(MpvHandle, *const c_char) -> c_int;
type FnWaitEvent = unsafe extern "C" fn(MpvHandle, c_double) -> *mut MpvEventRaw;
type FnWakeup = unsafe extern "C" fn(MpvHandle);
type FnFree = unsafe extern "C" fn(*mut c_void);
type FnErrorString = unsafe extern "C" fn(c_int) -> *const c_char;
type FnClientApiVersion = unsafe extern "C" fn() -> c_ulong;

/// Funções do libmpv resolvidas em tempo de execução. A `Library` fica viva
/// enquanto a struct existir, então os ponteiros continuam válidos.
pub struct MpvApi {
    pub create: FnCreate,
    pub initialize: FnInitialize,
    pub terminate_destroy: FnTerminateDestroy,
    pub set_option_string: FnSetOptionString,
    pub command: FnCommand,
    pub command_async: FnCommandAsync,
    pub set_property_string: FnSetPropertyString,
    // get_property_string/free: só a leitura de diagnóstico (debug) usa.
    #[cfg_attr(not(debug_assertions), allow(dead_code))]
    pub get_property_string: FnGetPropertyString,
    pub observe_property: FnObserveProperty,
    pub request_log_messages: FnRequestLogMessages,
    pub wait_event: FnWaitEvent,
    pub wakeup: FnWakeup,
    #[cfg_attr(not(debug_assertions), allow(dead_code))]
    pub free: FnFree,
    error_string: FnErrorString,
    client_api_version: FnClientApiVersion,
    _lib: libloading::Library,
}

impl MpvApi {
    pub fn load(dll: &Path) -> Result<MpvApi, String> {
        // SAFETY: carregar a DLL roda o DllMain dela; o caminho vem só das pastas do próprio app.
        let lib = unsafe { libloading::Library::new(dll) }
            .map_err(|e| format!("Não foi possível carregar o libmpv ({}): {e}", dll.display()))?;
        macro_rules! sym {
            ($t:ty, $name:literal) => {{
                // SAFETY: o tipo declarado é a assinatura C de client.h para esse símbolo.
                let s: libloading::Symbol<$t> = unsafe { lib.get($name) }.map_err(|e| {
                    format!("libmpv sem a função {}: {e}", String::from_utf8_lossy(&$name[..$name.len() - 1]))
                })?;
                *s
            }};
        }
        let create = sym!(FnCreate, b"mpv_create\0");
        let initialize = sym!(FnInitialize, b"mpv_initialize\0");
        let terminate_destroy = sym!(FnTerminateDestroy, b"mpv_terminate_destroy\0");
        let set_option_string = sym!(FnSetOptionString, b"mpv_set_option_string\0");
        let command = sym!(FnCommand, b"mpv_command\0");
        let command_async = sym!(FnCommandAsync, b"mpv_command_async\0");
        let set_property_string = sym!(FnSetPropertyString, b"mpv_set_property_string\0");
        let get_property_string = sym!(FnGetPropertyString, b"mpv_get_property_string\0");
        let observe_property = sym!(FnObserveProperty, b"mpv_observe_property\0");
        let request_log_messages = sym!(FnRequestLogMessages, b"mpv_request_log_messages\0");
        let wait_event = sym!(FnWaitEvent, b"mpv_wait_event\0");
        let wakeup = sym!(FnWakeup, b"mpv_wakeup\0");
        let free = sym!(FnFree, b"mpv_free\0");
        let error_string = sym!(FnErrorString, b"mpv_error_string\0");
        let client_api_version = sym!(FnClientApiVersion, b"mpv_client_api_version\0");
        Ok(MpvApi {
            create,
            initialize,
            terminate_destroy,
            set_option_string,
            command,
            command_async,
            set_property_string,
            get_property_string,
            observe_property,
            request_log_messages,
            wait_event,
            wakeup,
            free,
            error_string,
            client_api_version,
            _lib: lib,
        })
    }

    pub fn error_text(&self, code: c_int) -> String {
        // SAFETY: mpv_error_string devolve uma string estática para qualquer código.
        unsafe { cstr_to_string((self.error_string)(code)) }.unwrap_or_else(|| format!("erro {code}"))
    }

    /// Versão da API cliente como "major.minor".
    pub fn api_version(&self) -> String {
        // SAFETY: função sem argumentos e sem estado.
        let v = unsafe { (self.client_api_version)() } as u64;
        format!("{}.{}", v >> 16, v & 0xffff)
    }
}

/// SAFETY: `p` precisa ser nulo ou uma string C válida terminada em NUL.
pub unsafe fn cstr_to_string(p: *const c_char) -> Option<String> {
    if p.is_null() {
        None
    } else {
        Some(unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
    }
}

/// Converte um `mpv_node` (listas, mapas, números…) em JSON.
/// SAFETY: `node` precisa ser nulo ou apontar para um mpv_node válido.
pub unsafe fn node_to_json(node: *const MpvNode) -> serde_json::Value {
    use serde_json::Value;
    if node.is_null() {
        return Value::Null;
    }
    // SAFETY: garantido pelo chamador; listas/mapas vêm com `num` itens válidos.
    unsafe {
        let n = &*node;
        match n.format {
            format::STRING | format::OSD_STRING => cstr_to_string(n.u.string).map(Value::String).unwrap_or(Value::Null),
            format::FLAG => Value::Bool(n.u.flag != 0),
            format::INT64 => Value::from(n.u.int64),
            format::DOUBLE => serde_json::Number::from_f64(n.u.double_).map(Value::Number).unwrap_or(Value::Null),
            format::NODE_ARRAY | format::NODE_MAP => {
                let list = n.u.list;
                if list.is_null() {
                    return if n.format == format::NODE_MAP { Value::Object(Default::default()) } else { Value::Array(vec![]) };
                }
                let l = &*list;
                let count = l.num.max(0) as usize;
                if n.format == format::NODE_ARRAY {
                    Value::Array((0..count).map(|i| node_to_json(l.values.add(i))).collect())
                } else {
                    let mut map = serde_json::Map::with_capacity(count);
                    for i in 0..count {
                        if let Some(k) = cstr_to_string(*l.keys.add(i)) {
                            map.insert(k, node_to_json(l.values.add(i)));
                        }
                    }
                    Value::Object(map)
                }
            }
            _ => Value::Null,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    #[test]
    fn mpv_load_missing_dll_returns_error() {
        let err = MpvApi::load(Path::new("Z:/nao/existe/libmpv-2.dll"))
            .err()
            .expect("DLL inexistente precisa virar Err, não pânico");
        assert!(err.contains("libmpv"), "mensagem deve citar o libmpv: {err}");
    }

    #[test]
    fn node_to_json_converts_nested_map() {
        let x = CString::new("x").unwrap();
        let mut arr_vals = [
            MpvNode { u: MpvNodeUnion { flag: 1 }, format: format::FLAG },
            MpvNode { u: MpvNodeUnion { string: x.as_ptr() as *mut c_char }, format: format::STRING },
        ];
        let mut arr = MpvNodeList { num: 2, values: arr_vals.as_mut_ptr(), keys: std::ptr::null_mut() };
        let (ka, kb, kc) = (CString::new("a").unwrap(), CString::new("b").unwrap(), CString::new("c").unwrap());
        let mut keys = [ka.as_ptr() as *mut c_char, kb.as_ptr() as *mut c_char, kc.as_ptr() as *mut c_char];
        let mut map_vals = [
            MpvNode { u: MpvNodeUnion { int64: 7 }, format: format::INT64 },
            MpvNode { u: MpvNodeUnion { list: &mut arr }, format: format::NODE_ARRAY },
            MpvNode { u: MpvNodeUnion { double_: 1.5 }, format: format::DOUBLE },
        ];
        let mut map = MpvNodeList { num: 3, values: map_vals.as_mut_ptr(), keys: keys.as_mut_ptr() };
        let root = MpvNode { u: MpvNodeUnion { list: &mut map }, format: format::NODE_MAP };
        let v = unsafe { node_to_json(&root) };
        assert_eq!(v, serde_json::json!({"a": 7, "b": [true, "x"], "c": 1.5}));
    }
}
