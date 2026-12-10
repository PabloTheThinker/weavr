//! Encoder selection and tuning.
//!
//! GStreamer renamed the NVENC elements in 1.26: the CUDA-mode
//! `nvcuda{h264,h265}enc` implementations became `nv{h264,h265}enc` and the
//! old "classic" elements were removed. `nvautogpu{h264,h265}enc` (1.24+) picks
//! a GPU on its own. Weavr probes every name in a version-dependent order and
//! uses the first one that exists *and* reaches READY (which opens CUDA), so a
//! broken driver falls back to the CPU encoder instead of failing at Go Live.
//!
//! Property names differ between the classic and CUDA-mode elements
//! (`rc-mode`/`rate-control`, `bframes`/`b-frames`, preset `hq`/`p5`). Every
//! property is therefore given as a list of candidate (name, value) pairs; the
//! first one the element accepts wins (see [`apply_properties`]).

use std::sync::OnceLock;

use gstreamer as gst;
use gstreamer::prelude::*;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::capture::gst_util::try_set;
use crate::config::{EncoderPref, EncoderPreset, EncoderSettings};

/// Codec of an encoded video stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VideoCodec {
    #[default]
    H264,
    /// H.265. Recording only: classic FLV/RTMP cannot carry it.
    Hevc,
}

impl VideoCodec {
    pub fn label(&self) -> &'static str {
        match self {
            VideoCodec::H264 => "H.264",
            VideoCodec::Hevc => "HEVC (H.265)",
        }
    }
    /// Parser element and the caps it should output for muxers.
    pub fn parser(&self) -> &'static str {
        match self {
            VideoCodec::H264 => "h264parse",
            VideoCodec::Hevc => "h265parse",
        }
    }
    pub fn parsed_caps(&self) -> &'static str {
        match self {
            VideoCodec::H264 => "video/x-h264,stream-format=avc,alignment=au",
            VideoCodec::Hevc => "video/x-h265,stream-format=hvc1,alignment=au",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VideoEncoder {
    /// `nvh264enc`. GStreamer >= 1.26: the CUDA-mode NVENC encoder.
    /// Older versions: the classic NVENC element.
    Nvh264,
    /// `nvcudah264enc`: CUDA-mode NVENC on GStreamer 1.22 – 1.24.
    NvCudaH264,
    /// `nvautogpuh264enc`: NVENC with automatic GPU selection (1.24+).
    NvAutoGpuH264,
    Nvh265,
    NvCudaH265,
    NvAutoGpuH265,
    X264,
    X265,
}

impl VideoEncoder {
    pub const ALL: [VideoEncoder; 8] = [
        VideoEncoder::Nvh264,
        VideoEncoder::NvCudaH264,
        VideoEncoder::NvAutoGpuH264,
        VideoEncoder::X264,
        VideoEncoder::Nvh265,
        VideoEncoder::NvCudaH265,
        VideoEncoder::NvAutoGpuH265,
        VideoEncoder::X265,
    ];

    pub fn factory(&self) -> &'static str {
        match self {
            VideoEncoder::Nvh264 => "nvh264enc",
            VideoEncoder::NvCudaH264 => "nvcudah264enc",
            VideoEncoder::NvAutoGpuH264 => "nvautogpuh264enc",
            VideoEncoder::Nvh265 => "nvh265enc",
            VideoEncoder::NvCudaH265 => "nvcudah265enc",
            VideoEncoder::NvAutoGpuH265 => "nvautogpuh265enc",
            VideoEncoder::X264 => "x264enc",
            VideoEncoder::X265 => "x265enc",
        }
    }
    pub fn codec(&self) -> VideoCodec {
        match self {
            VideoEncoder::Nvh264 | VideoEncoder::NvCudaH264 | VideoEncoder::NvAutoGpuH264 | VideoEncoder::X264 => VideoCodec::H264,
            _ => VideoCodec::Hevc,
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            VideoEncoder::Nvh264 | VideoEncoder::NvCudaH264 | VideoEncoder::NvAutoGpuH264 => "NVENC H.264",
            VideoEncoder::Nvh265 | VideoEncoder::NvCudaH265 | VideoEncoder::NvAutoGpuH265 => "NVENC HEVC",
            VideoEncoder::X264 => "x264 (CPU)",
            VideoEncoder::X265 => "x265 (CPU)",
        }
    }
    pub fn is_hardware(&self) -> bool {
        !matches!(self, VideoEncoder::X264 | VideoEncoder::X265)
    }
    fn software(codec: VideoCodec) -> VideoEncoder {
        match codec {
            VideoCodec::H264 => VideoEncoder::X264,
            VideoCodec::Hevc => VideoEncoder::X265,
        }
    }

    /// Element properties as candidate lists: for each setting, the first
    /// (name, value) the element accepts is used. `properties()[i][0]` is the
    /// preferred spelling.
    pub fn property_candidates(&self, s: &EncoderSettings, fps: u32) -> Vec<Vec<(&'static str, String)>> {
        let gop = (s.keyframe_interval_s * fps).max(1).to_string();
        let br = s.video_bitrate_kbps.to_string();
        let one = |k: &'static str, v: String| vec![(k, v)];
        if self.is_hardware() {
            let (p_new, p_old) = match s.preset {
                EncoderPreset::Quality => ("p6", "hq"),
                EncoderPreset::Balanced => ("p4", "default"),
                EncoderPreset::Performance => ("p2", "hp"),
            };
            vec![
                vec![("rate-control", "cbr".into()), ("rc-mode", "cbr".into())],
                one("bitrate", br),
                one("gop-size", gop),
                vec![("b-frames", "0".into()), ("bframes", "0".into())],
                vec![("preset", p_new.into()), ("preset", p_old.into())],
                // CUDA-mode tune; harmless when missing.
                one("tune", "high-quality".into()),
                one("zerolatency", "false".into()),
                // Repeat SPS/PPS so late RTMP joiners and clips can decode.
                one("repeat-sequence-header", "true".into()),
            ]
        } else {
            let speed = match s.preset {
                EncoderPreset::Quality => "fast",
                EncoderPreset::Balanced => "veryfast",
                EncoderPreset::Performance => "superfast",
            };
            match self {
                VideoEncoder::X265 => vec![
                    one("bitrate", br),
                    one("key-int-max", gop),
                    one("speed-preset", speed.into()),
                    one("tune", "zerolatency".into()),
                ],
                _ => vec![
                    one("bitrate", br),
                    one("key-int-max", gop),
                    one("bframes", "0".into()),
                    one("tune", "zerolatency".into()),
                    one("pass", "cbr".into()),
                    one("speed-preset", speed.into()),
                    one("vbv-buf-capacity", "1000".into()),
                ],
            }
        }
    }

    /// Preferred spelling of each property (for display and tests).
    pub fn properties(&self, s: &EncoderSettings, fps: u32) -> Vec<(&'static str, String)> {
        self.property_candidates(s, fps).into_iter().filter_map(|c| c.into_iter().next()).collect()
    }
}

/// Apply candidate property lists to an element; returns what was set.
pub fn apply_properties(el: &gst::Element, cands: &[Vec<(&'static str, String)>]) -> Vec<(&'static str, String)> {
    let mut set = Vec::new();
    for c in cands {
        if let Some((k, v)) = c.iter().find(|(k, v)| try_set(el, k, v)) {
            set.push((*k, v.clone()));
        }
    }
    set
}

/// (major, minor) of the running GStreamer.
pub fn gst_version() -> (u32, u32) {
    let (maj, min, _, _) = gst::version();
    (maj, min)
}

/// Hardware probe order for a codec on a given GStreamer version (pure).
pub fn nvenc_candidates(codec: VideoCodec, gst: (u32, u32)) -> Vec<VideoEncoder> {
    let new = gst >= (1, 26);
    match (codec, new) {
        (VideoCodec::H264, true) => vec![VideoEncoder::Nvh264, VideoEncoder::NvAutoGpuH264, VideoEncoder::NvCudaH264],
        (VideoCodec::H264, false) => vec![VideoEncoder::NvCudaH264, VideoEncoder::Nvh264, VideoEncoder::NvAutoGpuH264],
        (VideoCodec::Hevc, true) => vec![VideoEncoder::Nvh265, VideoEncoder::NvAutoGpuH265, VideoEncoder::NvCudaH265],
        (VideoCodec::Hevc, false) => vec![VideoEncoder::NvCudaH265, VideoEncoder::Nvh265, VideoEncoder::NvAutoGpuH265],
    }
}

/// True when the element exists and reaches READY (for NVENC this opens
/// the CUDA context, so a missing/broken driver is caught here).
pub fn element_works(factory: &str) -> bool {
    let Ok(el) = gst::ElementFactory::make(factory).build() else { return false };
    let ok = el.set_state(gst::State::Ready).is_ok();
    let _ = el.set_state(gst::State::Null);
    ok
}

/// One row of the Encoder info view.
#[derive(Debug, Clone, PartialEq)]
pub struct EncoderProbe {
    pub encoder: VideoEncoder,
    pub present: bool,
    pub works: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EncoderReport {
    pub gst_version: String,
    pub probes: Vec<EncoderProbe>,
    pub h264: VideoEncoder,
    pub hevc: VideoEncoder,
    pub aac: Option<AudioEncoder>,
}

fn probe_cache() -> &'static Mutex<Option<EncoderReport>> {
    static CACHE: OnceLock<Mutex<Option<EncoderReport>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

/// Probe every known encoder (cached; `refresh` re-probes, e.g. after a
/// driver update without restarting).
pub fn encoder_report(refresh: bool) -> EncoderReport {
    let mut c = probe_cache().lock();
    if refresh || c.is_none() {
        let probes: Vec<EncoderProbe> = VideoEncoder::ALL
            .into_iter()
            .map(|e| {
                let present = gst::ElementFactory::find(e.factory()).is_some();
                let works = present && element_works(e.factory());
                EncoderProbe { encoder: e, present, works }
            })
            .collect();
        let v = gst_version();
        let pick = |codec| first_working(codec, v, &probes);
        let r = EncoderReport {
            gst_version: gst::version_string().to_string(),
            h264: pick(VideoCodec::H264),
            hevc: pick(VideoCodec::Hevc),
            aac: choose_audio_encoder(),
            probes,
        };
        tracing::info!("encoders: H.264 -> {}, HEVC -> {} ({})", r.h264.factory(), r.hevc.factory(), r.gst_version);
        *c = Some(r);
    }
    c.clone().unwrap()
}

/// First working NVENC element for the codec, else the CPU encoder (pure).
pub fn first_working(codec: VideoCodec, gst: (u32, u32), probes: &[EncoderProbe]) -> VideoEncoder {
    nvenc_candidates(codec, gst)
        .into_iter()
        .find(|e| probes.iter().any(|p| p.encoder == *e && p.works))
        .unwrap_or(VideoEncoder::software(codec))
}

fn nvenc_available(codec: VideoCodec) -> Option<VideoEncoder> {
    let r = encoder_report(false);
    let e = match codec {
        VideoCodec::H264 => r.h264,
        VideoCodec::Hevc => r.hevc,
    };
    e.is_hardware().then_some(e)
}

/// Pick the H.264 encoder for the user's preference. Falls back to x264 when
/// NVENC is requested but unusable (and logs why).
pub fn choose_video_encoder(pref: EncoderPref) -> VideoEncoder {
    choose_encoder_for(VideoCodec::H264, pref)
}

pub fn choose_encoder_for(codec: VideoCodec, pref: EncoderPref) -> VideoEncoder {
    let hw = if pref == EncoderPref::X264 { None } else { nvenc_available(codec) };
    resolve_choice_for(codec, pref, hw)
}

/// Pure decision used by `choose_video_encoder` (unit-tested).
pub fn resolve_choice(pref: EncoderPref, nvenc: Option<VideoEncoder>) -> VideoEncoder {
    resolve_choice_for(VideoCodec::H264, pref, nvenc)
}

pub fn resolve_choice_for(codec: VideoCodec, pref: EncoderPref, nvenc: Option<VideoEncoder>) -> VideoEncoder {
    match (pref, nvenc) {
        (EncoderPref::X264, _) => VideoEncoder::software(codec),
        (EncoderPref::Auto | EncoderPref::Nvenc, Some(e)) => e,
        (EncoderPref::Nvenc, None) => {
            tracing::warn!("NVENC requested but not available; using the CPU encoder");
            VideoEncoder::software(codec)
        }
        (EncoderPref::Auto, None) => VideoEncoder::software(codec),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioEncoder {
    Fdk,
    Libav,
    VoAac,
}

impl AudioEncoder {
    pub fn factory(&self) -> &'static str {
        match self {
            AudioEncoder::Fdk => "fdkaacenc",
            AudioEncoder::Libav => "avenc_aac",
            AudioEncoder::VoAac => "voaacenc",
        }
    }
    /// fdkaacenc and voaacenc take bits/s; avenc_aac takes bits/s too.
    pub fn properties(&self, kbps: u32) -> Vec<(&'static str, String)> {
        vec![("bitrate", (kbps * 1000).to_string())]
    }
}

pub fn choose_audio_encoder() -> Option<AudioEncoder> {
    [AudioEncoder::Fdk, AudioEncoder::Libav, AudioEncoder::VoAac]
        .into_iter()
        .find(|e| gst::ElementFactory::find(e.factory()).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choice_logic() {
        assert_eq!(resolve_choice(EncoderPref::Auto, Some(VideoEncoder::Nvh264)), VideoEncoder::Nvh264);
        assert_eq!(resolve_choice(EncoderPref::Auto, None), VideoEncoder::X264);
        assert_eq!(resolve_choice(EncoderPref::Nvenc, None), VideoEncoder::X264);
        assert_eq!(resolve_choice(EncoderPref::X264, Some(VideoEncoder::Nvh264)), VideoEncoder::X264);
        assert_eq!(resolve_choice_for(VideoCodec::Hevc, EncoderPref::Auto, None), VideoEncoder::X265);
        assert_eq!(resolve_choice_for(VideoCodec::Hevc, EncoderPref::Nvenc, Some(VideoEncoder::Nvh265)), VideoEncoder::Nvh265);
    }

    #[test]
    fn probe_order_depends_on_gstreamer_version() {
        assert_eq!(nvenc_candidates(VideoCodec::H264, (1, 26))[0], VideoEncoder::Nvh264);
        assert_eq!(nvenc_candidates(VideoCodec::H264, (1, 28))[1], VideoEncoder::NvAutoGpuH264);
        assert_eq!(nvenc_candidates(VideoCodec::H264, (1, 24))[0], VideoEncoder::NvCudaH264);
        assert_eq!(nvenc_candidates(VideoCodec::Hevc, (1, 26))[0], VideoEncoder::Nvh265);
        assert!(nvenc_candidates(VideoCodec::Hevc, (1, 22)).iter().all(|e| e.codec() == VideoCodec::Hevc));
    }

    #[test]
    fn first_working_falls_back() {
        let probe = |e, works| EncoderProbe { encoder: e, present: true, works };
        // 1.26: nvh264enc present but CUDA broken, autogpu works.
        let probes = vec![probe(VideoEncoder::Nvh264, false), probe(VideoEncoder::NvAutoGpuH264, true)];
        assert_eq!(first_working(VideoCodec::H264, (1, 26), &probes), VideoEncoder::NvAutoGpuH264);
        assert_eq!(first_working(VideoCodec::Hevc, (1, 26), &probes), VideoEncoder::X265);
        assert_eq!(first_working(VideoCodec::H264, (1, 26), &[]), VideoEncoder::X264);
    }

    #[test]
    fn properties_reflect_settings() {
        let s = EncoderSettings { video_bitrate_kbps: 8000, keyframe_interval_s: 2, preset: EncoderPreset::Quality, ..Default::default() };
        let p = VideoEncoder::Nvh264.properties(&s, 60);
        assert!(p.contains(&("bitrate", "8000".into())));
        assert!(p.contains(&("gop-size", "120".into())));
        assert!(p.contains(&("preset", "p6".into())));
        assert!(p.contains(&("rate-control", "cbr".into())));
        // classic spellings are offered as fallbacks
        let c = VideoEncoder::Nvh264.property_candidates(&s, 60);
        assert!(c.iter().any(|alts| alts.contains(&("rc-mode", "cbr".into()))));
        assert!(c.iter().any(|alts| alts.contains(&("preset", "hq".into()))));
        let p = VideoEncoder::X264.properties(&s, 30);
        assert!(p.contains(&("key-int-max", "60".into())));
        assert!(p.contains(&("speed-preset", "fast".into())));
        let p = VideoEncoder::X265.properties(&s, 30);
        assert!(p.contains(&("key-int-max", "60".into())));
        assert_eq!(AudioEncoder::Libav.properties(160), vec![("bitrate", "160000".to_string())]);
        assert_eq!(VideoEncoder::Nvh265.codec(), VideoCodec::Hevc);
        assert_eq!(VideoCodec::Hevc.parser(), "h265parse");
    }
}
