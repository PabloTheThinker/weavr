# Architecture

Weavr is one Rust binary: an egui window on wgpu (Vulkan), a GPU compositor that renders the Landscape and Portrait canvases, a 10 ms audio thread with its own DSP, and GStreamer for capture, encoding and output.


```
src/
  main.rs            logging, GStreamer init, tokio runtime, eframe (wgpu/Vulkan) window
  model/             PURE data + math (unit-tested)
    scene.rs         Project, Scene, Layer, Canvas; add/rename/reorder/duplicate/delete, hit-test
    source.rs        SourceKind (Screen, Camera, Image, Color, Text, MediaFile, AudioInput, DesktopAudio, Browser)
    layout.rs        Rect, Fit/Fill/Stretch placement, crop→UV, handles, drag/resize, snapping
    transition.rs    Cut / Fade (true crossfade) / Morph / Move / Stinger, easing curves, frame plans
    effects.rs       blend modes, effect stack + presets, .cube LUT parser, CPU references of the shader maths
    history.rs       undo/redo snapshots with gesture coalescing
  audio/             PURE DSP (unit-tested)
    dsp.rs           dB math, gain ramps, noise gate, compressor, peak/RMS meters with hold
    filters.rs       per-source filter chain: gain, gate, compressor, 3-band EQ, look-ahead limiter, polarity; delay line, pan/mono
    ducking.rs       sidechain ducking (trigger = another channel's level)
    drift.rs         adaptive resampling (rubato FastFixedOut + PI controller) per capture device
    mixer.rs         channel config (v1 gate/compressor migrate into the chain), global vs per-scene overrides,
                     buses: master, tracks 1–6, VOD, monitor; per-bus limiter
    monitor.rs       listen-back output device (GstDeviceMonitor Audio/Sink + appsrc)
    thread.rs        the 10 ms audio thread: drift-corrected pulls → mixer → outputs + monitor
  browser/           Browser source: settings, URL/file resolution, OBS shim + CSS scripts, BGRA→RGBA un-premultiply,
                     Interact input mapping, built-in widgets (HTML in browser/widgets/)
  config.rs          Settings/Project TOML, atomic writes, corrupt-file backup, debounced autosave
  secrets.rs         stream keys via the `keyring` crate (Secret Service)
  capture/           source runtimes
    portal.rs        xdg-desktop-portal ScreenCast via ashpd (restore tokens persisted)
    mod.rs           pipewiresrc / v4l2src / pulsesrc / uridecodebin → appsink
    frames.rs        latest-frame slots and audio ring buffers between threads
    still.rs         image loading, color, text rasterization (ab_glyph + fontconfig)
    devices.rs       camera (sysfs) and audio (GstDeviceMonitor) discovery
    browser.rs       wpesrc pipeline per page, page audio pads mixed into the source ring, visibility shutdown
  render/
    compositor.rs    wgpu offscreen canvases, quad pipeline, crossfade targets, async readback
    quad.wgsl        textured quad: crop UVs, rotation, flip, per-corner SDF radii, opacity, shadow, blend modes, track matte
    effects.wgsl     per-layer effect passes (chroma key, colour, 3D LUT, separable blur, sharpen)
    stinger.rs       stinger video playback into the compositor
    frame.rs         builds each frame's plans (program, staged, transitions)
  output/
    encoder.rs       NVENC detection (nvh264enc → nvcudah264enc → x264enc), AAC encoder pick, tuning
    pipeline.rs      per-canvas encode → tee → MKV recording / flvmux+rtmp2sink / replay / v4l2sink branches,
                     extra AAC encoders per multitrack bus, chapter TOC, live add/remove, remux
    reconnect.rs     backoff schedule + stall watchdog (supervisor is OutputManager::poll)
    replay.rs        keyframe-aligned packet ring, appsink tap, clip muxing
    tracks.rs        multitrack settings, chapter spans, FFmetadata sidecar
    vcam.rs          v4l2loopback detection and device choice
    mod.rs           OutputManager: record, destinations (with auto-reconnect), replay, chapters, virtual camera, health
  engine.rs          video thread (composite at fps → preview + encoders), starts the audio thread
  control/mod.rs     WebSocket server + JSON protocol
  control/cli.rs     `weavr --action <name>`: one request to the running instance
  hotkeys.rs         named actions, key combos, GlobalShortcuts portal, Hyprland bind lines
  stats.rs           CPU usage from /proc
  ui/                egui panels: topbar, scenes, preview, layers, effects, transitions, studio, browser, mixer, settings, theme
tests/
  gpu_compositor.rs  renders real quads through the WGSL shader and reads them back
  gpu_visual.rs      rotation, flip, blend modes, effects, drop shadow and stinger matte on the GPU
  gst_output.rs      real x264+AAC → MKV → MP4 remux, an RTMP branch that must fail cleanly, HEVC recording,
                     reconnect without disturbing the recording, replay clip, multitrack + chapters
  browser_render.rs  (#[ignore]) a real page through wpesrc: alpha, CSS, Interact click, reload, hidden shutdown
```

**Frame path today (CPU copy):** source `appsink` (RGBA) → `queue.write_texture` → composite on the GPU → `copy_texture_to_buffer` + async map → `appsrc` → `videoconvert` (RGBA→NV12, on the CPU) → NVENC/x264 → `h264parse` → `tee` → branches. Each canvas that has an active output gets its own encoder. Recording and every destination on that canvas share it.

**Zero-copy (TODO, see the note in `render/compositor.rs`):** import PipeWire DMA-BUFs as Vulkan images, export the canvas to CUDA or DMA-BUF for NVENC, and do RGBA→NV12 on the GPU. The compositor's public API (`upload` / `render` / `poll_readback`) is kept narrow so this can replace the CPU path without touching the rest.
