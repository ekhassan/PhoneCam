//! The memory shared with the OBS plugin. Mirrors obs-plugin/share.h.

use std::marker::PhantomData;
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering::*};
use windows::Win32::Foundation::*;
use windows::Win32::System::Memory::*;
use windows::core::PCWSTR;

pub const NAME: &str = "Local\\PhoneCam.1";
pub const TEXTURES: usize = 3;
pub const FRAMES: usize = 64;

#[repr(C)]
pub struct Frame {
    pub id: AtomicI64,
    pub captured: AtomicI64,
    pub sent: AtomicI64,
    pub received: AtomicI64,
    pub ready: AtomicI64,
    pub drawn: AtomicI64,
}

#[repr(C)]
pub struct Layout {
    pub latest: AtomicI64,
    pub alive: AtomicI64,
    pub obs_adapter: AtomicI64,
    pub width: AtomicU32,
    pub height: AtomicU32,
    pub textures: [AtomicU32; TEXTURES],
    pub reserved: AtomicU32,
    pub frames: [Frame; FRAMES],
}

/// One frame's times in QPC ticks; 0 means unknown.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Times {
    pub captured: i64,
    pub sent: i64,
    pub received: i64,
    pub ready: i64,
    pub drawn: i64,
}

/// Something that can live in shared memory.
///
/// # Safety
/// It must consist of atomics only, with a fixed layout, and be valid when all bytes are zero.
pub unsafe trait Plain {}
// SAFETY: atomics in a repr(C) struct.
unsafe impl Plain for Layout {}

pub struct Shared<T> {
    mapping: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    inside: PhantomData<T>,
}

pub type Share = Shared<Layout>;

// SAFETY: the view stays mapped for the value's life, and every field is atomic.
unsafe impl<T: Plain> Send for Shared<T> {}
unsafe impl<T: Plain> Sync for Shared<T> {}

impl<T: Plain> std::ops::Deref for Shared<T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: mapped with this size, page-aligned, starts zeroed, only atomics inside.
        unsafe { &*self.view.Value.cast() }
    }
}

impl<T: Plain> Shared<T> {
    /// Opens the memory, or creates it empty.
    pub fn open(name: &str) -> windows::core::Result<Self> {
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        unsafe {
            let size = size_of::<T>();
            let mapping = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                size as u32,
                PCWSTR(name.as_ptr()),
            )?;
            let view = MapViewOfFile(mapping, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, size);
            if view.Value.is_null() {
                let error = windows::core::Error::from_thread();
                let _ = CloseHandle(mapping);
                return Err(error);
            }
            Ok(Self {
                mapping,
                view,
                inside: PhantomData,
            })
        }
    }
}

impl Share {
    /// Announces new textures. The first `publish` after it makes them visible.
    /// Returns the id before the first frame.
    pub fn replace_textures(&self, handles: [u32; TEXTURES], width: u32, height: u32) -> i64 {
        let ids = self.frames.iter().map(|f| f.id.load(Acquire));
        let change = (ids.max().unwrap_or(0) >> 32) + 1;
        self.latest.store(0, SeqCst);
        self.width.store(width, Relaxed);
        self.height.store(height, Relaxed);
        for (slot, handle) in self.textures.iter().zip(handles) {
            slot.store(handle, Relaxed);
        }
        change << 32
    }

    pub fn publish(&self, id: i64, t: Times) {
        let f = &self.frames[id as usize % FRAMES];
        f.id.store(0, SeqCst);
        f.captured.store(t.captured, Relaxed);
        f.sent.store(t.sent, Relaxed);
        f.received.store(t.received, Relaxed);
        f.ready.store(t.ready, Relaxed);
        f.drawn.store(0, Relaxed);
        f.id.store(id, Release);
        self.latest.store(id, Release);
    }

    pub fn times(&self, id: i64) -> Option<Times> {
        let f = &self.frames[id as usize % FRAMES];
        let same = || f.id.load(SeqCst) == id;
        let read = |v: &AtomicI64| v.load(Acquire);
        same()
            .then(|| Times {
                captured: read(&f.captured),
                sent: read(&f.sent),
                received: read(&f.received),
                ready: read(&f.ready),
                drawn: read(&f.drawn),
            })
            .filter(|_| same())
    }
}

impl<T> Drop for Shared<T> {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.mapping);
        }
    }
}

#[test]
fn layout_matches_the_c_header() {
    use std::mem::offset_of;
    assert_eq!(offset_of!(Layout, width), 24);
    assert_eq!(offset_of!(Layout, frames), 48);
    assert_eq!(size_of::<Frame>(), 48);
    assert_eq!(size_of::<Layout>(), 48 + 64 * 48);
}
