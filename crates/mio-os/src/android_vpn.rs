//! Shared Android `VpnService` UI-process JNI bridge (paired with `mio-core/android/src/com/mioproxy/android/*`).
//!
//! All VPN core execution (`libconcord.so` / `libmio_singbox.so`) runs inside the isolated
//! `:vpn` process via `libmio_vpn.so`. This UI-process module NEVER loads either core library
//! or calls `ndk_context::initialize_android_context` (NSH 0.11 owns `ndk-context`).

#[cfg(target_os = "android")]
mod imp {
    use jni::{
        JNIEnv, JavaVM,
        objects::{JByteArray, JClass, JObject, JString, JValue},
        sys::{jint, jstring},
    };
    use std::ffi::{CString, c_char};

    const BRIDGE_CLASS: &str = "com.mioproxy.android.MioVpnBridge";

    fn android_log(message: &str) {
        unsafe extern "C" {
            fn __android_log_print(prio: i32, tag: *const c_char, fmt: *const c_char, ...) -> i32;
        }
        let Ok(tag) = CString::new("MioVpnBridge") else {
            return;
        };
        let safe_msg = message.replace('%', "%%");
        let Ok(msg) = CString::new(safe_msg) else {
            return;
        };
        unsafe {
            __android_log_print(4, tag.as_ptr(), c"%s".as_ptr(), msg.as_ptr());
        }
    }

    fn jni_err(err: jni::errors::Error) -> String {
        format!("Android JNI error: {err}")
    }

    fn with_env<T>(f: impl FnOnce(&mut JNIEnv, &JObject) -> Result<T, String>) -> Result<T, String> {
        let ctx = ndk_context::android_context();
        let vm_ptr = ctx.vm() as *mut jni::sys::JavaVM;
        let ctx_ptr = ctx.context() as jni::sys::jobject;
        if vm_ptr.is_null() || ctx_ptr.is_null() {
            return Err("Android context is not yet initialized".to_string());
        }
        let vm = unsafe { JavaVM::from_raw(vm_ptr) }.map_err(jni_err)?;
        let mut env = vm.attach_current_thread().map_err(jni_err)?;
        let context = unsafe { JObject::from_raw(ctx_ptr) };
        let res = f(&mut env, &context);
        // Never drop the global Context reference owned by ndk_context.
        let _ = context.into_raw();
        res
    }

    fn load_bridge_class<'a>(env: &mut JNIEnv<'a>, context: &JObject) -> Result<JClass<'a>, String> {
        let loader = env
            .call_method(context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
            .and_then(|v| v.l())
            .map_err(jni_err)?;
        let class_name = env.new_string(BRIDGE_CLASS).map_err(jni_err)?;
        let cls = env
            .call_method(
                &loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[JValue::Object(&JObject::from(class_name))],
            )
            .and_then(|v| v.l())
            .map_err(jni_err)?;
        Ok(JClass::from(cls))
    }

    pub fn request_vpn_start(config: &str) -> Result<i32, String> {
        if config.trim().is_empty() {
            return Err("VPN configuration is empty".to_string());
        }
        with_env(|env, context| {
            let bridge = load_bridge_class(env, context)?;
            let jcfg = env.new_string(config).map_err(jni_err)?;
            let code = env
                .call_static_method(
                    &bridge,
                    "start",
                    "(Landroid/content/Context;Ljava/lang/String;)I",
                    &[JValue::Object(context), JValue::Object(&JObject::from(jcfg))],
                )
                .and_then(|v| v.i())
                .map_err(jni_err)?;
            if code < 0 {
                Err("Android refused to start VPN service".to_string())
            } else {
                Ok(code)
            }
        })
    }

    pub fn request_vpn_stop() -> Result<(), String> {
        with_env(|env, context| {
            let bridge = load_bridge_class(env, context)?;
            env.call_static_method(
                &bridge,
                "stop",
                "(Landroid/content/Context;)V",
                &[JValue::Object(context)],
            )
            .map_err(jni_err)?;
            Ok(())
        })
    }

    pub fn vpn_status() -> Result<String, String> {
        with_env(|env, context| {
            let bridge = load_bridge_class(env, context)?;
            let obj = env
                .call_static_method(
                    &bridge,
                    "status",
                    "(Landroid/content/Context;)Ljava/lang/String;",
                    &[JValue::Object(context)],
                )
                .and_then(|v| v.l())
                .map_err(jni_err)?;
            if obj.is_null() {
                return Ok("stopped".to_string());
            }
            let jstr = JString::from(obj);
            let s: String = env.get_string(&jstr).map_err(jni_err)?.into();
            Ok(s)
        })
    }

    pub fn core_version() -> Result<String, String> {
        with_env(|env, context| {
            let bridge = load_bridge_class(env, context)?;
            let obj = env
                .call_static_method(
                    &bridge,
                    "coreVersion",
                    "(Landroid/content/Context;)Ljava/lang/String;",
                    &[JValue::Object(context)],
                )
                .and_then(|v| v.l())
                .map_err(jni_err)?;
            if obj.is_null() {
                return Ok(String::new());
            }
            let jstr = JString::from(obj);
            let s: String = env.get_string(&jstr).map_err(jni_err)?.into();
            Ok(s)
        })
    }

    pub fn check_config(config: &str, data_dir: &str) -> Result<(), String> {
        with_env(|env, context| {
            let bridge = load_bridge_class(env, context)?;
            let jcfg = env.new_string(config).map_err(jni_err)?;
            let jdir = env.new_string(data_dir).map_err(jni_err)?;
            let obj = env
                .call_static_method(
                    &bridge,
                    "checkConfig",
                    "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                    &[
                        JValue::Object(context),
                        JValue::Object(&JObject::from(jcfg)),
                        JValue::Object(&JObject::from(jdir)),
                    ],
                )
                .and_then(|v| v.l())
                .map_err(jni_err)?;
            if obj.is_null() {
                return Ok(());
            }
            let jstr = JString::from(obj);
            let err: String = env.get_string(&jstr).map_err(jni_err)?.into();
            if err.trim().is_empty() {
                Ok(())
            } else {
                Err(err)
            }
        })
    }

    pub fn set_per_app_config(config_json: &str) -> Result<(), String> {
        with_env(|env, context| {
            let bridge = load_bridge_class(env, context)?;
            let jcfg = env.new_string(config_json).map_err(jni_err)?;
            let obj = env
                .call_static_method(
                    &bridge,
                    "setPerAppConfig",
                    "(Landroid/content/Context;Ljava/lang/String;)Ljava/lang/String;",
                    &[JValue::Object(context), JValue::Object(&JObject::from(jcfg))],
                )
                .and_then(|v| v.l())
                .map_err(jni_err)?;
            if obj.is_null() {
                return Ok(());
            }
            let jstr = JString::from(obj);
            let err: String = env.get_string(&jstr).map_err(jni_err)?.into();
            if err.trim().is_empty() {
                Ok(())
            } else {
                Err(err)
            }
        })
    }

    pub fn list_installed_apps() -> Result<String, String> {
        with_env(|env, context| {
            let bridge = load_bridge_class(env, context)?;
            let obj = env
                .call_static_method(
                    &bridge,
                    "listInstalledApps",
                    "(Landroid/content/Context;)Ljava/lang/String;",
                    &[JValue::Object(context)],
                )
                .and_then(|v| v.l())
                .map_err(jni_err)?;
            if obj.is_null() {
                return Ok("[]".to_string());
            }
            let jstr = JString::from(obj);
            let s: String = env.get_string(&jstr).map_err(jni_err)?.into();
            if s.trim().is_empty() {
                Ok("[]".to_string())
            } else {
                Ok(s)
            }
        })
    }

    pub fn set_notification_speed(enabled: bool) -> Result<(), String> {
        with_env(|env, context| {
            let bridge = load_bridge_class(env, context)?;
            let obj = env
                .call_static_method(
                    &bridge,
                    "setNotificationSpeed",
                    "(Landroid/content/Context;Z)Ljava/lang/String;",
                    &[JValue::Object(context), JValue::Bool(enabled.into())],
                )
                .and_then(|v| v.l())
                .map_err(jni_err)?;
            if obj.is_null() {
                return Ok(());
            }
            let jstr = JString::from(obj);
            let err: String = env.get_string(&jstr).map_err(jni_err)?.into();
            if err.trim().is_empty() {
                Ok(())
            } else {
                Err(err)
            }
        })
    }

    pub fn scan_qr_code() -> Result<Option<String>, String> {
        ensure_jni_linked();
        with_env(|env, context| {
            let bridge = load_bridge_class(env, context)?;
            let obj = env
                .call_static_method(
                    &bridge,
                    "scanQrCode",
                    "(Landroid/content/Context;)Ljava/lang/String;",
                    &[JValue::Object(context)],
                )
                .and_then(|v| v.l())
                .map_err(jni_err)?;
            if obj.is_null() {
                return Ok(None);
            }
            let jstr = JString::from(obj);
            let s: String = env.get_string(&jstr).map_err(jni_err)?.into();
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else if let Some(msg) = trimmed.strip_prefix("error:") {
                Err(msg.trim().to_string())
            } else {
                Ok(Some(trimmed.to_string()))
            }
        })
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_mioproxy_android_MioVpnBridge_nativeDecodeQr<'local>(
        env: JNIEnv<'local>,
        _class: JClass<'local>,
        luma: JByteArray<'local>,
        width: jint,
        height: jint,
    ) -> jstring {
        if luma.is_null() || width <= 0 || height <= 0 {
            return std::ptr::null_mut();
        }
        let Ok(bytes) = env.convert_byte_array(&luma) else {
            return std::ptr::null_mut();
        };
        let Some(decoded) = crate::qr::decode_qr_luma(&bytes, width as usize, height as usize)
        else {
            return std::ptr::null_mut();
        };
        match env.new_string(decoded) {
            Ok(jstr) => jstr.into_raw(),
            Err(_) => std::ptr::null_mut(),
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_mioproxy_android_MioVpnBridge_nativeInit(
        _env: JNIEnv,
        _class: JClass,
        context: JObject,
    ) {
        if context.is_null() {
            android_log("MioVpnBridge.attach received null context");
        } else {
            android_log("MioVpnBridge attached (UI process; VPN core isolated in :vpn)");
        }
    }

    /// Reference the exported UI-process JNI entry points so the linker preserves them in `libnsh.so`.
    pub fn ensure_jni_linked() {
        std::hint::black_box(Java_com_mioproxy_android_MioVpnBridge_nativeInit as *const () as usize);
        std::hint::black_box(
            Java_com_mioproxy_android_MioVpnBridge_nativeDecodeQr as *const () as usize,
        );
    }
}

#[cfg(target_os = "android")]
pub use imp::{
    check_config, core_version, ensure_jni_linked, list_installed_apps, request_vpn_start,
    request_vpn_stop, scan_qr_code, set_notification_speed, set_per_app_config, vpn_status,
};

#[cfg(not(target_os = "android"))]
pub fn ensure_jni_linked() {}

#[cfg(not(target_os = "android"))]
pub fn request_vpn_start(_config: &str) -> Result<i32, String> {
    Err("Android VpnService is only available on Android".to_string())
}

#[cfg(not(target_os = "android"))]
pub fn request_vpn_stop() -> Result<(), String> {
    Err("Android VpnService is only available on Android".to_string())
}

#[cfg(not(target_os = "android"))]
pub fn vpn_status() -> Result<String, String> {
    Ok("unsupported".to_string())
}

#[cfg(not(target_os = "android"))]
pub fn core_version() -> Result<String, String> {
    Ok(String::new())
}

#[cfg(not(target_os = "android"))]
pub fn check_config(_config: &str, _data_dir: &str) -> Result<(), String> {
    Err("Android VpnService is only available on Android".to_string())
}

#[cfg(not(target_os = "android"))]
pub fn set_per_app_config(_config_json: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "android"))]
pub fn list_installed_apps() -> Result<String, String> {
    Ok("[]".to_string())
}

#[cfg(not(target_os = "android"))]
pub fn set_notification_speed(_enabled: bool) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "android"))]
pub fn scan_qr_code() -> Result<Option<String>, String> {
    Err("QR scanner is only available on Android".to_string())
}
