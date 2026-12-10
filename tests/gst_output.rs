//! Exercises the real GStreamer output graph headlessly: x264 + AAC encode,
//! tee into an MKV recording branch (remuxed to MP4 on stop) and an RTMP
//! branch whose failure must be reported without killing the recording.
//! Skips when the needed plugins are not installed.

use gstreamer::prelude::*;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use weavr::config::{EncoderPref, Settings};
use weavr::model::Canvas;
use weavr::output::{BranchKind, OutputEvent, OutputPipeline};
use weavr::render::ReadFrame;

fn have(el: &str) -> bool {
    gstreamer::ElementFactory::find(el).is_some()
}

#[test]
fn record_remux_and_rtmp_failure() {
    gstreamer::init().unwrap();
    let needed =
        ["appsrc", "x264enc", "h264parse", "matroskamux", "matroskademux", "mp4mux", "flvmux", "rtmp2sink", "aacparse", "tee", "videoconvert", "audioconvert"];
    let missing: Vec<_> = needed.iter().filter(|e| !have(e)).collect();
    if !missing.is_empty() || weavr::output::encoder::choose_audio_encoder().is_none() {
        eprintln!("missing GStreamer elements {missing:?}; skipping");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::default();
    settings.video.short_side = 360; // 640x360 keeps the test fast
    settings.video.fps = 30;
    settings.encoder.encoder = EncoderPref::X264;
    settings.encoder.video_bitrate_kbps = 800;
    let (tx, rx) = mpsc::channel();
    let p = OutputPipeline::new(Canvas::Landscape, &settings, tx).expect("pipeline");
    let (w, h) = p.size();
    assert_eq!((w, h), (640, 360));

    let mkv = dir.path().join("rec.mkv");
    let remux = std::env::var_os("WEAVR_TEST_KEEP_MKV").is_none();
    let rec = p.add_branch(BranchKind::Recording { path: mkv.clone(), remux_to_mp4: remux, encoder: None }, None).unwrap();
    let rtmp = p.add_branch(BranchKind::Rtmp { destination: uuid::Uuid::new_v4() }, Some("rtmp://127.0.0.1:9/live/test")).unwrap();

    // ~2 s of moving gradient + a 440 Hz tone, paced in real time.
    let start = Instant::now();
    let mut rtmp_failed = false;
    for i in 0..60u32 {
        let mut data = vec![0u8; (w * h * 4) as usize];
        for (j, px) in data.chunks_mut(4).enumerate() {
            let x = (j as u32 % w + i * 4) % 256;
            px.copy_from_slice(&[x as u8, 80, 255 - x as u8, 255]);
        }
        p.push_video(ReadFrame { canvas: Canvas::Landscape, width: w, height: h, data });
        let audio: Vec<f32> = (0..1600)
            .flat_map(|k| {
                let t = (i * 1600 + k) as f32 / 48000.0;
                let v = 0.2 * (t * 440.0 * std::f32::consts::TAU).sin();
                [v, v]
            })
            .collect();
        p.push_audio(&audio);
        while let Ok(ev) = rx.try_recv() {
            if let OutputEvent::BranchFailed { branch, .. } = ev {
                assert_eq!(branch, rtmp, "only the RTMP branch may fail");
                p.remove_branch(&branch);
                rtmp_failed = true;
            }
        }
        let next = start + Duration::from_millis(33 * (i as u64 + 1));
        if let Some(d) = next.checked_duration_since(Instant::now()) {
            std::thread::sleep(d);
        }
    }
    assert!(p.frames_pushed.load(std::sync::atomic::Ordering::Relaxed) > 50);
    assert!(rtmp_failed, "connection refused should surface as BranchFailed");

    p.remove_branch(&rec);
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut saved = None;
    while Instant::now() < deadline && saved.is_none() {
        if let Ok(ev) = rx.recv_timeout(Duration::from_millis(200)) {
            eprintln!("event: {ev:?}");
            match ev {
                OutputEvent::RecordingSaved { path } => saved = Some(path),
                OutputEvent::RemuxFailed { error, .. } => panic!("remux failed: {error}"),
                _ => {}
            }
        }
    }
    let mp4 = saved.expect("recording saved");
    if !remux {
        let keep = std::env::temp_dir().join("weavr-test.mkv");
        std::fs::copy(&mp4, &keep).unwrap();
        eprintln!("kept {}", keep.display());
        return;
    }
    assert_eq!(mp4.extension().unwrap(), "mp4");
    let size = std::fs::metadata(&mp4).unwrap().len();
    assert!(size > 20_000, "mp4 too small: {size}");
    assert!(!mkv.exists(), "mkv removed after successful remux");
    // The MP4 must demux and decode end to end.
    let check = gstreamer::parse::launch(&format!("filesrc location={} ! decodebin ! fakesink", mp4.display())).unwrap();
    check.set_state(gstreamer::State::Playing).unwrap();
    let bus = check.bus().unwrap();
    let msg =
        bus.timed_pop_filtered(gstreamer::ClockTime::from_seconds(20), &[gstreamer::MessageType::Eos, gstreamer::MessageType::Error]).expect("decode finished");
    assert_eq!(msg.type_(), gstreamer::MessageType::Eos, "mp4 decodes cleanly: {msg:?}");
    let _ = check.set_state(gstreamer::State::Null);
    assert!(!p.has_branches());
    p.shutdown();
    eprintln!("recorded {} bytes to {}", size, mp4.display());
}

/// Push `n` frames of moving gradient + tone in real time.
#[allow(dead_code)]
pub fn feed(p: &OutputPipeline, n: u32, mut on_tick: impl FnMut(u32)) {
    let (w, h) = p.size();
    let start = Instant::now();
    for i in 0..n {
        let mut data = vec![0u8; (w * h * 4) as usize];
        for (j, px) in data.chunks_mut(4).enumerate() {
            let x = (j as u32 % w + i * 4) % 256;
            px.copy_from_slice(&[x as u8, 80, 255 - x as u8, 255]);
        }
        p.push_video(ReadFrame { canvas: p.canvas, width: w, height: h, data });
        let audio: Vec<f32> = (0..1600)
            .flat_map(|k| {
                let t = (i * 1600 + k) as f32 / 48000.0;
                let v = 0.2 * (t * 440.0 * std::f32::consts::TAU).sin();
                [v, v]
            })
            .collect();
        p.push_audio(&audio);
        on_tick(i);
        let next = start + Duration::from_millis(33 * (i as u64 + 1));
        if let Some(d) = next.checked_duration_since(Instant::now()) {
            std::thread::sleep(d);
        }
    }
}

fn small_settings() -> Settings {
    let mut settings = Settings::default();
    settings.video.short_side = 360;
    settings.video.fps = 30;
    settings.encoder.encoder = EncoderPref::X264;
    settings.encoder.video_bitrate_kbps = 800;
    settings
}

fn wait_saved(rx: &mpsc::Receiver<OutputEvent>) -> std::path::PathBuf {
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if let Ok(ev) = rx.recv_timeout(Duration::from_millis(200)) {
            eprintln!("event: {ev:?}");
            match ev {
                OutputEvent::RecordingSaved { path } => return path,
                OutputEvent::RemuxFailed { error, .. } => panic!("remux failed: {error}"),
                _ => {}
            }
        }
    }
    panic!("recording not saved in time");
}

fn ffprobe_streams(path: &std::path::Path) -> Option<String> {
    let out = std::process::Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "stream=codec_name,codec_type", "-of", "csv=p=0"])
        .arg(path)
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

/// A HEVC recording gets its own encoder from the raw tee while the canvas'
/// H.264 encode keeps running; the MP4 remux handles H.265.
#[test]
fn hevc_recording_with_own_encoder() {
    gstreamer::init().unwrap();
    if !["x264enc", "x265enc", "h265parse", "matroskamux", "mp4mux"].iter().all(|e| have(e)) || weavr::output::encoder::choose_audio_encoder().is_none() {
        eprintln!("missing elements; skipping");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut settings = small_settings();
    settings.encoder.recording_codec = weavr::output::encoder::VideoCodec::Hevc;
    let re = weavr::output::RecordingEncoder::from_settings(&settings).expect("own encoder");
    assert_eq!(re.encoder.factory(), "x265enc");
    let (tx, rx) = mpsc::channel();
    let p = OutputPipeline::new(Canvas::Landscape, &settings, tx).unwrap();
    let mkv = dir.path().join("hevc.mkv");
    let rec = p.add_branch(BranchKind::Recording { path: mkv, remux_to_mp4: true, encoder: Some(re) }, None).unwrap();
    assert_eq!(p.encoders().len(), 2, "shared H.264 + own HEVC encoder");
    feed(&p, 60, |_| {});
    p.remove_branch(&rec);
    let mp4 = wait_saved(&rx);
    assert_eq!(mp4.extension().unwrap(), "mp4");
    if let Some(s) = ffprobe_streams(&mp4) {
        eprintln!("streams: {s}");
        assert!(s.contains("hevc"), "{s}");
        assert!(s.contains("aac"), "{s}");
    }
    p.shutdown();
}

/// A destination that cannot connect is retried with backoff and finally
/// marked failed, while the recording on the same canvas keeps running.
#[test]
fn rtmp_reconnect_does_not_disturb_recording() {
    use weavr::config::Destination;
    use weavr::output::{OutputManager, StreamState};
    gstreamer::init().unwrap();
    if !["x264enc", "matroskamux", "flvmux", "rtmp2sink"].iter().all(|e| have(e)) || weavr::output::encoder::choose_audio_encoder().is_none() {
        eprintln!("missing elements; skipping");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut settings = small_settings();
    settings.recording.folder = dir.path().to_path_buf();
    settings.recording.format = weavr::config::RecordingFormat::Mkv;
    settings.reconnect.max_retries = 2;
    settings.reconnect.base_delay_s = 1;
    settings.reconnect.max_delay_s = 1;
    let mut m = OutputManager::new();
    m.start_recording(&settings).unwrap();
    let dest = Destination::new("Nowhere", "rtmp://127.0.0.1:9/live", Canvas::Landscape);
    m.start_stream(&dest, "key", &settings).unwrap();
    let p = m.pipelines.read()[0].clone().unwrap();
    let mut saw_reconnecting = false;
    let mut notes_all = Vec::new();
    let mut failed_at = None;
    feed(&p, 150, |i| {
        notes_all.extend(m.poll());
        match m.stream_state(dest.id) {
            Some(StreamState::Reconnecting { .. }) => {
                saw_reconnecting = true;
                assert!(m.is_streaming(dest.id), "still counts as streaming while it waits");
            }
            Some(StreamState::Failed { .. }) if failed_at.is_none() => failed_at = Some(i),
            _ => {}
        }
        assert!(m.is_recording(), "recording must survive the RTMP drops");
    });
    eprintln!("notes: {notes_all:#?}");
    assert!(saw_reconnecting);
    assert!(failed_at.is_some(), "gives up after max_retries");
    assert_eq!(notes_all.iter().filter(|n| n.contains("Reconnecting in")).count(), 2);
    assert!(notes_all.iter().any(|n| n.contains("gave up")));
    assert!(!m.any_streaming());
    assert!(m.is_recording());
    m.stop_recording();
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut saved = false;
    while Instant::now() < deadline && !saved {
        saved = m.poll().iter().any(|n| n.starts_with("Recording saved"));
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(saved);
    m.shutdown();
}

/// The replay buffer taps the shared encode; a clip is muxed from memory
/// while recording keeps running, and stopping it releases the encoder.
#[test]
fn replay_buffer_saves_clip() {
    use weavr::output::OutputManager;
    gstreamer::init().unwrap();
    if !["x264enc", "matroskamux", "matroskademux", "mp4mux", "appsink"].iter().all(|e| have(e)) || weavr::output::encoder::choose_audio_encoder().is_none() {
        eprintln!("missing elements; skipping");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut settings = small_settings();
    settings.recording.folder = dir.path().to_path_buf();
    settings.recording.format = weavr::config::RecordingFormat::Mkv;
    settings.encoder.keyframe_interval_s = 1;
    settings.replay.seconds = 10;
    let mut m = OutputManager::new();
    assert!(m.save_clip(&settings).is_err(), "no clip while the buffer is off");
    m.start_replay(&settings).unwrap();
    assert!(m.replay_active());
    m.start_recording(&settings).unwrap();
    let p = m.pipelines.read()[0].clone().unwrap();
    feed(&p, 120, |_| {
        m.poll();
    });
    let held = m.replay_buffered();
    assert_eq!(held.len(), 1);
    assert!(held[0].1 >= Duration::from_secs(2), "buffered {:?}", held[0].1);
    let paths = m.save_clip(&settings).unwrap();
    assert_eq!(paths.len(), 1);
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut notes = Vec::new();
    while Instant::now() < deadline && !notes.iter().any(|n: &String| n.starts_with("Clip")) {
        notes.extend(m.poll());
        std::thread::sleep(Duration::from_millis(100));
    }
    eprintln!("notes: {notes:?}");
    assert!(notes.iter().any(|n| n.starts_with("Clip saved")), "{notes:?}");
    let clip = &paths[0];
    assert!(clip.file_name().unwrap().to_string_lossy().starts_with("Weavr Clip "));
    assert!(std::fs::metadata(clip).unwrap().len() > 10_000);
    // A valid, seekable Matroska file with H.264 + AAC remuxes cleanly.
    let mp4 = weavr::output::pipeline::remux_mkv_to_mp4(clip).expect("clip is a valid MKV");
    assert!(std::fs::metadata(&mp4).unwrap().len() > 10_000);
    if let Some(s) = ffprobe_streams(clip) {
        assert!(s.contains("h264") && s.contains("aac"), "{s}");
    }
    assert!(m.is_recording(), "clip saving does not touch the recording");
    m.stop_replay();
    assert!(!m.replay_active());
    m.stop_recording();
    m.shutdown();
}

/// (video streams, audio streams, chapter titles) of a Matroska file.
fn inspect_mkv(path: &std::path::Path) -> (usize, usize, Vec<String>) {
    use std::sync::{Arc, Mutex};
    let p = gstreamer::Pipeline::new();
    let src = gstreamer::ElementFactory::make("filesrc").property("location", path.to_string_lossy().to_string()).build().unwrap();
    let demux = gstreamer::ElementFactory::make("matroskademux").build().unwrap();
    p.add_many([&src, &demux]).unwrap();
    src.link(&demux).unwrap();
    let counts = Arc::new(Mutex::new((0usize, 0usize)));
    let toc_titles = Arc::new(Mutex::new(Vec::<String>::new()));
    let (pw, c2, t2) = (p.downgrade(), counts.clone(), toc_titles.clone());
    demux.connect_pad_added(move |_, pad| {
        let t3 = t2.clone();
        pad.add_probe(gstreamer::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
            if let Some(gstreamer::PadProbeData::Event(ev)) = &info.data {
                if let gstreamer::EventView::Toc(t) = ev.view() {
                    let (toc, _) = t.toc();
                    let mut v = t3.lock().unwrap();
                    if v.is_empty() {
                        for e in toc.entries() {
                            for ch in e.sub_entries() {
                                if let Some(t) = ch.tags().and_then(|tags| tags.get::<gstreamer::tags::Title>().map(|t| t.get().to_string())) {
                                    v.push(t);
                                }
                            }
                        }
                    }
                }
            }
            gstreamer::PadProbeReturn::Ok
        });
        let Some(p) = pw.upgrade() else { return };
        let name = pad.name();
        let mut c = c2.lock().unwrap();
        if name.starts_with("video") {
            c.0 += 1;
        } else if name.starts_with("audio") {
            c.1 += 1;
        }
        let sink = gstreamer::ElementFactory::make("fakesink").property("sync", false).build().unwrap();
        p.add(&sink).unwrap();
        sink.sync_state_with_parent().unwrap();
        pad.link(&sink.static_pad("sink").unwrap()).unwrap();
    });
    p.set_state(gstreamer::State::Playing).unwrap();
    let bus = p.bus().unwrap();
    let mut titles = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        let Some(msg) = bus.timed_pop(gstreamer::ClockTime::from_mseconds(200)) else { continue };
        match msg.view() {
            gstreamer::MessageView::Toc(t) if titles.is_empty() => {
                let (toc, _) = t.toc();
                for e in toc.entries() {
                    for ch in e.sub_entries() {
                        if let Some(tags) = ch.tags() {
                            if let Some(t) = tags.get::<gstreamer::tags::Title>() {
                                titles.push(t.get().to_string());
                            }
                        }
                    }
                }
            }
            gstreamer::MessageView::Eos(_) => break,
            gstreamer::MessageView::Error(e) => panic!("demux {}: {}", path.display(), e.error()),
            _ => {}
        }
    }
    let _ = p.set_state(gstreamer::State::Null);
    let c = *counts.lock().unwrap();
    if titles.is_empty() {
        titles = toc_titles.lock().unwrap().clone();
    }
    (c.0, c.1, titles)
}

/// Multitrack: Master + tracks 1, 2 + VOD become four AAC tracks in one MKV;
/// chapter markers land in the Matroska TOC and a sidecar file.
#[test]
fn multitrack_recording_with_chapters() {
    use weavr::audio::mixer::MixOutput;
    gstreamer::init().unwrap();
    if !["x264enc", "matroskamux", "matroskademux", "fakesink"].iter().all(|e| have(e)) || weavr::output::encoder::choose_audio_encoder().is_none() {
        eprintln!("missing elements; skipping");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut settings = small_settings();
    settings.multitrack.enabled = true;
    settings.multitrack.tracks = [true, true, false, false, false, false];
    settings.multitrack.vod = true;
    let (tx, rx) = mpsc::channel();
    let p = OutputPipeline::new(Canvas::Landscape, &settings, tx).unwrap();
    assert_eq!(p.buses().len(), 4);
    let mkv = dir.path().join("multi.mkv");
    let rec = p.add_branch(BranchKind::Recording { path: mkv.clone(), remux_to_mp4: false, encoder: None }, None).unwrap();
    let (w, h) = p.size();
    let start = Instant::now();
    for i in 0..80u32 {
        let mut data = vec![0u8; (w * h * 4) as usize];
        for (j, px) in data.chunks_mut(4).enumerate() {
            let x = (j as u32 % w + i * 4) % 256;
            px.copy_from_slice(&[x as u8, 80, 255 - x as u8, 255]);
        }
        p.push_video(ReadFrame { canvas: Canvas::Landscape, width: w, height: h, data });
        let tone = |hz: f32| -> Vec<f32> {
            (0..1600)
                .flat_map(|k| {
                    let t = (i * 1600 + k) as f32 / 48000.0;
                    let v = 0.2 * (t * hz * std::f32::consts::TAU).sin();
                    [v, v]
                })
                .collect()
        };
        let mix = MixOutput { master: tone(440.0), tracks: std::array::from_fn(|t| tone(220.0 * (t + 1) as f32)), vod: tone(330.0), monitor: vec![] };
        p.push_audio_mix(&mix);
        // Markers closer than 1 s collapse, so keep them apart.
        if i == 35 {
            assert_eq!(p.add_chapter("Gameplay"), 1);
        }
        if i == 70 {
            p.add_chapter("Q&A");
        }
        let next = start + Duration::from_millis(33 * (i as u64 + 1));
        if let Some(d) = next.checked_duration_since(Instant::now()) {
            std::thread::sleep(d);
        }
    }
    p.remove_branch(&rec);
    let saved = wait_saved(&rx);
    assert_eq!(saved, mkv);
    let side = mkv.with_extension("chapters.txt");
    let meta = std::fs::read_to_string(&side).expect("chapters sidecar");
    assert!(meta.contains("title=Start") && meta.contains("title=Gameplay") && meta.contains("title=Q&A"), "{meta}");
    let (v, a, titles) = inspect_mkv(&mkv);
    eprintln!("streams: {v} video, {a} audio; chapters {titles:?}");
    assert_eq!((v, a), (1, 4), "video + Master, Track 1, Track 2, VOD");
    assert_eq!(titles, vec!["Start", "Gameplay", "Q&A"]);
    p.shutdown();
}

/// The replay tap sees both encoded streams, in one timestamp domain.
#[test]
fn replay_tap_collects_audio_and_video() {
    use weavr::output::replay::ReplayTap;
    gstreamer::init().unwrap();
    if !["x264enc", "appsink"].iter().all(|e| have(e)) || weavr::output::encoder::choose_audio_encoder().is_none() {
        eprintln!("missing elements; skipping");
        return;
    }
    let (tx, _rx) = mpsc::channel();
    let p = OutputPipeline::new(Canvas::Landscape, &small_settings(), tx).unwrap();
    let tap = ReplayTap::new(Canvas::Landscape, 10);
    let id = p.add_replay_branch(&tap).unwrap();
    feed(&p, 60, |_| {});
    let snap = tap.ring.lock().snapshot(Duration::from_secs(10));
    let (v, a): (Vec<_>, Vec<_>) = snap.iter().partition(|p| p.video);
    let span = |x: &[&weavr::output::replay::Packet<gstreamer::Buffer>]| (x.first().map(|p| p.pts_ns), x.last().map(|p| p.pts_ns));
    eprintln!("video {} {:?}, audio {} {:?}", v.len(), span(&v), a.len(), span(&a));
    assert!(v.len() > 30, "video packets");
    assert!(a.len() > 50, "audio packets");
    assert!(tap.video_caps.lock().is_some() && tap.audio_caps.lock().is_some());
    p.remove_branch(&id);
    p.shutdown();
}

/// Frames read back from the GPU arrive in bursts (several at the same
/// instant). The recording must still remux to MP4 with strictly increasing
/// video timestamps (regression: "Buffer has no PTS" and a 0-byte .mp4).
#[test]
fn bursty_frames_remux_with_monotonic_pts() {
    gstreamer::init().unwrap();
    if !have("x264enc") || !have("mp4mux") || weavr::output::encoder::choose_audio_encoder().is_none() {
        eprintln!("missing elements; skipping");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::channel();
    let p = OutputPipeline::new(Canvas::Landscape, &small_settings(), tx).expect("pipeline");
    let (w, h) = p.size();
    let mkv = dir.path().join("burst.mkv");
    let rec = p.add_branch(BranchKind::Recording { path: mkv.clone(), remux_to_mp4: true, encoder: None }, None).unwrap();
    let start = Instant::now();
    for burst in 0..16u32 {
        for k in 0..4u32 {
            let i = burst * 4 + k;
            let data: Vec<u8> = (0..w * h).flat_map(|j| [((j % w + i * 4) % 256) as u8, 80, 40, 255]).collect();
            p.push_video(ReadFrame { canvas: Canvas::Landscape, width: w, height: h, data });
            let audio: Vec<f32> = (0..1600)
                .flat_map(|n| {
                    let v = 0.2 * ((i * 1600 + n) as f32 / 48000.0 * 2765.0).sin();
                    [v, v]
                })
                .collect();
            p.push_audio(&audio);
        }
        let next = start + Duration::from_millis(133 * (burst as u64 + 1));
        if let Some(d) = next.checked_duration_since(Instant::now()) {
            std::thread::sleep(d);
        }
    }
    p.remove_branch(&rec);
    let mp4 = wait_saved(&rx);
    assert_eq!(mp4.extension().unwrap(), "mp4");
    assert!(std::fs::metadata(&mp4).unwrap().len() > 10_000);
    let Ok(out) = std::process::Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "frame=pts_time", "-of", "csv=p=0"])
        .arg(&mp4)
        .output()
    else {
        eprintln!("no ffprobe; skipping the PTS check");
        p.shutdown();
        return;
    };
    let pts: Vec<f64> = String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.trim().trim_end_matches(',').parse().ok()).collect();
    assert!(pts.len() > 40, "decoded {} frames", pts.len());
    assert!(pts.windows(2).all(|w| w[1] > w[0]), "video PTS strictly increasing: {pts:?}");
    p.shutdown();
}
