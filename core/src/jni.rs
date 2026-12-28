//! What the Android app calls. There is one link per process, held here, so Kotlin never
//! owns a pointer it could use after closing.

use crate::phone::{Cable, Event, Phone};
use jni::JNIEnv;
use jni::objects::{JByteArray, JByteBuffer, JClass};
use jni::sys::{jboolean, jbyteArray, jint, jlong};
use std::sync::atomic::{AtomicI32, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static LINK: Mutex<Option<Arc<Phone>>> = Mutex::new(None);
/// The settings behind the last "4" that `event` returned.
static CONTROLS: Mutex<Vec<u8>> = Mutex::new(vec![]);
/// Who is behind the last "1" that `event` returned.
static PEER: AtomicI32 = AtomicI32::new(-1);

fn link() -> Option<Arc<Phone>> {
    LINK.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Starts listening for PCs that have one of these keys, 32 bytes each. With `cable`, this phone's
/// IPv4 address there, also for an unpaired PC on it. False if a key or the port is unusable.
#[unsafe(no_mangle)]
extern "system" fn Java_app_phonecam_phonecam_Core_open(
    env: JNIEnv,
    _: JClass,
    keys: JByteArray,
    cable: JByteArray,
    bits: jint,
) -> jboolean {
    let open = || {
        let bytes = env.convert_byte_array(&keys).ok()?;
        let (keys, []) = bytes.as_chunks::<32>() else {
            return None;
        };
        let cable = if cable.is_null() {
            None
        } else {
            let ip: [u8; 4] = env.convert_byte_array(&cable).ok()?.try_into().ok()?;
            Some(Cable(ip.into(), bits.try_into().ok()?))
        };
        Phone::open(keys.to_vec(), ("0.0.0.0", crate::PORT), cable).ok()
    };
    let opened = open();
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
        Some(Some(Event::Connected(_, key))) => {
            PEER.store(key.map_or(-1, |i| i as i32), SeqCst);
            1
        }
        Some(Some(Event::Disconnected)) => 2,
        Some(Some(Event::Keyframe)) => 3,
        Some(Some(Event::Controls(text))) => {
            *CONTROLS.lock().unwrap_or_else(|e| e.into_inner()) = text;
            4
        }
    }
}

/// Which key the connected PC has, or -1 for a PC on the cable that isn't paired yet.
#[unsafe(no_mangle)]
extern "system" fn Java_app_phonecam_phonecam_Core_peer(_: JNIEnv, _: JClass) -> jint {
    PEER.load(SeqCst)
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
