//! The memory that carries pictures from the PhoneCam app to the webcam inside Windows' camera
//! service. The app includes this file too (desktop/src/webcam.rs).

use std::sync::atomic::{AtomicI64, AtomicU32, Ordering::*};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::*;
use windows::Win32::Security::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Performance::QueryPerformanceCounter;
use windows::Win32::System::Threading::*;
use windows::core::{PCWSTR, Result, w};

/// The webcam's COM class. The installer registers it.
pub const CLASS: windows::core::GUID =
    windows::core::GUID::from_u128(0x8c2c13ab_5fc4_4a2f_a70f_5bb7814a096e);

const SLOTS: usize = 3;
pub const MAX_WIDTH: u32 = 1920;
pub const MAX_HEIGHT: u32 = 1080;
const SLOT_BYTES: usize = nv12_bytes(MAX_WIDTH, MAX_HEIGHT);
const HEADER_BYTES: usize = 4096;

pub const fn nv12_bytes(width: u32, height: u32) -> usize {
    width as usize * height as usize * 3 / 2
}

#[repr(C)]
struct Header {
    /// Width << 16 | height the webcam wants.
    wanted: AtomicU32,
    /// Counts pictures; number n is in slot n % SLOTS. Written last.
    latest: AtomicU32,
    /// When the webcam last asked for a picture and the app last wrote one, in QPC ticks.
    asked: AtomicI64,
    written: AtomicI64,
    /// Size of each slot's picture, like `wanted`.
    sizes: [AtomicU32; SLOTS],
}

pub struct Frames {
    memory: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    fresh: HANDLE,
}

// SAFETY: the header is atomic, and slots are only touched through raw copies.
unsafe impl Send for Frames {}
unsafe impl Sync for Frames {}

/// Windows' camera service, administrators and whoever sits at this PC; no one from the network.
/// The label lets the app write although the service made it.
const WHO: PCWSTR = w!("D:P(A;;GA;;;SY)(A;;GA;;;LS)(A;;GA;;;BA)(A;;GA;;;IU)S:(ML;;NW;;;ME)");
/// The camera service lives outside the user's session, so only a global name reaches both. The
/// second pair is for tests, where the webcam runs without the right to make global names.
const NAMES: [(PCWSTR, PCWSTR); 2] = [
    (
        w!("Global\\PhoneCam.Webcam.1"),
        w!("Global\\PhoneCam.Webcam.1.Fresh"),
    ),
    (
        w!("Local\\PhoneCam.Webcam.1"),
        w!("Local\\PhoneCam.Webcam.1.Fresh"),
    ),
];

impl Frames {
    /// For the webcam: makes the memory, or opens what is left from the last time.
    pub fn create() -> Result<Self> {
        let mut allowed = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(WHO, 1, &mut allowed, None)?;
            let rights = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: allowed.0,
                bInheritHandle: false.into(),
            };
            let made = Self::first(|memory, fresh| {
                let size = (HEADER_BYTES + SLOTS * SLOT_BYTES) as u32;
                let file = INVALID_HANDLE_VALUE;
                let memory =
                    CreateFileMappingW(file, Some(&rights), PAGE_READWRITE, 0, size, memory)?;
                Self::map(memory, CreateEventW(Some(&rights), false, false, fresh))
            });
            LocalFree(Some(HLOCAL(allowed.0)));
            made
        }
    }

    /// For the app: an error means that no program is using the webcam.
    pub fn open() -> Result<Self> {
        Self::first(|memory, fresh| unsafe {
            let memory = OpenFileMappingW((FILE_MAP_READ | FILE_MAP_WRITE).0, false, memory)?;
            Self::map(memory, OpenEventW(EVENT_MODIFY_STATE, false, fresh))
        })
    }

    fn first(open: impl Fn(PCWSTR, PCWSTR) -> Result<Self>) -> Result<Self> {
        open(NAMES[0].0, NAMES[0].1).or_else(|_| open(NAMES[1].0, NAMES[1].1))
    }

    unsafe fn map(memory: HANDLE, fresh: Result<HANDLE>) -> Result<Self> {
        unsafe {
            let view = MapViewOfFile(memory, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, 0);
            let mut size = MEMORY_BASIC_INFORMATION::default();
            VirtualQuery(Some(view.Value), &mut size, size_of_val(&size));
            let fits = size.RegionSize >= HEADER_BYTES + SLOTS * SLOT_BYTES;
            match fresh {
                Ok(fresh) if !view.Value.is_null() && fits => Ok(Self {
                    memory,
                    view,
                    fresh,
                }),
                other => {
                    let error = other.err().unwrap_or(E_UNEXPECTED.into());
                    let _ = UnmapViewOfFile(view);
                    let _ = CloseHandle(memory);
                    Err(error)
                }
            }
        }
    }

    fn header(&self) -> &Header {
        // SAFETY: mapped at least this large, page-aligned, starts zeroed, only atomics inside.
        unsafe { &*self.view.Value.cast() }
    }

    fn slot(&self, n: u32) -> *mut u8 {
        let offset = HEADER_BYTES + n as usize % SLOTS * SLOT_BYTES;
        // SAFETY: inside the mapping, whose size was checked.
        unsafe { self.view.Value.cast::<u8>().add(offset) }
    }

    /// For the webcam: asks for pictures of this size, and says that someone is watching.
    pub fn ask(&self, width: u32, height: u32) {
        self.header().wanted.store(width << 16 | height, Relaxed);
        self.header().asked.store(now(), Release);
    }

    /// For the app: the size wanted, if a program asked for a picture within these ticks.
    pub fn wanted(&self, within: i64) -> Option<(u32, u32)> {
        let size = self.header().wanted.load(Relaxed);
        let (width, height) = (size >> 16, size & 0xFFFF);
        let sane = (2..=MAX_WIDTH).contains(&width) && (2..=MAX_HEIGHT).contains(&height);
        let recent = now() - self.header().asked.load(Acquire) < within;
        (recent && sane && width % 2 == 0 && height % 2 == 0).then_some((width, height))
    }

    /// For the app: `fill` gets room for one NV12 picture without gaps between rows.
    pub fn write(&self, width: u32, height: u32, fill: impl FnOnce(&mut [u8])) {
        let h = self.header();
        let n = h.latest.load(Relaxed).wrapping_add(1);
        // SAFETY: only the app writes. The webcam reads the slot before this one; if it is so
        // slow that it meets us here, it shows one torn picture.
        fill(unsafe { std::slice::from_raw_parts_mut(self.slot(n), nv12_bytes(width, height)) });
        h.sizes[n as usize % SLOTS].store(width << 16 | height, Relaxed);
        h.written.store(now(), Relaxed);
        h.latest.store(n, Release);
        unsafe {
            let _ = SetEvent(self.fresh);
        }
    }

    /// For the webcam: waits for a picture newer than `last`, then copies it. False if none came
    /// in time or the newest one has another size or is older than `within` ticks.
    pub fn read(
        &self,
        last: &mut u32,
        wait_ms: u32,
        within: i64,
        (width, height): (u32, u32),
        out: &mut [u8],
    ) -> bool {
        let h = self.header();
        if h.latest.load(Acquire) == *last {
            unsafe { WaitForSingleObject(self.fresh, wait_ms) };
        }
        *last = h.latest.load(Acquire);
        let size = h.sizes[*last as usize % SLOTS].load(Relaxed);
        if size != width << 16 | height
            || now() - h.written.load(Relaxed) > within
            || out.len() != nv12_bytes(width, height)
            || out.len() > SLOT_BYTES
        {
            return false;
        }
        // SAFETY: the length was just checked, and the slot holds SLOT_BYTES.
        unsafe { std::ptr::copy_nonoverlapping(self.slot(*last), out.as_mut_ptr(), out.len()) };
        true
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.memory);
            let _ = CloseHandle(self.fresh);
        }
    }
}

fn now() -> i64 {
    let mut t = 0;
    unsafe {
        let _ = QueryPerformanceCounter(&mut t);
    }
    t
}
