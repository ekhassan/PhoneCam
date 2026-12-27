//! Decodes a real H.264 clip (red, gray and blue bars) on this PC's graphics card.

use phonecam_desktop::gpu::{Gpu, Reader};
use phonecam_desktop::settings::View;
use phonecam_desktop::share::{Share, Times};

/// Splits a clip into frames at the marker x264 puts before each one.
fn frames(clip: &[u8]) -> Vec<Vec<u8>> {
    let mark = [0, 0, 0, 1, 9];
    let mut starts: Vec<usize> = clip
        .windows(5)
        .enumerate()
        .filter(|(_, w)| *w == mark)
        .map(|(i, _)| i)
        .collect();
    starts.push(clip.len());
    starts
        .windows(2)
        .map(|w| clip[w[0]..w[1]].to_vec())
        .collect()
}

#[test]
fn every_frame_comes_out_at_once() {
    let frames = frames(include_bytes!("clip.h264"));
    assert_eq!(frames.len(), 20);
    let share = Share::open("Local\\PhoneCam.test").unwrap();
    let mut gpu = Gpu::new(0).unwrap();
    let mut last = 0;
    for (n, frame) in frames.into_iter().enumerate() {
        assert!(
            gpu.show(frame, false, View::default(), &share, Times::default())
                .unwrap(),
            "frame {n} was held back"
        );
        let id = share.latest.load(std::sync::atomic::Ordering::Acquire);
        assert!(id > last && share.times(id).unwrap().ready > 0);
        last = id;
    }
    let mut picture = Reader::open(&share).unwrap();
    let (w, h, pixels) = picture.read(last).unwrap();
    assert_eq!((w, h), (1280, 720));
    let at = |x: usize, y: usize| <[u8; 3]>::try_from(&pixels[(y * w + x) * 4..][..3]).unwrap();
    // Blue, green, red order.
    for (x, want) in [(200, [0, 0, 255]), (640, [128; 3]), (1100, [255, 0, 0])] {
        let got = at(x, 700);
        assert!(
            got.iter().zip(want).all(|(a, b)| a.abs_diff(b) < 12),
            "{got:?} instead of {want:?}"
        );
    }
    assert!(
        gpu.show(
            vec![0, 0, 0, 1, 0x65, 9, 9, 9],
            false,
            View::default(),
            &share,
            Times::default()
        )
        .is_err()
    );
}

/// Red, gray and blue bars from left to right become blue at the top after a turn to the left.
#[test]
fn a_turned_and_cropped_picture() {
    let share = Share::open("Local\\PhoneCam.test2").unwrap();
    let mut gpu = Gpu::new(0).unwrap();
    let view = View {
        turns: 3,
        mirror: false,
        crop: [0, 0, 45, 0],
        aspect: None,
    };
    let first = frames(include_bytes!("clip.h264")).remove(0);
    gpu.show(first, false, view, &share, Times::default())
        .unwrap();
    let id = share.latest.load(std::sync::atomic::Ordering::Acquire);
    let (w, h, pixels) = Reader::open(&share).unwrap().read(id).unwrap();
    assert_eq!((w, h), (720, 704));
    let at = |y: usize| <[u8; 3]>::try_from(&pixels[(y * w + 20) * 4..][..3]).unwrap();
    // The cut took all of blue: what is left starts with gray and ends with red.
    for (y, want) in [(100, [128; 3]), (650, [0, 0, 255])] {
        let got = at(y);
        assert!(
            got.iter().zip(want).all(|(a, b)| a.abs_diff(b) < 12),
            "{got:?} instead of {want:?} at {y}"
        );
    }
}

/// The app shows the uncut picture next to the cut one while the user changes the cut.
#[test]
fn the_whole_picture_comes_along() {
    use std::sync::atomic::Ordering::Acquire;
    let cut = Share::open("Local\\PhoneCam.test3").unwrap();
    let whole = Share::open("Local\\PhoneCam.test4").unwrap();
    let mut gpu = Gpu::new(0).unwrap();
    let view = View {
        turns: 1,
        mirror: false,
        crop: [10, 0, 0, 0],
        aspect: Some((1, 1)),
    };
    let first = frames(include_bytes!("clip.h264")).remove(0);
    gpu.show(first, false, view, &cut, Times::default())
        .unwrap();
    gpu.show_whole(Some(view), &whole).unwrap();
    let size = |share: &Share| {
        let id = share.latest.load(Acquire);
        let (w, h, _) = Reader::open(share).unwrap().read(id).unwrap();
        (w, h)
    };
    assert_eq!((size(&cut), size(&whole)), ((648, 648), (720, 1280)));
    gpu.show_whole(None, &whole).unwrap();
    assert_eq!(whole.latest.load(Acquire), 0);
    assert_ne!(cut.latest.load(Acquire), 0);
}

/// Not a check by itself: feeds the clip to a running OBS for 12 seconds, to see its colours
/// there. `cargo test --release --test decode feed_obs -- --ignored`
#[test]
#[ignore]
fn feed_obs() {
    use phonecam_desktop::{share::NAME, stats::qpc};
    let share = Share::open(NAME).unwrap();
    let mut gpu = Gpu::new(0).unwrap();
    for frame in frames(include_bytes!("clip.h264")).iter().cycle().take(360) {
        share
            .alive
            .store(qpc(), std::sync::atomic::Ordering::Release);
        gpu.show(
            frame.clone(),
            false,
            View::default(),
            &share,
            Times::default(),
        )
        .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(33));
    }
    share.latest.store(0, std::sync::atomic::Ordering::SeqCst);
}
