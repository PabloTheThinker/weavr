# Status: what's done, what's verified, what's next

Weavr has only been built and tested in a headless sandbox (aarch64, no GPU, no display). This page is the honest list of what that covers and what it does not.


## Implemented in v1 (compiles; logic unit-tested where it is pure)
- Dark Meld-like layout: scenes list, dual-canvas preview with toggles, layers panel, properties, mixer, top bar with health, settings window.
- Scenes: add, rename, duplicate, delete, reorder (menu and drag), `Ctrl+1…9`.
- Layers: add, rename, show/hide, lock, reorder, remove; per-canvas transform with drag/resize handles, snapping, numeric fields, Fit/Fill/Stretch, crop, rounded corners, opacity, per-canvas visibility.
- Transitions: Cut, Fade (real crossfade using two offscreen targets) and Morph (layers that share a source animate position, size, crop, corners and opacity; others fade).
- Sources: screen/window through the portal (with restore token, so the picker is skipped next time), V4L2 camera (MJPEG or raw through decodebin, optional size and fps), image, solid color, text (font family or file, size, color, multi-line), media file (looping, video and/or audio), microphone and desktop audio (`@DEFAULT_MONITOR@`) through pipewire-pulse.
- Mixer: per-source gain with smooth ramps, mute, meters, master gain and meter, Global or Per-scene link with per-scene overrides.
- Compositor: wgpu offscreen render of both canvases, preview textures shared with egui, triple-buffered async readback.
- Output: NVENC auto-detect with x264 fallback, AAC (fdk, libav or voaac), a tee into an MKV recording branch (MP4 remux on stop) and any number of RTMP/RTMPS branches, each started and stopped on its own, on either canvas. A failing destination never stops the others.
- Health (bitrate, drops, CPU, LIVE/REC timers), config autosave with `.bad` backups, stream keys in the keyring, WebSocket control API, PKGBUILD, `.desktop` file, SVG icon.

## Added in v1.1
- **Visual:** layer rotation (knob, numeric, 15° snap, rotated hit-testing and resize), flip, nine blend modes (exact W3C maths on the GPU, with a backdrop copy per blend layer), per-corner radius, shape presets (square / 9:16 / 16:9 with Fill, circle), the effect stack (chroma key with spill suppression, color correction, `.cube` 3D LUTs up to 128³, two-pass Gaussian blur, drop shadow, sharpen) with presets, undo/redo, multi-select, copy/paste, Studio mode, Move and Stinger transitions with easing curves and track mattes, a separate Portrait transition.
- **Browser source:** WPE WebKit pages with alpha, custom CSS, page audio into the mixer, visibility shutdown/refresh, Interact window, OBS shim, three offline widgets.
- **Audio:** filter chain (gate, compressor, 3-band EQ, gain, limiter, polarity; v1 gate/compressor migrate in), pan/mono, sync offset, ducking, adaptive drift correction (rubato), master/track/VOD limiter, monitoring output, buses for tracks 1–6 and VOD.
- **Output:** auto-reconnect with backoff and a stall watchdog, replay buffer + ✂ Clip, multitrack MKV + chapter markers (embedded and `.chapters.txt`), HEVC recordings with their own encoder (NVENC H.265 or x265), v4l2loopback virtual camera.
- **Control:** hotkeys (in-window, GlobalShortcuts portal, Hyprland binds), `weavr --action` / `--list-actions`, control API requests for studio mode, transitions, effects, undo/redo, replay, clips, chapters and any hotkey action.

## Added in v1.2
- **UX:** Meld-style three-column layout (Layers + Scenes with a splitter, canvases + mixer, Outputs + contextual Inspector), compact top bar, Phosphor icons that render (Inter's private-use glyphs removed), Meld 0.10.9-style mixer strips (peak readout, EDIT/CUE/MUTE), recording/live indicators, a transition popover that survives its dropdowns, first-run welcome with templates, sidebar Settings.
- **NVIDIA/Wayland guard:** start-up detection (sysfs/procfs + wgpu adapter), debounced swapchain reconfiguration (patched `egui-wgpu` 0.38.0 in `vendor/egui-wgpu`, see `src/resize_gate.rs` there), `--safe-mode`, `--backend`, `--xwayland`, `WEAVR_BACKEND`, `WEAVR_SAFE_MODE`, `WEAVR_XWAYLAND`, `WEAVR_RESIZE_DEBOUNCE_MS`, a crash marker in `$XDG_STATE_HOME/weavr/running` with a safe-mode offer, Settings › Advanced › Graphics with restart buttons.

## Verified in the headless sandbox (Debian, aarch64, no GPU)
- `cargo check --all-targets` and `cargo clippy --all-targets`: no warnings.
- 213 tests pass on `main` (v1.3): 198 unit tests, `gpu_compositor` (1), `gpu_visual` (5), `gst_output` (7), `resize_gate` (2), plus `browser_render` (2, `--ignored`, last run in v1.1):
  - `gpu_compositor` and `gpu_visual`: the real compositor, quad and effect shaders on **lavapipe (software Vulkan)**: placement, rounded corners, opacity, crossfade, readback, rotation, flip, blend modes, chroma key, saturation, LUT, blur, sharpen, drop shadow, stinger matte.
  - `gst_output`: the real GStreamer graph with **x264/x265 + avenc_aac**: MKV → MP4 remux while an RTMP branch fails cleanly, an HEVC recording with its own encoder, an RTMP branch that reconnects and gives up without disturbing the recording, a replay clip with both audio and video, a 1 video + 4 audio track MKV with three chapters.
  - `browser_render` (ignored by default, run with `--ignored`): a real page through `wpesrc`: alpha, CSS injection, the compositor, an Interact click, reload, shutdown while hidden.
  - The control API end to end over a real WebSocket, the `weavr --action` CLI, DSP/mixer/drift/ducking maths.

## Not verified (needs real hardware)
- **v1.2 NVIDIA guard:** the 620-series driver bugs cannot be reproduced here (no NVIDIA GPU, no Wayland compositor). The debounce logic is unit-tested; in the sandbox the window runs on X11, where debouncing is off by design. Whether Weavr (which never creates a colour-management surface itself) triggers "CM Surface already exists" at all on 620.x is unknown.
- The OpenGL backend (`--backend gl`): it creates its device and starts the pipelines here, then the process dies with SIGILL about a second later. Under gdb the fault is in Mesa llvmpipe's LLVM JIT, so it is most likely this aarch64 sandbox's software driver, but that is not proven. On a real desktop, safe mode uses XWayland + Vulkan, which works here.
- Launching the window at all (eframe on Wayland with NVIDIA Vulkan).
- NVENC encoding (`nvh264enc`, `nvh265enc`). Only x264/x265 were exercised.
- Portal screen capture, V4L2 cameras, pulsesrc mic and desktop audio, the portal file chooser, the monitor output on a real sink.
- A real RTMP/RTMPS ingest (YouTube, Twitch, TikTok) and a real reconnect against one. Only refused connections were tested.
- v4l2loopback (no kernel module in the sandbox) and the GlobalShortcuts portal.
- Keyring access (no Secret Service in the sandbox).
- WPE on an NVIDIA desktop (the test ran WPE's software path) and real overlay vendors (StreamElements/Streamlabs).
- A/V sync and drift correction over long sessions.

## Not done / TODO
- **Zero-copy GPU path** (DMA-BUF in, CUDA/DMA-BUF out, GPU RGBA→NV12). Every frame is copied through system RAM and converted on the CPU, the main performance cost at 1080p60 with both canvases live.
- Layer groups/folders, masks other than rounded boxes, keyframed animation, effects on whole scenes, stinger *audio* (only the picture plays). Effects run at the source's resolution (capped at 3840 px) on every frame.
- Browser source: WebKit not Chromium, CPU frame copy, no per-page cookie/profile isolation, no zoom, no IME in Interact.
- **Per-app audio capture** (PipeWire node per application) and an **obs-websocket v5** compatibility shim: not started.
- Twitch multitrack VOD audio over Enhanced RTMP: the VOD mix is recorded, not streamed. Streams carry Master only.
- AV1, VAAPI, HEVC *streaming*, per-destination bitrates (one encode per canvas is shared by its outputs), Twitch/YouTube OAuth.
- The virtual camera keeps the canvas encoder pipeline running even if nothing else is.
- Camera via the xdg Camera portal / PipeWire (it uses v4l2src directly), multiple scene collections, media play/pause/seek.
- Control API: no auth (127.0.0.1 only), no pushed events (clients poll `get_state`), port changes need a restart.
- Changing resolution or fps is blocked while recording or live. Encoder setting changes apply on the next start.
