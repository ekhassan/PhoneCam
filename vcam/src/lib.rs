//! The PhoneCam webcam. Windows' camera service loads this DLL when a program opens the camera
//! that the app registered (desktop/src/webcam.rs), and asks it for pictures.
//!
//! It must never panic: that would end the camera service, and with it every other webcam.

mod activate;
pub mod frames;
mod source;

use std::ffi::c_void;
use windows::Win32::Foundation::*;
use windows::Win32::Media::MediaFoundation::IMFActivate;
use windows::Win32::System::Com::*;
use windows::core::*;

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        if out.is_null() || iid.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: checked above; the caller promises they are valid.
        unsafe {
            *out = std::ptr::null_mut();
            if !outer.is_null() {
                return Err(CLASS_E_NOAGGREGATION.into());
            }
            let made: IMFActivate = activate::Activate::new()?.into();
            made.query(iid, out).ok()
        }
    }

    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

/// # Safety
/// Called by COM with valid pointers.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    class: *const GUID,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if class.is_null() || iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    unsafe {
        *out = std::ptr::null_mut();
        if *class != frames::CLASS {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        IClassFactory::from(Factory).query(iid, out)
    }
}

/// ponytail: stays loaded until the camera service ends, which it does by itself soon after the
/// last program closes its camera. Counting objects would allow it a little earlier.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}
