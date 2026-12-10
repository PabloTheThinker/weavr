//! The audio thread: a 10 ms clock that pulls each source's ring (through a
//! drift corrector), runs the mixer, feeds every output pipeline its buses
//! and plays the monitor bus on the listen-back device.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use parking_lot::{Mutex, RwLock};

use super::drift::{DriftCorrector, DriftParams};
use super::mixer::{MonitorMode, Mixer};
use super::monitor::MonitorOut;
use super::{BLOCK_FRAMES, CHANNELS, SAMPLE_RATE};
use crate::capture::SharedSources;
use crate::engine::{MeterSnapshot, Snapshot};
use crate::model::SourceId;
use crate::output::SharedOutputs;

pub fn audio_thread(
    snapshot: Arc<RwLock<Snapshot>>,
    sources: SharedSources,
    outputs: SharedOutputs,
    meters: Arc<Mutex<MeterSnapshot>>,
    stop: Arc<AtomicBool>,
) {
    let mut mixer = Mixer::new();
    let mut drift: HashMap<SourceId, DriftCorrector> = HashMap::new();
    let mut monitor: Option<MonitorOut> = None;
    // Opening a device (device-monitor scan + state change) can take a few
    // hundred ms, so it happens on a helper thread, never on this clock.
    let mut opening: Option<(Option<String>, mpsc::Receiver<anyhow::Result<MonitorOut>>)> = None;
    let mut monitor_retry = Instant::now();
    let block = Duration::from_secs_f64(BLOCK_FRAMES as f64 / SAMPLE_RATE as f64);
    let n = BLOCK_FRAMES * CHANNELS;
    let mut next = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let snap = snapshot.read().clone();
        let cfg = &snap.project.audio;
        let mut inputs = HashMap::new();
        {
            let map = sources.read();
            for ch in &cfg.channels {
                let Some(ring) = map.get(&ch.source).and_then(|r| r.audio.clone()) else { continue };
                let mut ring = ring.lock();
                let block = if cfg.drift_correction {
                    drift.entry(ch.source).or_insert_with(|| DriftCorrector::new(BLOCK_FRAMES, DriftParams::default())).pull(&mut ring)
                } else {
                    ring.pop_exact(n)
                };
                if let Some(v) = block {
                    inputs.insert(ch.source, v);
                }
            }
        }
        drift.retain(|k, _| cfg.drift_correction && cfg.channels.iter().any(|c| c.source == *k));
        let out = mixer.mix(cfg, snap.project.active_scene, &inputs, BLOCK_FRAMES, SAMPLE_RATE as f32);
        for p in outputs.read().iter().flatten() {
            p.push_audio_mix(&out);
        }

        // Listen-back: open the device while any channel is monitored.
        let want_monitor = cfg.channels.iter().any(|c| c.monitor != MonitorMode::Off);
        let dev = snap.settings.monitor.device.clone();
        if want_monitor {
            if monitor.as_ref().map(|m| m.device != dev).unwrap_or(false) {
                monitor = None;
            }
            if opening.as_ref().map(|(d, _)| *d != dev).unwrap_or(false) {
                opening = None; // device changed while opening; the old result is dropped
            }
            if monitor.is_none() && opening.is_none() && Instant::now() >= monitor_retry {
                let (tx, rx) = mpsc::channel();
                let d = dev.clone();
                std::thread::Builder::new()
                    .name("weavr-monitor-open".into())
                    .spawn(move || {
                        let _ = tx.send(MonitorOut::open(d.as_deref()));
                    })
                    .ok();
                opening = Some((dev.clone(), rx));
            }
            if let Some((_, rx)) = &opening {
                match rx.try_recv() {
                    Ok(Ok(m)) => {
                        monitor = Some(m);
                        opening = None;
                    }
                    Ok(Err(e)) => {
                        tracing::warn!("monitor output: {e:#}");
                        monitor_retry = Instant::now() + Duration::from_secs(5);
                        opening = None;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => opening = None,
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
            if let Some(m) = monitor.as_mut() {
                m.push(&out.monitor, snap.settings.monitor.gain_db);
                if let Some(e) = m.failed() {
                    tracing::warn!("monitor output failed: {e}");
                    monitor = None;
                    monitor_retry = Instant::now() + Duration::from_secs(5);
                }
            }
        } else {
            monitor = None;
            opening = None;
        }

        {
            let mut m = meters.lock();
            m.channels = mixer.meters.clone();
            m.master = mixer.master_meter;
            m.tracks = mixer.track_meters;
            m.vod = mixer.vod_meter;
            m.readouts = mixer.readouts.clone();
            m.drift_ppm = drift.iter().map(|(k, d)| (*k, d.ppm())).collect();
        }
        next += block;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else if now - next > block * 5 {
            next = now;
        }
    }
}
