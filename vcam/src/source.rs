//! The camera itself, as Media Foundation sees it: a source with one video stream.

use crate::frames::{Frames, nv12_bytes};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use windows::Win32::Foundation::*;
use windows::Win32::Media::KernelStreaming::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Performance::QueryPerformanceFrequency;
use windows::core::*;

/// Sizes and rates offered, the usual one first. Pictures come at the phone's own rate.
const MODES: [(u32, u32, u32); 4] = [
    (1280, 720, 30),
    (1920, 1080, 30),
    (1280, 720, 60),
    (1920, 1080, 60),
];
const STREAM: u32 = 0;
/// Without a new picture for this long, the last one is sent again (or black).
const PATIENCE_MS: u32 = 100;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn new_attributes() -> Result<IMFAttributes> {
    let mut attributes = None;
    unsafe { MFCreateAttributes(&mut attributes, 4)? };
    Ok(attributes.ok_or(E_UNEXPECTED)?)
}

fn media_type((width, height, fps): (u32, u32, u32)) -> Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, (width as u64) << 32 | height as u64)?;
        t.SetUINT64(&MF_MT_FRAME_RATE, (fps as u64) << 32 | 1)?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, 1 << 32 | 1)?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
        t.SetUINT32(&MF_MT_FIXED_SIZE_SAMPLES, 1)?;
        t.SetUINT32(&MF_MT_SAMPLE_SIZE, nv12_bytes(width, height) as u32)?;
        t.SetUINT32(&MF_MT_DEFAULT_STRIDE, width)?;
        t.SetUINT32(
            &MF_MT_AVG_BITRATE,
            (nv12_bytes(width, height) as u32 * 8).saturating_mul(fps),
        )?;
        t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
        Ok(t)
    }
}

/// The stream's part that its sending thread shares.
struct Work {
    events: IMFMediaEventQueue,
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    running: bool,
    /// Counts starts, so that an old thread notices it is no longer wanted.
    round: u64,
    /// One entry per picture asked for, with the caller's token.
    asked: VecDeque<Option<IUnknown>>,
}

// SAFETY: Media Foundation's objects may be used from any thread, and the state has a lock.
unsafe impl Send for Work {}
unsafe impl Sync for Work {}

impl Work {
    fn begin(self: &Arc<Self>, size: (u32, u32)) {
        let round = {
            let mut state = lock(&self.state);
            state.running = true;
            state.round += 1;
            state.asked.clear();
            state.round
        };
        self.changed.notify_all();
        let work = self.clone();
        std::thread::spawn(move || work.send(round, size));
    }

    fn end(&self) {
        let mut state = lock(&self.state);
        state.running = false;
        state.round += 1;
        state.asked.clear();
        self.changed.notify_all();
    }

    fn send(&self, round: u64, size: (u32, u32)) {
        let frames = Frames::create().ok(); // without it the picture stays black
        let mut last = 0;
        let mut second = 0;
        unsafe {
            let _ = QueryPerformanceFrequency(&mut second);
        }
        loop {
            let token = {
                let mut state = lock(&self.state);
                loop {
                    if state.round != round {
                        return;
                    }
                    if let Some(token) = state.asked.pop_front() {
                        break token;
                    }
                    state = self.changed.wait(state).unwrap_or_else(|e| e.into_inner());
                }
            };
            let sample = sample(size, |out| match &frames {
                Some(f) => {
                    f.ask(size.0, size.1);
                    f.read(&mut last, PATIENCE_MS, second, size, out)
                }
                None => {
                    std::thread::sleep(std::time::Duration::from_millis(PATIENCE_MS as u64));
                    false
                }
            });
            unsafe {
                let _ = match sample {
                    Ok(sample) => {
                        if let Some(token) = &token {
                            let _ = sample.SetUnknown(&MFSampleExtension_Token, token);
                        }
                        self.events.QueueEventParamUnk(
                            MEMediaSample.0 as u32,
                            &GUID::zeroed(),
                            S_OK,
                            &sample,
                        )
                    }
                    Err(e) => self.events.QueueEventParamVar(
                        MEError.0 as u32,
                        &GUID::zeroed(),
                        e.code(),
                        &PROPVARIANT::default(),
                    ),
                };
            }
        }
    }
}

/// `fill` returns false if it has no picture; then the sample is black.
fn sample((width, height): (u32, u32), fill: impl FnOnce(&mut [u8]) -> bool) -> Result<IMFSample> {
    unsafe {
        let size = nv12_bytes(width, height);
        let buffer = MFCreateMemoryBuffer(size as u32)?;
        let mut at = std::ptr::null_mut();
        buffer.Lock(&mut at, None, None)?;
        // SAFETY: just made with this size, and nobody else has it yet.
        let out = std::slice::from_raw_parts_mut(at, size);
        if !fill(out) {
            let (luma, chroma) = out.split_at_mut(width as usize * height as usize);
            luma.fill(16);
            chroma.fill(128);
        }
        buffer.Unlock()?;
        buffer.SetCurrentLength(size as u32)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime(MFGetSystemTime())?;
        sample.SetSampleDuration(10_000_000 / 30)?;
        Ok(sample)
    }
}

/// Neither the source nor the stream has any driver settings.
macro_rules! no_driver_settings {
    ($name:ident) => {
        impl IKsControl_Impl for $name {
            fn KsProperty(
                &self,
                _: *const KSIDENTIFIER,
                _: u32,
                _: *mut c_void,
                _: u32,
                _: *mut u32,
            ) -> Result<()> {
                Err(ERROR_SET_NOT_FOUND.into())
            }

            fn KsMethod(
                &self,
                _: *const KSIDENTIFIER,
                _: u32,
                _: *mut c_void,
                _: u32,
                _: *mut u32,
            ) -> Result<()> {
                Err(ERROR_SET_NOT_FOUND.into())
            }

            fn KsEvent(
                &self,
                _: *const KSIDENTIFIER,
                _: u32,
                _: *mut c_void,
                _: u32,
                _: *mut u32,
            ) -> Result<()> {
                Err(ERROR_SET_NOT_FOUND.into())
            }
        }
    };
}

/// Both hand their events to a queue that Media Foundation provides.
macro_rules! events {
    ($name:ident, $($queue:ident).+) => {
        impl IMFMediaEventGenerator_Impl for $name {
            fn GetEvent(
                &self,
                flags: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS,
            ) -> Result<IMFMediaEvent> {
                unsafe { self.$($queue).+.GetEvent(flags.0) }
            }

            fn BeginGetEvent(
                &self,
                callback: Ref<IMFAsyncCallback>,
                state: Ref<IUnknown>,
            ) -> Result<()> {
                unsafe { self.$($queue).+.BeginGetEvent(callback.as_ref(), state.as_ref()) }
            }

            fn EndGetEvent(&self, result: Ref<IMFAsyncResult>) -> Result<IMFMediaEvent> {
                unsafe { self.$($queue).+.EndGetEvent(result.as_ref()) }
            }

            fn QueueEvent(
                &self,
                kind: u32,
                extended: *const GUID,
                status: HRESULT,
                value: *const PROPVARIANT,
            ) -> Result<()> {
                unsafe { self.$($queue).+.QueueEventParamVar(kind, extended, status, value) }
            }
        }
    };
}

#[implement(IMFMediaStream2, IKsControl)]
struct Stream {
    work: Arc<Work>,
    descriptor: IMFStreamDescriptor,
    /// Set until shutdown, which breaks the circle between the two.
    source: Mutex<Option<IMFMediaSource>>,
    state: Mutex<MF_STREAM_STATE>,
}

events!(Stream_Impl, work.events);
no_driver_settings!(Stream_Impl);

impl IMFMediaStream_Impl for Stream_Impl {
    fn GetMediaSource(&self) -> Result<IMFMediaSource> {
        Ok(lock(&self.source).clone().ok_or(MF_E_SHUTDOWN)?)
    }

    fn GetStreamDescriptor(&self) -> Result<IMFStreamDescriptor> {
        Ok(self.descriptor.clone())
    }

    fn RequestSample(&self, token: Ref<IUnknown>) -> Result<()> {
        let mut state = lock(&self.work.state);
        if !state.running {
            return Err(MF_E_INVALIDREQUEST.into());
        }
        state.asked.push_back(token.cloned());
        self.work.changed.notify_all();
        Ok(())
    }
}

impl IMFMediaStream2_Impl for Stream_Impl {
    fn SetStreamState(&self, value: MF_STREAM_STATE) -> Result<()> {
        *lock(&self.state) = value;
        Ok(())
    }

    fn GetStreamState(&self) -> Result<MF_STREAM_STATE> {
        Ok(*lock(&self.state))
    }
}

impl Stream {
    /// The size of the type the caller chose.
    fn size(&self) -> Result<(u32, u32)> {
        let both = unsafe {
            self.descriptor
                .GetMediaTypeHandler()?
                .GetCurrentMediaType()?
                .GetUINT64(&MF_MT_FRAME_SIZE)?
        };
        let size = ((both >> 32) as u32, both as u32);
        let known = MODES.iter().any(|m| (m.0, m.1) == size);
        known.then_some(size).ok_or(MF_E_INVALIDMEDIATYPE.into())
    }
}

#[implement(IMFMediaSourceEx, IMFGetService, IKsControl)]
pub struct Source {
    events: IMFMediaEventQueue,
    descriptor: IMFPresentationDescriptor,
    stream: ComObject<Stream>,
    attributes: IMFAttributes,
    stream_attributes: IMFAttributes,
    stage: Mutex<Stage>,
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    New,
    Started,
    Stopped,
    Down,
}

events!(Source_Impl, events);
no_driver_settings!(Source_Impl);

impl Source {
    /// `given` holds what the camera service attached to the activation object.
    pub fn create(given: &IMFAttributes) -> Result<IMFMediaSourceEx> {
        unsafe {
            let types: Vec<Option<IMFMediaType>> = MODES
                .iter()
                .map(|m| media_type(*m).map(Some))
                .collect::<Result<_>>()?;
            let descriptor = MFCreateStreamDescriptor(STREAM, &types)?;
            descriptor
                .GetMediaTypeHandler()?
                .SetCurrentMediaType(types[0].as_ref())?;
            let stream_attributes = new_attributes()?;
            for a in [&stream_attributes, &descriptor.cast()?] {
                a.SetGUID(&MF_DEVICESTREAM_STREAM_CATEGORY, &PINNAME_VIDEO_CAPTURE)?;
                a.SetUINT32(&MF_DEVICESTREAM_STREAM_ID, STREAM)?;
                a.SetUINT32(&MF_DEVICESTREAM_FRAMESERVER_SHARED, 1)?;
                a.SetUINT32(
                    &MF_DEVICESTREAM_ATTRIBUTE_FRAMESOURCE_TYPES,
                    MFFrameSourceTypes_Color.0 as u32,
                )?;
            }
            let attributes = new_attributes()?;
            given.CopyAllItems(&attributes)?;
            let profiles = MFCreateSensorProfileCollection()?;
            for (kind, rates) in [
                (KSCAMERAPROFILE_Legacy, w!("((RES==;FRT<=30,1;SUT==))")),
                (
                    KSCAMERAPROFILE_HighFrameRate,
                    w!("((RES==;FRT>=60,1;SUT==))"),
                ),
            ] {
                let profile = MFCreateSensorProfile(&kind, 0, None)?;
                profile.AddProfileFilter(STREAM, rates)?;
                profiles.AddProfile(&profile)?;
            }
            attributes.SetUnknown(&MF_DEVICEMFT_SENSORPROFILE_COLLECTION, &profiles)?;

            let presentation = MFCreatePresentationDescriptor(Some(&[Some(descriptor.clone())]))?;
            presentation.SelectStream(0)?;
            let source = ComObject::new(Source {
                events: MFCreateEventQueue()?,
                descriptor: presentation,
                stream: ComObject::new(Stream {
                    work: Arc::new(Work {
                        events: MFCreateEventQueue()?,
                        state: Mutex::default(),
                        changed: Condvar::new(),
                    }),
                    descriptor,
                    source: Mutex::default(),
                    state: Mutex::new(MF_STREAM_STATE_STOPPED),
                }),
                attributes,
                stream_attributes,
                stage: Mutex::new(Stage::New),
            });
            let outside: IMFMediaSourceEx = source.to_interface();
            *lock(&source.stream.source) = Some(outside.cast()?);
            Ok(outside)
        }
    }

    fn stage(&self) -> Result<MutexGuard<'_, Stage>> {
        let stage = lock(&self.stage);
        if *stage == Stage::Down {
            return Err(MF_E_SHUTDOWN.into());
        }
        Ok(stage)
    }

    /// Announces something on both the source and the stream.
    fn announce(&self, source: MF_EVENT_TYPE, stream: MF_EVENT_TYPE) -> Result<()> {
        let nothing = PROPVARIANT::default();
        let none = GUID::zeroed();
        unsafe {
            self.events
                .QueueEventParamVar(source.0 as u32, &none, S_OK, &nothing)?;
            let events = &self.stream.work.events;
            events.QueueEventParamVar(stream.0 as u32, &none, S_OK, &nothing)
        }
    }
}

impl IMFMediaSource_Impl for Source_Impl {
    fn GetCharacteristics(&self) -> Result<u32> {
        let _up = self.stage()?;
        Ok(MFMEDIASOURCE_IS_LIVE.0 as u32)
    }

    fn CreatePresentationDescriptor(&self) -> Result<IMFPresentationDescriptor> {
        let _up = self.stage()?;
        unsafe { self.descriptor.Clone() }
    }

    fn Start(
        &self,
        wanted: Ref<IMFPresentationDescriptor>,
        format: *const GUID,
        _: *const PROPVARIANT,
    ) -> Result<()> {
        let mut stage = self.stage()?;
        let wanted = wanted.ok()?;
        // SAFETY: may be null, otherwise the caller promises it is valid.
        if unsafe { format.as_ref() }.is_some_and(|f| *f != GUID::zeroed()) {
            return Err(MF_E_UNSUPPORTED_TIME_FORMAT.into());
        }
        unsafe {
            let (mut selected, mut theirs) = (BOOL(0), None);
            wanted.GetStreamDescriptorByIndex(0, &mut selected, &mut theirs)?;
            if !selected.as_bool() {
                return Err(MF_E_INVALIDREQUEST.into());
            }
            let chosen = theirs
                .ok_or(E_UNEXPECTED)?
                .GetMediaTypeHandler()?
                .GetCurrentMediaType()?;
            self.stream
                .descriptor
                .GetMediaTypeHandler()?
                .SetCurrentMediaType(&chosen)?;
            let size = self.stream.size()?;
            let kind = if *stage == Stage::New {
                MENewStream
            } else {
                MEUpdatedStream
            };
            let stream: IUnknown = self.stream.to_interface();
            self.events
                .QueueEventParamUnk(kind.0 as u32, &GUID::zeroed(), S_OK, &stream)?;
            self.stream.work.begin(size);
            *lock(&self.stream.state) = MF_STREAM_STATE_RUNNING;
        }
        *stage = Stage::Started;
        self.announce(MESourceStarted, MEStreamStarted)
    }

    fn Stop(&self) -> Result<()> {
        let mut stage = self.stage()?;
        self.stream.work.end();
        *lock(&self.stream.state) = MF_STREAM_STATE_STOPPED;
        *stage = Stage::Stopped;
        self.announce(MESourceStopped, MEStreamStopped)
    }

    fn Pause(&self) -> Result<()> {
        Err(MF_E_INVALID_STATE_TRANSITION.into())
    }

    fn Shutdown(&self) -> Result<()> {
        *self.stage()? = Stage::Down;
        self.stream.work.end();
        unsafe {
            let _ = self.stream.work.events.Shutdown();
            let _ = self.events.Shutdown();
        }
        lock(&self.stream.source).take();
        Ok(())
    }
}

impl IMFMediaSourceEx_Impl for Source_Impl {
    fn GetSourceAttributes(&self) -> Result<IMFAttributes> {
        let _up = self.stage()?;
        Ok(self.attributes.clone())
    }

    fn GetStreamAttributes(&self, stream: u32) -> Result<IMFAttributes> {
        let _up = self.stage()?;
        if stream != STREAM {
            return Err(MF_E_INVALIDSTREAMNUMBER.into());
        }
        Ok(self.stream_attributes.clone())
    }

    fn SetD3DManager(&self, _: Ref<IUnknown>) -> Result<()> {
        Ok(()) // pictures are in ordinary memory
    }
}

impl IMFGetService_Impl for Source_Impl {
    fn GetService(&self, _: *const GUID, _: *const GUID, _: *mut *mut c_void) -> Result<()> {
        Err(MF_E_UNSUPPORTED_SERVICE.into())
    }
}
