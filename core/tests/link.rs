//! Both ends of the link, talking through a proxy that loses, repeats and reorders packets.

use phonecam_core::crypto::{CABLE_KEY, Key};
use phonecam_core::pc::{self, Event, Look, Next};
use phonecam_core::phone::{self, CABLE, Cable, Phone};
use std::cell::Cell;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

const KEY: Key = [3; 32];

/// Looks for one phone, but not for another while it is connected.
fn only(key: Key, at: SocketAddr) -> impl Fn(bool) -> Vec<Look> {
    move |connected| match connected {
        true => vec![],
        false => vec![Look { key, at: vec![at] }],
    }
}

/// A frame whose content can be checked: its number, then a pattern made from it.
fn content(n: u32, size: usize) -> Vec<u8> {
    let mut data = n.to_le_bytes().to_vec();
    data.extend((0..size).map(|i| (i as u32).wrapping_mul(n + 7) as u8));
    data
}

#[derive(Default)]
struct Outcome {
    /// (number, keyframe, delay in ms)
    frames: Vec<(u32, bool, f64)>,
    sent: u32,
    /// Settings the phone received and sent back.
    echoed: Vec<String>,
}

/// Streams at 120 frames a second. `lose_every` = 20 loses one packet in 20.
fn stream(lose_every: u32, seconds: u64) -> Outcome {
    let phone = Arc::new(Phone::open(vec![KEY], "127.0.0.1:0", None).unwrap());
    let phone_at = phone.address().unwrap();
    let stop = Arc::new(AtomicBool::new(false));

    let proxy = UdpSocket::bind("127.0.0.1:0").unwrap();
    let proxy_at = proxy.local_addr().unwrap();
    proxy
        .set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();
    let proxy = std::thread::spawn({
        let stop = stop.clone();
        move || {
            let (mut buf, mut pc_at, mut random) = ([0; 2000], None, 12345u32);
            let mut held: Option<Vec<u8>> = None;
            while !stop.load(Relaxed) {
                let Ok((n, from)) = proxy.recv_from(&mut buf) else {
                    continue;
                };
                let to = if from == phone_at {
                    let Some(pc) = pc_at else { continue };
                    pc
                } else {
                    pc_at = Some(from);
                    phone_at
                };
                random = random.wrapping_mul(1664525).wrapping_add(1013904223);
                let roll = random >> 16;
                if lose_every > 0 && from == phone_at {
                    if roll % lose_every == 0 {
                        continue;
                    }
                    if roll % 50 == 1 && held.is_none() {
                        held = Some(buf[..n].to_vec()); // overtaken by the next one
                        continue;
                    }
                    if roll % 50 == 2 {
                        let _ = proxy.send_to(&buf[..n], to); // sent twice
                    }
                }
                let _ = proxy.send_to(&buf[..n], to);
                if from == phone_at
                    && let Some(old) = held.take()
                {
                    let _ = proxy.send_to(&old, to);
                }
            }
        }
    });

    let sender = std::thread::spawn({
        let (stop, phone) = (stop.clone(), phone.clone());
        move || {
            let (mut n, mut connected, mut key) = (0, false, false);
            let mut due = Instant::now();
            while !stop.load(Relaxed) {
                while let Some(event) = phone.next_event(Duration::ZERO) {
                    match event {
                        phone::Event::Connected(..) => (connected, key) = (true, true),
                        phone::Event::Disconnected => connected = false,
                        phone::Event::Keyframe => key = true,
                        phone::Event::Controls(text) => phone.set_info(text),
                    }
                }
                if connected {
                    let data = content(n, if key { 60_000 } else { 9_000 });
                    phone.send(&data, 0, std::mem::take(&mut key), false);
                    n += 1;
                }
                due += Duration::from_micros(8333);
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
            }
            n
        }
    });

    let mut outcome = Outcome::default();
    let start = Instant::now();
    let end = start + Duration::from_secs(seconds);
    pc::run(
        only(KEY, proxy_at),
        || format!("second={}\n{CABLE}", start.elapsed().as_secs()).into(),
        |event| {
            if let Some(Event::Info(text)) = &event {
                let text = String::from_utf8(text.clone()).unwrap();
                outcome.echoed.push(text);
            }
            if let Some(Event::Frame {
                frame, captured_us, ..
            }) = event
            {
                let n = u32::from_le_bytes(frame.data[..4].try_into().unwrap());
                let size = frame.data.len() - 4;
                assert!(frame.data == content(n, size), "frame {n} is damaged");
                let ms = captured_us.map_or(0.0, |at| (phonecam_core::now_us() - at) as f64 / 1e3);
                outcome.frames.push((n, frame.key, ms));
            }
            if Instant::now() > end {
                Next::Stop
            } else {
                Next::Go
            }
        },
    )
    .unwrap();
    stop.store(true, Relaxed);
    outcome.sent = sender.join().unwrap();
    proxy.join().unwrap();
    outcome
}

fn check(o: &Outcome) -> f64 {
    assert!(o.frames[0].1, "starts with a keyframe");
    for pair in o.frames.windows(2) {
        let ((a, ..), (b, key, _)) = (pair[0], pair[1]);
        assert!(
            b == a + 1 || (key && b > a),
            "{b} can't be decoded after {a}"
        );
    }
    let mut ms: Vec<f64> = o.frames.iter().map(|f| f.2).collect();
    ms.sort_by(f64::total_cmp);
    let p95 = ms[ms.len() * 95 / 100];
    println!(
        "{} of {} frames arrived; delay median {:.2} ms, 95th percentile {p95:.2} ms, worst {:.2} ms",
        o.frames.len(),
        o.sent,
        ms[ms.len() / 2],
        ms[ms.len() - 1]
    );
    // Changed once a second; each change must reach the phone and come back.
    let wanted: Vec<_> = (0..o.echoed.len())
        .map(|n| format!("second={n}\n{CABLE}"))
        .collect();
    assert!(o.echoed.len() >= 4 && o.echoed == wanted, "{:?}", o.echoed);
    o.frames.len() as f64 / o.sent as f64
}

#[test]
fn clean_network_delivers_everything() {
    assert!(check(&stream(0, 4)) > 0.98);
}

#[test]
fn lossy_network_recovers_without_damage() {
    assert!(check(&stream(20, 6)) > 0.9);
}

#[test]
fn a_restarted_pc_connects_again() {
    let phone = Phone::open(vec![KEY], "127.0.0.1:0", None).unwrap();
    let at = phone.address().unwrap();
    for _ in 0..2 {
        let mut connected = false;
        let end = Instant::now() + Duration::from_secs(5);
        pc::run(only(KEY, at), Vec::new, |event| {
            connected |= matches!(event, Some(Event::Connected(..)));
            // Stay for a few pings: the phone only believes a PC that sends valid data.
            if connected && event.is_none() || Instant::now() > end {
                Next::Stop
            } else {
                Next::Go
            }
        })
        .unwrap();
        assert!(connected);
        let events: Vec<_> =
            std::iter::from_fn(|| phone.next_event(Duration::from_millis(300))).collect();
        assert!(
            matches!(events[0], phone::Event::Connected(..)),
            "{events:?}"
        );
        assert!(events.contains(&phone::Event::Controls(vec![])));
        assert_eq!(
            events.last(),
            Some(&phone::Event::Disconnected),
            "{events:?}"
        );
    }
}

#[test]
fn a_wrong_key_never_connects() {
    let phone = Phone::open(vec![KEY], "127.0.0.1:0", None).unwrap();
    let at = phone.address().unwrap();
    let end = Instant::now() + Duration::from_secs(2);
    pc::run(only([4; 32], at), Vec::new, |event| {
        assert!(event.is_none());
        if Instant::now() > end {
            Next::Stop
        } else {
            Next::Go
        }
    })
    .unwrap();
    assert_eq!(phone.next_event(Duration::ZERO), None);
}

/// Who connected, in this order, until `stop` says so.
fn visit(looks: impl Fn(bool) -> Vec<Look>, stop: impl Fn(&[Key]) -> bool) -> Vec<Key> {
    let (mut keys, end) = (vec![], Instant::now() + Duration::from_secs(5));
    pc::run(looks, Vec::new, |event| {
        if let Some(Event::Connected(_, key)) = event {
            keys.push(key);
        } else if event.is_none() && stop(&keys) || Instant::now() > end {
            return Next::Stop;
        }
        Next::Go
    })
    .unwrap();
    keys
}

#[test]
fn each_phone_has_its_own_key() {
    let phone = Phone::open(vec![[8; 32], KEY], "127.0.0.1:0", None).unwrap();
    let at = phone.address().unwrap();
    // Two wrong keys first, so their answers must not get in the way.
    let looks = |connected| match connected {
        true => vec![],
        false => [[1; 32], [2; 32], KEY]
            .map(|key| Look { key, at: vec![at] })
            .into(),
    };
    assert_eq!(visit(looks, |k| !k.is_empty()), [KEY]);
    let event = phone.next_event(Duration::from_secs(1));
    assert!(matches!(event, Some(phone::Event::Connected(_, Some(1)))));
}

#[test]
fn a_phone_that_is_being_paired_takes_over() {
    let open = |key| Phone::open(vec![key], "127.0.0.1:0", None).unwrap();
    let (old, new) = (open(KEY), open([9; 32]));
    let look = |key, phone: &Phone| {
        let at = vec![phone.address().unwrap()];
        vec![Look { key, at }]
    };
    let keys = visit(
        |connected| match connected {
            true => look([9; 32], &new),
            false => look(KEY, &old),
        },
        |k| k.len() > 1,
    );
    assert_eq!(keys[..2], [KEY, [9; 32]]);
    let events: Vec<_> =
        std::iter::from_fn(|| old.next_event(Duration::from_millis(300))).collect();
    assert_eq!(events.last(), Some(&phone::Event::Disconnected));
}

/// As when the cable starts to work while the phone sends over Wi-Fi.
#[test]
fn a_phone_moves_to_another_way() {
    let phone = Phone::open(vec![KEY], "127.0.0.1:0", None).unwrap();
    let at = phone.address().unwrap();
    let moved = Cell::new(false);
    let looks = |streams: bool| match streams && moved.replace(true) {
        true => vec![],
        false => vec![Look {
            key: KEY,
            at: vec![at],
        }],
    };
    assert_eq!(visit(looks, |k| k.len() > 1), [KEY, KEY]);
    let events: Vec<_> =
        std::iter::from_fn(|| phone.next_event(Duration::from_millis(300))).collect();
    let connected = |e: &&phone::Event| matches!(e, phone::Event::Connected(..));
    assert_eq!(events.iter().filter(connected).count(), 2);
}

#[test]
fn an_unpaired_pc_meets_the_phone_only_on_its_cable() {
    let here = Cable(Ipv4Addr::LOCALHOST, 24);
    let elsewhere = Cable(Ipv4Addr::new(192, 168, 42, 129), 24);
    for (cable, meets) in [(None, false), (Some(elsewhere), false), (Some(here), true)] {
        let phone = Phone::open(vec![KEY], "127.0.0.1:0", cable).unwrap();
        let at = phone.address().unwrap();
        let (start, mut met, mut frames) = (Instant::now(), false, 0);
        pc::run(only(CABLE_KEY, at), Vec::new, |event| {
            phone.send(&content(1, 100), 0, true, false);
            met |= matches!(event, Some(Event::Connected(..)));
            frames += matches!(event, Some(Event::Frame { .. })) as u32;
            match start.elapsed() > Duration::from_millis(1200) {
                true => Next::Stop,
                false => Next::Go,
            }
        })
        .unwrap();
        assert_eq!((met, frames), (meets, 0), "{cable:?}");
        let event = phone.next_event(Duration::ZERO);
        assert_eq!(
            matches!(event, Some(phone::Event::Connected(_, None))),
            meets
        );
    }
}
