//! JNI bridge for the Android app (`com.madtreasures.vektor.engine.VektorEngine`).

use crate::{vectorize, Error, Params};
use jni::objects::{JByteBuffer, JClass, JFloatArray, JIntArray, JObject, JValue};
use jni::sys::{jbyteArray, jint};
use jni::JNIEnv;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// `params`: [detail, smoothness, denoise, gradients, stacked, gap, cornerDeg, premultiplied, upscaleTo]
/// `stats` (out, length >= 6): [paths, nodes, gradients, bytes, millis, initialRegions]
/// `listener`: object with `boolean onProgress(float)`; returning false cancels.
/// Returns the SVG as UTF-8 bytes, or null when cancelled.
#[no_mangle]
pub extern "system" fn Java_com_madtreasures_vektor_engine_VektorEngine_nativeVectorize<'l>(
    mut env: JNIEnv<'l>,
    _cls: JClass<'l>,
    pixels: JByteBuffer<'l>,
    width: jint,
    height: jint,
    out_w: jint,
    out_h: jint,
    params: JFloatArray<'l>,
    stats: JIntArray<'l>,
    listener: JObject<'l>,
) -> jbyteArray {
    let null = std::ptr::null_mut();
    if width <= 0 || height <= 0 {
        let _ = env.throw_new("java/lang/IllegalArgumentException", "invalid image size");
        return null;
    }
    let (w, h) = (width as usize, height as usize);
    let (addr, cap) = match (env.get_direct_buffer_address(&pixels), env.get_direct_buffer_capacity(&pixels)) {
        (Ok(a), Ok(c)) if !a.is_null() => (a, c),
        _ => {
            let _ = env.throw_new("java/lang/IllegalArgumentException", "pixels must be a direct ByteBuffer");
            return null;
        }
    };
    if cap < w * h * 4 {
        let _ = env.throw_new("java/lang/IllegalArgumentException", "pixel buffer too small");
        return null;
    }
    let mut pv = [0f32; 9];
    let plen = env.get_array_length(&params).unwrap_or(0) as usize;
    if plen < pv.len() || env.get_float_array_region(&params, 0, &mut pv).is_err() {
        let _ = env.throw_new("java/lang/IllegalArgumentException", "params must hold 9 floats");
        return null;
    }
    let p = Params {
        detail: pv[0],
        smoothness: pv[1],
        denoise: pv[2],
        gradients: pv[3] > 0.5,
        stacked: pv[4] > 0.5,
        gap: pv[5],
        corner_deg: pv[6],
        premultiplied: pv[7] > 0.5,
        upscale_to: pv[8].max(0.0) as u32,
        out_w: out_w.max(0) as u32,
        out_h: out_h.max(0) as u32,
        ..Params::default()
    };
    // SAFETY: the Java side keeps the direct buffer alive and unmodified during the call.
    let rgba: &[u8] = unsafe { std::slice::from_raw_parts(addr, w * h * 4) };

    let has_listener = !listener.is_null();
    let mut last = -1.0f32;
    let mut cancelled = false;
    let result = {
        let env_ref = &mut env;
        let mut progress = |f: f32| -> bool {
            if cancelled {
                return false;
            }
            if !has_listener || (f - last < 0.01 && f < 1.0) {
                return true;
            }
            last = f;
            match env_ref.call_method(&listener, "onProgress", "(F)Z", &[JValue::Float(f)]) {
                Ok(v) => {
                    if !v.z().unwrap_or(true) {
                        cancelled = true;
                    }
                }
                Err(_) => {
                    // a Java exception is pending: stop as soon as possible
                    cancelled = true;
                }
            }
            !cancelled
        };
        catch_unwind(AssertUnwindSafe(|| vectorize(rgba, w, h, &p, &mut progress)))
    };
    if env.exception_check().unwrap_or(false) {
        return null;
    }
    match result {
        Ok(Ok((svg, st))) => {
            let s = [st.paths as jint, st.nodes as jint, st.gradients as jint, st.bytes as jint, st.millis as jint, st.initial_regions as jint];
            if env.get_array_length(&stats).unwrap_or(0) as usize >= s.len() {
                let _ = env.set_int_array_region(&stats, 0, &s);
            }
            match env.byte_array_from_slice(svg.as_bytes()) {
                Ok(arr) => arr.into_raw(),
                Err(_) => {
                    if !env.exception_check().unwrap_or(false) {
                        let _ = env.throw_new("java/lang/OutOfMemoryError", "SVG too large");
                    }
                    null
                }
            }
        }
        Ok(Err(Error::Cancelled)) => null,
        Ok(Err(e)) => {
            let _ = env.throw_new("java/lang/RuntimeException", e.to_string());
            null
        }
        Err(_) => {
            let _ = env.throw_new("java/lang/RuntimeException", "internal error in vectorizer");
            null
        }
    }
}

/// Engine version, used by the app's about text and by tests to verify the bridge.
#[no_mangle]
pub extern "system" fn Java_com_madtreasures_vektor_engine_VektorEngine_nativeVersion<'l>(env: JNIEnv<'l>, _cls: JClass<'l>) -> jni::sys::jstring {
    match env.new_string(env!("CARGO_PKG_VERSION")) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}
