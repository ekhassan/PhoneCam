//! What the camera service creates first: a set of attributes that can make the camera source.

use crate::source::Source;
use std::ffi::c_void;
use std::sync::Mutex;
use windows::Win32::Foundation::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::*;

#[implement(IMFActivate)]
pub struct Activate {
    attributes: IMFAttributes,
    source: Mutex<Option<IMFMediaSourceEx>>,
}

impl Activate {
    pub fn new() -> Result<Self> {
        let mut attributes = None;
        unsafe { MFCreateAttributes(&mut attributes, 4)? };
        Ok(Self {
            attributes: attributes.ok_or(E_UNEXPECTED)?,
            source: Mutex::default(),
        })
    }

    fn source(&self) -> std::sync::MutexGuard<'_, Option<IMFMediaSourceEx>> {
        self.source.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl IMFActivate_Impl for Activate_Impl {
    fn ActivateObject(&self, iid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        if iid.is_null() || out.is_null() {
            return Err(E_POINTER.into());
        }
        let mut source = self.source();
        // A program may already have shut the last one down.
        let alive = |s: &IMFMediaSourceEx| unsafe { s.GetCharacteristics().is_ok() };
        if !source.as_ref().is_some_and(alive) {
            *source = Some(Source::create(&self.attributes)?);
        }
        // SAFETY: checked above; the caller promises they are valid.
        unsafe { source.as_ref().ok_or(E_UNEXPECTED)?.query(iid, out).ok() }
    }

    fn ShutdownObject(&self) -> Result<()> {
        if let Some(source) = self.source().take() {
            let _ = unsafe { source.Shutdown() }; // fails only if it already is
        }
        Ok(())
    }

    fn DetachObject(&self) -> Result<()> {
        self.source().take();
        Ok(())
    }
}

/// Everything here is passed on unchanged.
impl IMFAttributes_Impl for Activate_Impl {
    fn GetItemType(&self, key: *const GUID) -> Result<MF_ATTRIBUTE_TYPE> {
        unsafe { self.attributes.GetItemType(key) }
    }

    fn GetUINT32(&self, key: *const GUID) -> Result<u32> {
        unsafe { self.attributes.GetUINT32(key) }
    }

    fn GetUINT64(&self, key: *const GUID) -> Result<u64> {
        unsafe { self.attributes.GetUINT64(key) }
    }

    fn GetDouble(&self, key: *const GUID) -> Result<f64> {
        unsafe { self.attributes.GetDouble(key) }
    }

    fn GetGUID(&self, key: *const GUID) -> Result<GUID> {
        unsafe { self.attributes.GetGUID(key) }
    }

    fn GetStringLength(&self, key: *const GUID) -> Result<u32> {
        unsafe { self.attributes.GetStringLength(key) }
    }

    fn GetBlobSize(&self, key: *const GUID) -> Result<u32> {
        unsafe { self.attributes.GetBlobSize(key) }
    }

    fn DeleteItem(&self, key: *const GUID) -> Result<()> {
        unsafe { self.attributes.DeleteItem(key) }
    }

    fn DeleteAllItems(&self) -> Result<()> {
        unsafe { self.attributes.DeleteAllItems() }
    }

    fn SetUINT32(&self, key: *const GUID, value: u32) -> Result<()> {
        unsafe { self.attributes.SetUINT32(key, value) }
    }

    fn SetUINT64(&self, key: *const GUID, value: u64) -> Result<()> {
        unsafe { self.attributes.SetUINT64(key, value) }
    }

    fn SetDouble(&self, key: *const GUID, value: f64) -> Result<()> {
        unsafe { self.attributes.SetDouble(key, value) }
    }

    fn SetGUID(&self, key: *const GUID, value: *const GUID) -> Result<()> {
        unsafe { self.attributes.SetGUID(key, value) }
    }

    fn LockStore(&self) -> Result<()> {
        unsafe { self.attributes.LockStore() }
    }

    fn UnlockStore(&self) -> Result<()> {
        unsafe { self.attributes.UnlockStore() }
    }

    fn GetCount(&self) -> Result<u32> {
        unsafe { self.attributes.GetCount() }
    }

    fn CompareItem(&self, key: *const GUID, value: *const PROPVARIANT) -> Result<BOOL> {
        unsafe { self.attributes.CompareItem(key, value) }
    }

    fn SetItem(&self, key: *const GUID, value: *const PROPVARIANT) -> Result<()> {
        unsafe { self.attributes.SetItem(key, value) }
    }

    fn GetItem(&self, key: *const GUID, value: *mut PROPVARIANT) -> Result<()> {
        let a = &self.attributes;
        unsafe { (a.vtable().GetItem)(a.as_raw(), key, value).ok() }
    }

    fn GetString(&self, key: *const GUID, text: PWSTR, size: u32, length: *mut u32) -> Result<()> {
        let a = &self.attributes;
        unsafe { (a.vtable().GetString)(a.as_raw(), key, text, size, length).ok() }
    }

    fn GetAllocatedString(
        &self,
        key: *const GUID,
        text: *mut PWSTR,
        length: *mut u32,
    ) -> Result<()> {
        let a = &self.attributes;
        unsafe { (a.vtable().GetAllocatedString)(a.as_raw(), key, text, length).ok() }
    }

    fn GetBlob(&self, key: *const GUID, to: *mut u8, size: u32, length: *mut u32) -> Result<()> {
        let a = &self.attributes;
        unsafe { (a.vtable().GetBlob)(a.as_raw(), key, to, size, length).ok() }
    }

    fn GetAllocatedBlob(&self, key: *const GUID, to: *mut *mut u8, length: *mut u32) -> Result<()> {
        let a = &self.attributes;
        unsafe { (a.vtable().GetAllocatedBlob)(a.as_raw(), key, to, length).ok() }
    }

    fn GetUnknown(&self, key: *const GUID, iid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        let a = &self.attributes;
        unsafe { (a.vtable().GetUnknown)(a.as_raw(), key, iid, out).ok() }
    }

    fn SetBlob(&self, key: *const GUID, from: *const u8, size: u32) -> Result<()> {
        let a = &self.attributes;
        unsafe { (a.vtable().SetBlob)(a.as_raw(), key, from, size).ok() }
    }

    fn GetItemByIndex(&self, index: u32, key: *mut GUID, value: *mut PROPVARIANT) -> Result<()> {
        let a = &self.attributes;
        unsafe { (a.vtable().GetItemByIndex)(a.as_raw(), index, key, value).ok() }
    }

    fn SetString(&self, key: *const GUID, value: &PCWSTR) -> Result<()> {
        unsafe { self.attributes.SetString(key, *value) }
    }

    fn SetUnknown(&self, key: *const GUID, value: Ref<IUnknown>) -> Result<()> {
        unsafe { self.attributes.SetUnknown(key, value.as_ref()) }
    }

    fn Compare(&self, other: Ref<IMFAttributes>, how: MF_ATTRIBUTES_MATCH_TYPE) -> Result<BOOL> {
        unsafe { self.attributes.Compare(other.as_ref(), how) }
    }

    fn CopyAllItems(&self, to: Ref<IMFAttributes>) -> Result<()> {
        unsafe { self.attributes.CopyAllItems(to.as_ref()) }
    }
}
