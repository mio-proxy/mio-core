//! Standalone lightweight JNI bridge loaded ONLY inside Android's `:vpn` process.
//!
//! Zero dependency on NSH, Skia, QuickJS, or `ndk_context`. Directly caches the
//! `JavaVM` and active `MioVpnService` `GlobalRef` so both embedded Concord
//! (`libconcord.so`) and sing-box (`libmio_singbox.so`) can invoke `VpnService.protect(fd)`.

use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JClass, JObject, JObjectArray, JString, JValue},
    sys::{jboolean, jint, jstring},
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;
use yaml_serde::{Mapping, Value as YamlValue};

const TAG: &str = "MioVpnCore";

fn android_log(prio: i32, msg: &str) {
    unsafe extern "C" {
        fn __android_log_print(prio: i32, tag: *const c_char, fmt: *const c_char, ...) -> i32;
    }
    let Ok(tag) = CString::new(TAG) else {
        return;
    };
    let safe = msg.replace('%', "%%");
    let Ok(cmsg) = CString::new(safe) else {
        return;
    };
    unsafe {
        __android_log_print(prio, tag.as_ptr(), c"%s".as_ptr(), cmsg.as_ptr());
    }
}

struct ActiveJvm {
    vm: JavaVM,
    service: GlobalRef,
}

static ACTIVE_JVM: OnceLock<Mutex<Option<ActiveJvm>>> = OnceLock::new();

fn active_jvm() -> &'static Mutex<Option<ActiveJvm>> {
    ACTIVE_JVM.get_or_init(|| Mutex::new(None))
}

fn set_active_service(env: &mut JNIEnv, service: &JObject) -> Result<(), String> {
    let vm = env.get_java_vm().map_err(|e| format!("get_java_vm: {e}"))?;
    let global = env
        .new_global_ref(service)
        .map_err(|e| format!("new_global_ref: {e}"))?;
    if let Ok(mut guard) = active_jvm().lock() {
        *guard = Some(ActiveJvm {
            vm,
            service: global,
        });
    }
    Ok(())
}

fn clear_active_service() {
    if let Ok(mut guard) = active_jvm().lock() {
        *guard = None;
    }
}

fn protect_fd_jni(fd: i32) -> bool {
    if fd < 0 {
        return false;
    }
    let (vm_ptr, service) = {
        let Ok(guard) = active_jvm().lock() else {
            return false;
        };
        let Some(active) = guard.as_ref() else {
            return false;
        };
        (active.vm.get_java_vm_pointer(), active.service.clone())
    };
    let Ok(vm) = (unsafe { JavaVM::from_raw(vm_ptr) }) else {
        return false;
    };
    let Ok(mut env) = vm.attach_current_thread_permanently() else {
        return false;
    };
    let res = env
        .call_method(service.as_obj(), "protect", "(I)Z", &[JValue::Int(fd)])
        .and_then(|v| v.z());
    match res {
        Ok(ok) => ok,
        Err(err) => {
            let _ = env.exception_clear();
            android_log(5, &format!("protect({fd}) JNI error: {err}"));
            false
        }
    }
}

unsafe fn load_sym<T: Copy>(handle: *mut c_void, name: &CStr) -> Result<T, String> {
    let ptr = unsafe { libc::dlsym(handle, name.as_ptr()) };
    if ptr.is_null() {
        return Err(format!("Missing symbol: {}", name.to_string_lossy()));
    }
    Ok(unsafe { std::mem::transmute_copy(&ptr) })
}

fn dlopen_path(path: &Path) -> Result<*mut c_void, String> {
    let cpath = CString::new(path.to_string_lossy().as_bytes())
        .map_err(|_| format!("Invalid library path: {}", path.display()))?;
    let handle = unsafe { libc::dlopen(cpath.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    if handle.is_null() {
        let err_ptr = unsafe { libc::dlerror() };
        let err = if err_ptr.is_null() {
            "unknown dlopen error".to_string()
        } else {
            unsafe { CStr::from_ptr(err_ptr) }
                .to_string_lossy()
                .into_owned()
        };
        return Err(format!("Failed loading {}: {err}", path.display()));
    }
    Ok(handle)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BackendKind {
    Concord,
    SingBox,
}

fn detect_backend(lib_dir: &str) -> Result<(BackendKind, std::path::PathBuf), String> {
    let dir = Path::new(lib_dir);
    let concord = dir.join("libconcord.so");
    if concord.is_file() {
        return Ok((BackendKind::Concord, concord));
    }
    let singbox = dir.join("libmio_singbox.so");
    if singbox.is_file() {
        return Ok((BackendKind::SingBox, singbox));
    }
    Err(format!("No embedded core library found in {lib_dir}"))
}

// ============================================================================
// Concord backend (`libconcord.so`)
// ============================================================================

mod concord {
    use super::*;

    #[repr(C)]
    struct ConcordPlatformHost {
        context: *mut c_void,
        protect: unsafe extern "C" fn(context: *mut c_void, fd: i32) -> bool,
        resolve_uid: unsafe extern "C" fn(
            context: *mut c_void,
            protocol: i32,
            source: *const c_char,
            target: *const c_char,
        ) -> i32,
        resolve_package: unsafe extern "C" fn(
            context: *mut c_void,
            uid: i32,
            buffer: *mut u8,
            capacity: usize,
        ) -> usize,
        release: Option<unsafe extern "C" fn(context: *mut c_void)>,
    }

    type ThreadHookFn = unsafe extern "C" fn(context: *mut c_void);
    type DeliverFn = unsafe extern "C" fn(context: *mut c_void, data: *const u8, len: usize) -> bool;
    type ReleaseFn = unsafe extern "C" fn(context: *mut c_void);

    type StartFn = unsafe extern "C" fn(Option<ThreadHookFn>, *mut c_void) -> c_int;
    type SetHostFn = unsafe extern "C" fn(*const ConcordPlatformHost) -> c_int;
    type OpenCallbackFn = unsafe extern "C" fn(DeliverFn, *mut c_void, Option<ReleaseFn>) -> u64;
    type SendFn = unsafe extern "C" fn(u64, *const u8, usize) -> c_int;
    type CloseFn = unsafe extern "C" fn(u64);
    type AdoptFdFn = unsafe extern "C" fn(i32) -> u64;

    struct Symbols {
        _handle: usize,
        start: StartFn,
        set_platform_host: SetHostFn,
        open_callback: OpenCallbackFn,
        send: SendFn,
        close: CloseFn,
        adopt_fd: AdoptFdFn,
    }

    struct PendingMap {
        pending: Mutex<HashMap<u64, Result<Value, String>>>,
        cond: Condvar,
    }

    struct Client {
        syms: &'static Symbols,
        session: u64,
        next_id: AtomicU64,
        responses: Arc<PendingMap>,
        version: String,
        initialized_home: Mutex<Option<String>>,
    }

    unsafe impl Send for Client {}
    unsafe impl Sync for Client {}

    impl Drop for Client {
        fn drop(&mut self) {
            unsafe { (self.syms.close)(self.session) };
        }
    }

    static SYMBOLS: OnceLock<Result<Symbols, String>> = OnceLock::new();
    static CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
    static HOST_REGISTERED: AtomicBool = AtomicBool::new(false);

    fn symbols(path: &Path) -> Result<&'static Symbols, String> {
        SYMBOLS
            .get_or_init(|| unsafe {
                let handle = dlopen_path(path)?;
                Ok(Symbols {
                    _handle: handle as usize,
                    start: load_sym(handle, c"concord_start")?,
                    set_platform_host: load_sym(handle, c"concord_set_platform_host")?,
                    open_callback: load_sym(handle, c"concord_open_callback")?,
                    send: load_sym(handle, c"concord_send")?,
                    close: load_sym(handle, c"concord_close")?,
                    adopt_fd: load_sym(handle, c"concord_adopt_fd")?,
                })
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    unsafe extern "C" fn on_deliver(context: *mut c_void, data: *const u8, len: usize) -> bool {
        if context.is_null() || data.is_null() || len == 0 {
            return true;
        }
        let map = unsafe { &*(context as *const PendingMap) };
        let bytes = unsafe { std::slice::from_raw_parts(data, len) };
        if let Ok(msg) = serde_json::from_slice::<Value>(bytes)
            && let Some(id) = msg.get("id").and_then(|v| v.as_u64())
        {
            let outcome = if let Some(err) = msg.get("error") {
                let err_msg = err
                    .get("message")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .unwrap_or_else(|| err.to_string());
                Err(err_msg)
            } else {
                Ok(msg.get("result").cloned().unwrap_or(Value::Null))
            };
            if let Ok(mut guard) = map.pending.lock() {
                guard.insert(id, outcome);
                map.cond.notify_all();
            }
        }
        true
    }

    unsafe extern "C" fn on_release(context: *mut c_void) {
        if !context.is_null() {
            unsafe { drop(Arc::from_raw(context as *const PendingMap)) };
        }
    }

    unsafe extern "C" fn host_protect(_context: *mut c_void, fd: i32) -> bool {
        protect_fd_jni(fd)
    }

    unsafe extern "C" fn host_resolve_uid(
        _context: *mut c_void,
        _protocol: i32,
        _source: *const c_char,
        _target: *const c_char,
    ) -> i32 {
        -1
    }

    unsafe extern "C" fn host_resolve_package(
        _context: *mut c_void,
        _uid: i32,
        _buffer: *mut u8,
        _capacity: usize,
    ) -> usize {
        0
    }

    impl Client {
        fn call(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            let req = json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": method,
                "params": params,
            });
            let payload = serde_json::to_vec(&req).map_err(|e| format!("JSON encode error: {e}"))?;
            let sent = unsafe { (self.syms.send)(self.session, payload.as_ptr(), payload.len()) };
            if sent == 0 {
                return Err(format!("Concord RPC session closed while sending {method}"));
            }
            let guard = self
                .responses
                .pending
                .lock()
                .map_err(|_| "Concord RPC lock poisoned".to_string())?;
            let (mut guard, wait_res) = self
                .responses
                .cond
                .wait_timeout_while(guard, timeout, |map| !map.contains_key(&id))
                .map_err(|_| "Concord RPC wait poisoned".to_string())?;
            if let Some(res) = guard.remove(&id) {
                return res;
            }
            if wait_res.timed_out() {
                Err(format!("Concord RPC timeout calling {method}"))
            } else {
                Err(format!("Concord RPC interrupted calling {method}"))
            }
        }

        fn ensure_init(&self, data_dir: &str) -> Result<(), String> {
            let mut init_guard = self
                .initialized_home
                .lock()
                .map_err(|_| "Concord init lock poisoned".to_string())?;
            if init_guard.as_deref() == Some(data_dir) {
                return Ok(());
            }
            let _ = std::fs::create_dir_all(data_dir);
            self.call(
                "core.init",
                json!({ "home": data_dir }),
                Duration::from_secs(15),
            )?;
            *init_guard = Some(data_dir.to_string());
            Ok(())
        }
    }

    fn client(path: &Path) -> Result<&'static Client, String> {
        CLIENT
            .get_or_init(|| {
                let syms = symbols(path)?;
                let started = unsafe { (syms.start)(None, std::ptr::null_mut()) };
                if started != 0 {
                    return Err("concord_start failed".to_string());
                }
                let responses = Arc::new(PendingMap {
                    pending: Mutex::new(HashMap::new()),
                    cond: Condvar::new(),
                });
                let ctx_ptr = Arc::into_raw(responses.clone()) as *mut c_void;
                let session = unsafe { (syms.open_callback)(on_deliver, ctx_ptr, Some(on_release)) };
                if session == 0 {
                    return Err("concord_open_callback returned 0".to_string());
                }
                let mut cli = Client {
                    syms,
                    session,
                    next_id: AtomicU64::new(1),
                    responses,
                    version: String::new(),
                    initialized_home: Mutex::new(None),
                };
                let hello = cli.call(
                    "core.hello",
                    json!({
                        "protocol": { "min": 1, "max": 1 },
                        "client": { "name": "miocat", "version": "0.1.0" },
                    }),
                    Duration::from_secs(10),
                )?;
                cli.version = hello
                    .get("server")
                    .and_then(|s| s.get("version"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("0.1.1")
                    .trim_start_matches('v')
                    .to_string();
                Ok(cli)
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    fn set_platform_host(path: &Path, active: bool) {
        let Ok(syms) = symbols(path) else {
            return;
        };
        if active {
            let host = ConcordPlatformHost {
                context: std::ptr::null_mut(),
                protect: host_protect,
                resolve_uid: host_resolve_uid,
                resolve_package: host_resolve_package,
                release: None,
            };
            let rc = unsafe { (syms.set_platform_host)(&host) };
            HOST_REGISTERED.store(rc == 0, Ordering::SeqCst);
        } else if HOST_REGISTERED.swap(false, Ordering::SeqCst) {
            unsafe { (syms.set_platform_host)(std::ptr::null()) };
        }
    }

    fn extract_controller(config_yaml: &str) -> (String, String) {
        let Ok(doc) = yaml_serde::from_str::<YamlValue>(config_yaml) else {
            return (String::new(), String::new());
        };
        let Some(map) = doc.as_mapping() else {
            return (String::new(), String::new());
        };
        let addr = map
            .get(YamlValue::String("external-controller".to_string()))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let secret = map
            .get(YamlValue::String("secret".to_string()))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        (addr, secret)
    }

    pub fn version(path: &Path) -> Result<String, String> {
        Ok(client(path)?.version.clone())
    }

    pub fn check_config(path: &Path, config_yaml: &str, data_dir: &str) -> Result<(), String> {
        let cli = client(path)?;
        cli.ensure_init(data_dir)?;
        let temp_name = format!("validate-concord-{}.yaml", std::process::id());
        let temp_path = Path::new(data_dir).join(&temp_name);
        let temp_path_str = temp_path.to_string_lossy().into_owned();
        std::fs::write(&temp_path, config_yaml)
            .map_err(|e| format!("Failed writing validation YAML: {e}"))?;
        let res = cli.call(
            "config.validate",
            json!({ "profile": { "path": temp_path_str } }),
            Duration::from_secs(15),
        );
        let _ = std::fs::remove_file(&temp_path);
        let val = res?;
        if let Some(issues) = val.get("issues").and_then(|v| v.as_array())
            && !issues.is_empty()
        {
            let first = issues[0]
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("Invalid Concord configuration");
            return Err(first.to_string());
        }
        Ok(())
    }

    pub fn start(
        path: &Path,
        config_yaml: &str,
        tun_fd: i32,
        data_dir: &str,
    ) -> Result<(), String> {
        let cli = client(path)?;
        let _ = std::fs::create_dir_all(data_dir);
        set_platform_host(path, true);
        cli.ensure_init(data_dir)?;

        let _ = cli.call("tun.stop", json!({}), Duration::from_secs(5));
        let _ = cli.call("engine.stop", json!({}), Duration::from_secs(5));

        let (external_controller, secret) = extract_controller(config_yaml);
        let full_cfg = Path::new(data_dir).join("runtime-config.yaml");
        let full_cfg_str = full_cfg.to_string_lossy().into_owned();
        std::fs::write(&full_cfg, config_yaml)
            .map_err(|e| format!("Failed writing runtime-config.yaml: {e}"))?;

        let mut host_obj = serde_json::Map::new();
        if !external_controller.is_empty() {
            host_obj.insert("externalController".to_string(), json!(external_controller));
        }
        if !secret.is_empty() {
            host_obj.insert("secret".to_string(), json!(secret));
        }

        cli.call(
            "config.apply",
            json!({
                "source": {
                    "whole": {
                        "path": full_cfg_str,
                        "host": Value::Object(host_obj),
                    }
                }
            }),
            Duration::from_secs(20),
        )?;

        cli.call("engine.start", json!({}), Duration::from_secs(15))?;

        let dup_fd = unsafe { libc::dup(tun_fd) };
        if dup_fd < 0 {
            let _ = cli.call("engine.stop", json!({}), Duration::from_secs(5));
            return Err("Failed duplicating Android TUN file descriptor".to_string());
        }
        let handle = unsafe { (cli.syms.adopt_fd)(dup_fd) };
        if handle == 0 {
            let _ = cli.call("engine.stop", json!({}), Duration::from_secs(5));
            return Err("concord_adopt_fd returned 0".to_string());
        }

        if let Err(err) = cli.call(
            "tun.start",
            json!({
                "source": { "kind": "inherited", "handle": handle },
                "mtu": 1500,
                "address": ["172.19.0.1/30", "fdfe:dcba:9876::1/126"],
                "dns": ["172.19.0.2"],
            }),
            Duration::from_secs(15),
        ) {
            let _ = cli.call("engine.stop", json!({}), Duration::from_secs(5));
            return Err(err);
        }

        Ok(())
    }

    pub fn stop_if_loaded() -> Result<(), String> {
        let Some(Ok(cli)) = CLIENT.get() else {
            return Ok(());
        };
        let _ = cli.call("tun.stop", json!({}), Duration::from_secs(5));
        let _ = cli.call("engine.stop", json!({}), Duration::from_secs(5));
        if HOST_REGISTERED.swap(false, Ordering::SeqCst) {
            unsafe { (cli.syms.set_platform_host)(std::ptr::null()) };
        }
        Ok(())
    }

    pub fn network_update(dns_servers: Vec<String>, interface_changed: bool) {
        let Some(Ok(cli)) = CLIENT.get() else {
            return;
        };
        let mut params = serde_json::Map::new();
        if !dns_servers.is_empty() {
            params.insert("dnsServers".to_string(), json!(dns_servers));
        }
        params.insert("interfaceChanged".to_string(), json!(interface_changed));
        let _ = cli.call("network.update", Value::Object(params), Duration::from_secs(5));
    }

    #[allow(dead_code)]
    fn _ensure_mapping_type(_: Mapping) {}
}

// ============================================================================
// sing-box backend (`libmio_singbox.so`)
// ============================================================================

mod singbox {
    use super::*;

    type ProtectFn = extern "C" fn(c_int) -> c_int;
    type VersionFn = unsafe extern "C" fn() -> *const c_char;
    type CheckConfigFn = unsafe extern "C" fn(*const c_char, *const c_char) -> *mut c_char;
    type StartFn = unsafe extern "C" fn(*const c_char, c_int, *const c_char, ProtectFn) -> *mut c_char;
    type StopFn = unsafe extern "C" fn() -> *mut c_char;
    type FreeStringFn = unsafe extern "C" fn(*mut c_char);

    struct Symbols {
        _handle: usize,
        version: VersionFn,
        check_config: CheckConfigFn,
        start: StartFn,
        stop: StopFn,
        free_string: FreeStringFn,
    }

    static SYMBOLS: OnceLock<Result<Symbols, String>> = OnceLock::new();

    fn symbols(path: &Path) -> Result<&'static Symbols, String> {
        SYMBOLS
            .get_or_init(|| unsafe {
                let handle = dlopen_path(path)?;
                Ok(Symbols {
                    _handle: handle as usize,
                    version: load_sym(handle, c"mio_singbox_version")?,
                    check_config: load_sym(handle, c"mio_singbox_check_config")?,
                    start: load_sym(handle, c"mio_singbox_start")?,
                    stop: load_sym(handle, c"mio_singbox_stop")?,
                    free_string: load_sym(handle, c"mio_singbox_free_string")?,
                })
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    unsafe fn take_err_string(syms: &Symbols, ptr: *mut c_char) -> Result<(), String> {
        if ptr.is_null() {
            return Ok(());
        }
        let msg = unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned();
        unsafe { (syms.free_string)(ptr) };
        Err(msg)
    }

    extern "C" fn protect_fd_trampoline(fd: c_int) -> c_int {
        if protect_fd_jni(fd) { 1 } else { 0 }
    }

    pub fn version(path: &Path) -> Result<String, String> {
        let syms = symbols(path)?;
        let ptr = unsafe { (syms.version)() };
        if ptr.is_null() {
            return Err("mio_singbox_version returned null".to_string());
        }
        Ok(unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned())
    }

    pub fn check_config(path: &Path, config_json: &str, data_dir: &str) -> Result<(), String> {
        let syms = symbols(path)?;
        let cfg =
            CString::new(config_json).map_err(|_| "Config JSON contains NUL byte".to_string())?;
        let dir = CString::new(data_dir).map_err(|_| "Data dir contains NUL byte".to_string())?;
        let err_ptr = unsafe { (syms.check_config)(cfg.as_ptr(), dir.as_ptr()) };
        unsafe { take_err_string(syms, err_ptr) }
    }

    pub fn start(
        path: &Path,
        config_json: &str,
        tun_fd: i32,
        data_dir: &str,
    ) -> Result<(), String> {
        if !data_dir.is_empty() {
            let _ = std::fs::create_dir_all(data_dir);
        }
        let syms = symbols(path)?;
        let cfg =
            CString::new(config_json).map_err(|_| "Config JSON contains NUL byte".to_string())?;
        let dir = CString::new(data_dir).map_err(|_| "Data dir contains NUL byte".to_string())?;
        let err_ptr =
            unsafe { (syms.start)(cfg.as_ptr(), tun_fd as c_int, dir.as_ptr(), protect_fd_trampoline) };
        unsafe { take_err_string(syms, err_ptr) }
    }

    pub fn stop_if_loaded() -> Result<(), String> {
        let Some(Ok(syms)) = SYMBOLS.get() else {
            return Ok(());
        };
        let err_ptr = unsafe { (syms.stop)() };
        unsafe { take_err_string(syms, err_ptr) }
    }
}

// ============================================================================
// JNI exports for `com.mioproxy.android.MioVpnCore`
// ============================================================================

fn read_jstring(env: &mut JNIEnv, obj: &JString) -> Result<String, String> {
    env.get_string(obj)
        .map(Into::into)
        .map_err(|e| format!("JNI get_string: {e}"))
}

fn to_jstring(env: &mut JNIEnv, value: &str) -> jstring {
    env.new_string(value)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn err_to_jstring(env: &mut JNIEnv, res: Result<(), String>) -> jstring {
    match res {
        Ok(()) => std::ptr::null_mut(),
        Err(msg) => to_jstring(env, &msg),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_mioproxy_android_MioVpnCore_nativeCoreVersion(
    mut env: JNIEnv,
    _cls: JClass,
    lib_dir: JString,
) -> jstring {
    let res = (|| -> Result<String, String> {
        let dir = read_jstring(&mut env, &lib_dir)?;
        let (kind, path) = detect_backend(&dir)?;
        match kind {
            BackendKind::Concord => concord::version(&path),
            BackendKind::SingBox => singbox::version(&path),
        }
    })();
    match res {
        Ok(ver) => to_jstring(&mut env, &ver),
        Err(err) => {
            android_log(5, &format!("nativeCoreVersion error: {err}"));
            to_jstring(&mut env, "")
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_mioproxy_android_MioVpnCore_nativeCheckConfig(
    mut env: JNIEnv,
    _cls: JClass,
    lib_dir: JString,
    config: JString,
    data_dir: JString,
) -> jstring {
    let res = (|| -> Result<(), String> {
        let dir = read_jstring(&mut env, &lib_dir)?;
        let cfg = read_jstring(&mut env, &config)?;
        let data = read_jstring(&mut env, &data_dir)?;
        let (kind, path) = detect_backend(&dir)?;
        match kind {
            BackendKind::Concord => concord::check_config(&path, &cfg, &data),
            BackendKind::SingBox => singbox::check_config(&path, &cfg, &data),
        }
    })();
    err_to_jstring(&mut env, res)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_mioproxy_android_MioVpnCore_nativeStart(
    mut env: JNIEnv,
    _cls: JClass,
    service: JObject,
    lib_dir: JString,
    config: JString,
    tun_fd: jint,
    data_dir: JString,
) -> jstring {
    let res = (|| -> Result<(), String> {
        set_active_service(&mut env, &service)?;
        let dir = read_jstring(&mut env, &lib_dir)?;
        let cfg = read_jstring(&mut env, &config)?;
        let data = read_jstring(&mut env, &data_dir)?;
        let (kind, path) = detect_backend(&dir)?;
        match kind {
            BackendKind::Concord => {
                android_log(4, &format!("Starting Concord from {}", path.display()));
                concord::start(&path, &cfg, tun_fd, &data)
            }
            BackendKind::SingBox => {
                android_log(4, &format!("Starting sing-box from {}", path.display()));
                singbox::start(&path, &cfg, tun_fd, &data)
            }
        }
    })();
    if res.is_err() {
        clear_active_service();
    }
    err_to_jstring(&mut env, res)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_mioproxy_android_MioVpnCore_nativeStop(
    mut env: JNIEnv,
    _cls: JClass,
) -> jstring {
    let r1 = concord::stop_if_loaded();
    let r2 = singbox::stop_if_loaded();
    clear_active_service();
    let res = r1.and(r2);
    err_to_jstring(&mut env, res)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_mioproxy_android_MioVpnCore_nativeNetworkChanged(
    mut env: JNIEnv,
    _cls: JClass,
    dns_servers: JObjectArray,
    interface_changed: jboolean,
) {
    let mut servers = Vec::new();
    if !dns_servers.is_null()
        && let Ok(len) = env.get_array_length(&dns_servers)
    {
        for i in 0..len {
            if let Ok(obj) = env.get_object_array_element(&dns_servers, i)
                && !obj.is_null()
            {
                let jstr = JString::from(obj);
                if let Ok(s) = env.get_string(&jstr) {
                    servers.push(String::from(s));
                }
            }
        }
    }
    concord::network_update(servers, interface_changed != 0);
}
