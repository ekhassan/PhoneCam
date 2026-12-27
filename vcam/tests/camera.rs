//! Uses the webcam the way a program does, but inside this test instead of Windows' service.

use phonecam_vcam::DllGetClassObject;
use phonecam_vcam::frames::{CLASS, Frames};
use std::time::{Duration, Instant};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::core::*;

const FIRST: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

fn read(reader: &IMFSourceReader) -> Vec<u8> {
    loop {
        let (mut sample, mut flags) = (None, 0);
        unsafe {
            reader
                .ReadSample(FIRST, 0, None, Some(&mut flags), None, Some(&mut sample))
                .unwrap();
            let Some(sample) = sample else {
                continue; // a "stream started" note
            };
            let buffer = sample.ConvertToContiguousBuffer().unwrap();
            let (mut at, mut size) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut at, None, Some(&mut size)).unwrap();
            let bytes = std::slice::from_raw_parts(at, size as usize).to_vec();
            buffer.Unlock().unwrap();
            return bytes;
        }
    }
}

#[test]
fn pictures_travel_from_the_app_to_a_program() {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
        MFStartup(MF_VERSION, MFSTARTUP_LITE).unwrap();
        let mut factory = std::ptr::null_mut();
        DllGetClassObject(&CLASS, &IClassFactory::IID, &mut factory).unwrap();
        let factory = IClassFactory::from_raw(factory);
        let activate: IMFActivate = factory.CreateInstance(None).unwrap();
        activate.SetUINT32(&GUID::from_u128(1), 7).unwrap();
        assert_eq!(activate.GetUINT32(&GUID::from_u128(1)).unwrap(), 7);
        let source: IMFMediaSource = activate.ActivateObject().unwrap();
        let reader = MFCreateSourceReaderFromMediaSource(&source, None).unwrap();

        for (kind, width, height) in [(1, 1920, 1080), (0, 1280, 720)] {
            let wanted = reader.GetNativeMediaType(FIRST, kind).unwrap();
            reader.SetCurrentMediaType(FIRST, None, &wanted).unwrap();

            let black = read(&reader);
            assert_eq!(black.len(), (width * height * 3 / 2) as usize);
            assert!(black[0] == 16 && black[black.len() - 1] == 128);

            let app = Frames::open().unwrap();
            assert_eq!(app.wanted(10_000_000), Some((width, height)));
            for n in 1..=5 {
                app.write(width, height, |out| out.fill(100 + n));
                let start = Instant::now();
                assert!(read(&reader).iter().all(|b| *b == 100 + n));
                assert!(start.elapsed() < Duration::from_millis(60));
            }
            // Nothing new: the last picture again, after a short wait.
            assert!(read(&reader).iter().all(|b| *b == 105));
        }
        drop(reader); // shuts the camera down
        let code = source.GetCharacteristics().unwrap_err().code();
        assert_eq!(code, MF_E_SHUTDOWN);
        let again: IMFMediaSource = activate.ActivateObject().unwrap();
        assert!(again.GetCharacteristics().is_ok());
        activate.ShutdownObject().unwrap();
        assert!(again.GetCharacteristics().is_err());
    }
}
