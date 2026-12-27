//! Measures real delay: from light leaving the monitor to a frame arriving from a webcam.
//!
//!   bench list                                   webcams that can be tested
//!   bench cam "DroidCam Video" [--seconds 60] [--size 1920x1080] [--fps 60]
//!   bench obs [--seconds 60] [--small]           PhoneCam, up to the moment OBS draws it
//!   bench selftest                               films its own window; needs no phone
//!
//! ponytail: other webcams are read through ffmpeg, which must be on PATH. It adds a little delay,
//! the same for every app compared; `selftest` shows an upper limit for it.

use phonecam_desktop::delay::{GRAB_H, GRAB_W, SMALL, Source, measure, our_video};
use phonecam_desktop::{Res, stats::qpc};
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::channel;
use std::time::Duration;

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let option = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        args.get(at + 1).cloned()
    };
    let seconds =
        |default: u64| -> Res<u64> { Ok(option("--seconds").map_or(Ok(default), |s| s.parse())?) };
    match (args.first().map(String::as_str), args.get(1)) {
        (Some("list"), _) => {
            Command::new("ffmpeg")
                .args([
                    "-hide_banner",
                    "-list_devices",
                    "true",
                    "-f",
                    "dshow",
                    "-i",
                    "x",
                ])
                .status()?;
            Ok(())
        }
        (Some("cam"), Some(name)) => {
            let mut input: Vec<String> =
                ["-f", "dshow", "-rtbufsize", "64M"].map(Into::into).into();
            for (ours, theirs) in [("--size", "-video_size"), ("--fps", "-framerate")] {
                if let Some(value) = option(ours) {
                    input.extend([theirs.into(), value]);
                }
            }
            input.extend(["-i".into(), format!("video={name}")]);
            let source = webcam(input, seconds(60)?)?;
            measure(name, source, seconds(60)?, true, print).map(drop)
        }
        (Some("selftest"), _) => {
            // Desktop capture of our own window's area only; gdigrab returns stale pictures.
            let (w, h) = SMALL;
            let grab = format!(
                "ddagrab=framerate=60:video_size={w}x{h}:offset_x=0:offset_y=0:draw_mouse=0,hwdownload,format=bgra"
            );
            let input = ["-f".into(), "lavfi".into(), "-i".into(), grab].into();
            measure(
                "this window",
                webcam(input, seconds(5)?)?,
                seconds(5)?,
                false,
                print,
            )
            .map(drop)
        }
        (Some("obs"), _) => {
            let fullscreen = !args.iter().any(|a| a == "--small");
            let source = our_video()?;
            measure("PhoneCam in OBS", source, seconds(60)?, fullscreen, print).map(drop)
        }
        _ => Err("usage: bench list | cam <name> | obs | selftest".into()),
    }
}

fn print(line: String) {
    println!("{line}");
}

struct Ffmpeg(Child);

impl Drop for Ffmpeg {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn webcam(input: Vec<String>, seconds: u64) -> Res<Source> {
    let mut ffmpeg = Ffmpeg(
        Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-nostdin"])
            .args(["-fflags", "nobuffer", "-flags", "low_delay"])
            .args(["-probesize", "32", "-analyzeduration", "0"])
            .args(input)
            .args(["-an", "-fps_mode", "passthrough", "-vf"])
            .arg(format!(
                "scale={GRAB_W}:{GRAB_H}:force_original_aspect_ratio=decrease:flags=area,\
                 pad={GRAB_W}:{GRAB_H}:(ow-iw)/2:(oh-ih)/2,format=gray,setpts=N"
            ))
            .args(["-f", "rawvideo", "-flush_packets", "1", "-"])
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("can't start ffmpeg: {e}"))?,
    );
    let video = ffmpeg.0.stdout.take().unwrap();
    // A webcam that never sends a frame would block a read for ever, so another thread reads.
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let (mut video, mut frame) = (video, vec![0; GRAB_W * GRAB_H]);
        while video.read_exact(&mut frame).is_ok() && tx.send((qpc(), frame.clone())).is_ok() {}
    });
    let patience = Duration::from_secs(seconds.min(5) + 5);
    Ok(Box::new(move |out| {
        let _keep = &ffmpeg;
        let (arrived, frame) = rx.recv_timeout(patience)?;
        out.copy_from_slice(&frame);
        Ok(arrived)
    }))
}
