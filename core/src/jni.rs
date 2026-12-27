//! What the Android app calls. There is one link per process, held here, so Kotlin never
//! owns a pointer it could use after closing.

use crate::phone::{Event, Phone};
use jni::JNIEnv;
use jni::objects::{JByteArray, JByteBuffer, JClass};
use jni::sys::{jboolean, jbyteArray, jint, jlong};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static LINK: Mutex<Option<Arc<Phone>>> = Mutex::new(None);
/// The settings behind the last "4" that `event` returned.
static CONTROLS: Mutex<Vec<u8>> = Mutex::new(vec![]);

fn link() -> Option<Arc<Phone>> {
    LINK.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Starts listening for the PC that has this key. False if the key or the port is unusable.
#[unsafe(no_mangle)]
extern "system" fn Java_app_phonecam_phonecam_Core_open(
    env: JNIEnv,
    _: JClass,
    key: JByteArray,
) -> jboolean {
    let opened = env
        .convert_byte_array(&key)
        .ok()
        .and_then(|k| k.try_into().ok())
        .and_then(|k| Phone::open(k, ("0.0.0.0", crate::PORT)).ok());
    let ok = opened.is_some();
    *LINK.lock().unwrap_or_else(|e| e.into_inner()) = opened.map(Arc::new);
    ok as jboolean
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_phonecam_phonecam_Core_close(_: JNIEnv, _: JClass) {
    let old = LINK.lock().unwrap_or_else(|e| e.into_inner()).take();
    drop(old); // after the lock is free: this waits for the network thread
}

/// Waits up to half a second. 0 nothing, 1 connected, 2 disconnected, 3 keyframe wanted,
/// 4 new camera settings (see `controls`), -1 closed.
#[unsafe(no_mangle)]
extern "system" fn Java_app_phonecam_phonecam_Core_event(_: JNIEnv, _: JClass) -> jint {
    match link().map(|l| l.next_event(Duration::from_millis(500))) {
        None => -1,
        Some(None) => 0,
        Some(Some(Event::Connected(_))) => 1,
        Some(Some(Event::Disconnected)) => 2,
        Some(Some(Event::Keyframe)) => 3,
        Some(Some(Event::Controls(text))) => {
            *CONTROLS.lock().unwrap_or_else(|e| e.into_inner()) = text;
            4
        }
    }
}

/// The camera settings the PC wants, as UTF-8 `name=value` lines.
#[unsafe(no_mangle)]
extern "system" fn Java_app_phonecam_phonecam_Core_controls(env: JNIEnv, _: JClass) -> jbyteArray {
    let text = CONTROLS.lock().unwrap_or_else(|e| e.into_inner());
    env.byte_array_from_slice(&text)
        .map_or(std::ptr::null_mut(), |a| a.into_raw())
}

/// Tells the PC about this phone's cameras.
#[unsafe(no_mangle)]
extern "system" fn Java_app_phonecam_phonecam_Core_info(env: JNIEnv, _: JClass, text: JByteArray) {
    if let (Some(link), Ok(text)) = (link(), env.convert_byte_array(&text)) {
        link.set_info(text);
    }
}

/// Sends one encoded frame straight from the encoder's buffer.
#[unsafe(no_mangle)]
extern "system" fn Java_app_phonecam_phonecam_Core_send(
    env: JNIEnv,
    _: JClass,
    buffer: JByteBuffer,
    offset: jint,
    size: jint,
    age_us: jlong,
    key: jboolean,
    hevc: jboolean,
) {
    let (Some(link), Ok(at), Ok(capacity)) = (
        link(),
        env.get_direct_buffer_address(&buffer),
        env.get_direct_buffer_capacity(&buffer),
    ) else {
        return;
    };
    let (Ok(offset), Ok(size)) = (usize::try_from(offset), usize::try_from(size)) else {
        return;
    };
    if at.is_null() || offset.checked_add(size).is_none_or(|end| end > capacity) {
        return;
    }
    // SAFETY: a direct buffer, kept alive by the caller, and the range was just checked.
    let data = unsafe { std::slice::from_raw_parts(at.add(offset), size) };
    link.send(data, age_us, key != 0, hevc != 0);
}
