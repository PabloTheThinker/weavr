# Weavr

A Meld Studio-style live streaming and recording studio for Linux, written from scratch in Rust. No libobs and no plugins. It has one clean window with two canvases (Landscape 16:9 and Portrait 9:16), scenes with smooth "morph" transitions, a mixer, recording, and several RTMP(S) destinations at once.

Weavr is the working name. Rename it by changing `name` in `Cargo.toml`, the `.desktop` file and the PKGBUILD.

> **Status: v1.3, untested on real hardware.** Everything was written and built on a headless Linux box (aarch64, no GPU, no display). It compiles, `cargo clippy --all-targets` is clean, and 213 tests pass in `cargo test` (198 unit, plus integration suites; the 2 real WPE page tests run separately with `--ignored`), including real GPU compositor/effects tests on a software Vulkan driver (lavapipe), real GStreamer record/remux/HEVC/replay/multitrack/reconnect tests and real WPE WebKit page-render tests. It has **never been launched on a desktop**: not on Hyprland, not on an NVIDIA GPU, and never against a real portal, camera, v4l2loopback device or streaming service. Expect first-run bugs. See [What's done vs TODO](#whats-done-vs-todo) and [Known risks](#known-risks-nvidia--hyprland).

## What's new in v1.3

**A design pass, not a feature release.** Same features as v1.2; the window now follows one graphite + Signal Blue design system.

- **Palette:** graphite neutrals (background `#0F0F11`, surfaces `#252528` / `#343438`) and one accent, Signal Blue (`#1F6FEB`, with hover/pressed states and a lighter `#589BFF` for blue text). Semantic tokens replace the old mix: `ACCENT_TEXT`, `TALLY` (green, on-air/live tally), `LIVE` / `LIVE_FILL` (red, End stream). The purple gradient, the second accent and the cyan/mint/OK colours are gone. Go Live is a solid blue button. Faint text was raised to 5.2:1 contrast. The app icon and brand lockups are monochrome.
- **Type scale:** six text sizes (22 / 15 / 13 / 12 / 11 / 10 px) in Inter, tabular digits for every number that changes (CPU, fps, dB, timers, X/Y/W/H).
- **Spacing and shape:** a 4/8 px spacing grid (2 to 32 px tokens), 28 px rows and toolbar buttons, 24 px controls, radii 4 / 6 / 8 / 10, consistent panel margins.
- **Control kit:** one shared set of controls used everywhere: segmented controls (canvas view, Fit/Fill/Stretch, Settings › Video resolution and frame rate), bordered number fields with a focus ring and X/Y/W/H prefixes, icon toggles, popup buttons, a small switch, a fader, and list rows with a single "selected" signal (a blue fill).
- **Layout:** Edit/Studio as a segmented control in the top bar with live stats (encoder, CPU, fps, dropped) beside Clip / Record / Go Live; a Landscape / Portrait / Both view switch and a Fit menu above the canvases; canvas captions with size and fps; the Inspector opens with a header (icon, layer name, source type and how many layers share it) and collapsed sections with a one-line summary each (Source, Crop & shape, Style, Effects); a compact mixer row per source; the first-run welcome is a centred sheet with templates and source buttons.

**Untested on real hardware.** v1.3 was built and checked only in the headless sandbox: the screenshots come from Xvfb + lavapipe (software rendering), and the redesign has never been seen on Hyprland, an NVIDIA GPU or a real HiDPI display, so spacing and font rendering may look different there.

## What's new in v1.2

**A calmer, Meld-style window.** Same features, less on screen at once:

- **Three columns.** Left: **Layers** on top, **Scenes** below, with a splitter between them (drag it; double-click resets) and the scene **Transition** as one chip at the bottom. Centre: the Landscape and Portrait canvases with the **Audio Mixer** under them (drag its top edge to resize). Right: **Outputs** (destinations and the virtual camera, each with a switch) and the **Inspector**.
- **Inspector.** Empty until you pick a layer (click it on the canvas or in Layers). Then: the source settings, **Transform** (open), and **Crop & shape**, **Style** and **Effects** collapsed with a one-line summary. Delete is at the bottom.
- **Layers.** Rows are an icon and a name. The eye (hide) and lock icons appear when you hover a row; a hidden or locked layer keeps its icon visible. Right-click for rename, hide, lock, move and delete.
- **Top bar.** Brand, the scene you're on, **Studio Mode**, a single row of readouts (encoder, FPS, dropped frames; hover for CPU details), then **Clip**, **Record** and **Go Live**, and the settings gear. While recording, Record shows a red dot and the time; while live, a red **LIVE** tag with the time appears (as in Meld 0.10.9's refreshed UI).
- **Mixer strips** follow Meld 0.10.9's new mixer: name and a peak readout, the meter, the fader, then **EDIT** (filters, routing, tracks, ducking), **CUE** (listen on your monitor device) and **MUTE** pills, and the first active filter with a green dot.
- **Transition popover.** Click the Transition chip under Scenes. It now stays open while you use its Easing and Matte dropdowns; Esc or a click outside closes it.
- **Icons** are crisp Phosphor line icons everywhere (the bundled Inter font no longer shadows them).
- **First run.** An empty scene shows a welcome card with scene templates and quick-add tiles.
- **Settings** is one dialog with a sidebar (Studio, Output, Advanced). New: **Advanced › Graphics**.

**NVIDIA + Hyprland guard** (see [Troubleshooting › NVIDIA](#nvidia-on-wayland-hyprland)):

- Weavr detects an NVIDIA driver + Wayland at start (`/sys/module/nvidia/version`, then the GPU it actually got) and logs what it found.
- The window's swapchain is rebuilt **only after a resize has settled** (120 ms by default) and never for an unchanged size, so tiling resizes no longer rebuild it dozens of times a second. The present mode and format never change at runtime.
- **Safe mode**: `weavr --safe-mode` (or `WEAVR_SAFE_MODE=1`) runs through XWayland, or on the OpenGL backend when there is no XWayland. Also `--backend gl|vulkan` / `WEAVR_BACKEND=gl|vulkan` and `--xwayland`.
- If Weavr didn't close cleanly last time, the next start offers **Restart in safe mode**.
- **Settings › Advanced › Graphics** shows the GPU, driver, display path and swapchain rebuild count, and lets you pick the renderer, XWayland, safe mode, the resize debounce and the NVIDIA explicit-sync workaround (applied on the next start; there are Restart buttons).

Old v1.x `settings.toml` files load unchanged; every new field has a default.

## What's new in v1.1

- **Visual:** layer rotation (knob, 15° snap), flip, per-corner radius and shape presets, nine blend modes, a per-layer effect stack (chroma key, colour correction, `.cube` LUT, blur, drop shadow, sharpen) with presets, Move and Stinger transitions with easing curves and track mattes, a separate Portrait transition, Studio mode (preview/program), undo/redo, multi-select, copy/paste.
- **Browser source:** web pages as layers through WPE WebKit (`gst-plugin-wpe`): transparent overlays, custom CSS, page audio into the mixer, an Interact window, OBS-compatible `window.obsstudio` events, and offline widgets (lower third, countdown, ticker).
- **Audio:** per-source filter chain (gate, compressor, 3-band EQ, gain, limiter, polarity), pan/mono, sync offset, ducking, clock-drift correction, a master limiter, a monitoring (headphones) output, recording tracks 1–6 and a VOD mix.
- **Output:** auto-reconnect for dropped destinations, a replay buffer with ✂ Clip, multitrack MKV recordings with chapter markers, optional HEVC recording with its own encoder, and a v4l2loopback virtual camera.
- **Control:** hotkeys for every action (in-window, GlobalShortcuts portal, or Hyprland `bind` lines calling `weavr --action …`), and new control API requests for all of the above.

Old v1 `project.toml` / `settings.toml` files load unchanged; every new field has a default.

---

## Install on Omarchy / Arch (Hyprland, NVIDIA)

### 1. Runtime and build dependencies

```bash
# GStreamer (capture, encode, mux, RTMP), PipeWire and the portals
sudo pacman -S --needed gstreamer gst-plugins-base gst-plugins-good gst-plugins-bad gst-plugins-ugly \
  gst-plugin-pipewire gst-libav pipewire pipewire-pulse wireplumber \
  xdg-desktop-portal xdg-desktop-portal-hyprland xdg-desktop-portal-gtk

# GPU: Vulkan loader + NVIDIA userspace (Omarchy usually has these already)
sudo pacman -S --needed vulkan-icd-loader nvidia-utils

# Stream-key storage (any Secret Service provider works; Omarchy ships gnome-keyring)
sudo pacman -S --needed gnome-keyring libsecret

# Browser source (WPE WebKit through GStreamer's wpesrc). Optional: without it the
# Browser source shows an install hint and everything else works.
sudo pacman -S --needed gst-plugin-wpe

# Fonts for text sources + build tools
sudo pacman -S --needed fontconfig ttf-dejavu base-devel pkgconf git

# Rust
sudo pacman -S --needed rustup
rustup default stable
```

Optional, for the **virtual camera** (Weavr as a webcam in browsers, Zoom, Discord):

```bash
sudo pacman -S --needed v4l2loopback-dkms linux-headers   # match your kernel (linux-lts-headers etc.)
sudo modprobe v4l2loopback exclusive_caps=1 card_label=Weavr
# Load it at every boot:
echo v4l2loopback | sudo tee /etc/modules-load.d/v4l2loopback.conf
echo 'options v4l2loopback exclusive_caps=1 card_label=Weavr' | sudo tee /etc/modprobe.d/v4l2loopback.conf
```

`xdg-desktop-portal-gtk` provides the file picker for Image, Media and Font. The Hyprland portal does not implement file choosing.

### 2. Check that the important GStreamer elements exist

```bash
for e in nvh264enc nvh265enc x264enc x265enc avenc_aac rtmp2sink flvmux matroskamux mp4mux pipewiresrc pulsesrc v4l2src v4l2sink wpesrc; do
  printf '%-14s' "$e"; gst-inspect-1.0 "$e" >/dev/null 2>&1 && echo ok || echo MISSING
done
vulkaninfo --summary | grep -i deviceName   # needs vulkan-tools; should list the RTX 3060
```

`nvh264enc` comes from the `nvcodec` plugin in gst-plugins-bad. It loads CUDA and NVENC from `nvidia-utils` at runtime. If it shows as MISSING, Weavr falls back to x264 on its own (x265 for HEVC recordings). `wpesrc` is only needed for the Browser source.

### 3. Build and run

```bash
cd weavr
cargo build --release
./target/release/weavr
# More logs:
RUST_LOG=weavr=debug ./target/release/weavr
# Trigger an action in the running window from a shell or a Hyprland bind:
./target/release/weavr --list-actions
./target/release/weavr --action save_clip
```

### 4. Optional: install as a package (puts it in the launcher)

```bash
cd weavr
makepkg -si      # builds from the local checkout, installs /usr/bin/weavr + weavr.desktop + icon
```

---

## Using it

> v1.2 moved things around (Layers are now top-left, layer settings are in the Inspector on the right, Settings is behind the gear, transitions are a chip under Scenes). The list below still describes every feature; see [What's new in v1.2](#whats-new-in-v12) for where each one lives now.

- **Scenes** (left): `＋` adds a scene. Click a scene to switch to it with the current transition. Double-click to rename. Right-click to rename, duplicate, move up or down, or delete. You can also drag a scene to reorder it. `Ctrl+1…9` switches scenes.
- **Preview** (center): the Landscape (1920×1080) and Portrait (1080×1920) canvases sit side by side, and each can be hidden from the header. Click a layer to select it, drag to move it (it snaps to edges and the center), and drag the handles to resize. Corners keep the aspect ratio. Hold Shift to resize freely and Alt to turn snapping off.
- **Layers** (right): `＋ Add source` offers Screen, Camera, Image, Color, Text, Media, Microphone and Desktop audio, or reuses an existing source. Each row has visibility, lock, move up/down and remove, and you double-click to rename. Below the list are the source settings and a per-canvas transform (X/Y/W/H, Fit, Fill or Stretch, Full canvas, Center, Copy to other canvas). There are also controls for crop, corner radius and opacity.
- **Rotate, flip, shape** (v1.1): drag the round knob above a selected layer to rotate it (Shift snaps to 15°), or type an angle in Transform. Style has Flip horizontal/vertical, a blend mode (Normal, Multiply, Screen, Overlay, Soft Light, Color Dodge, Difference, Hue, Luminosity), and corner radius, either one value or **Separate corners** (↖ ↗ ↘ ↙). Alt-drag a corner handle in the preview to round just that corner. **Shape** buttons turn the box into a Square, 9:16 or 16:9 box with Fill (the content covers it), and **Circle** makes a square with fully rounded corners.
- **Effects** (v1.1, below Style): `+ Add` stacks Chroma key, Color correction, LUT (`.cube` files, with an intensity slider, checked when you pick one), Gaussian blur, Drop shadow and Sharpen. Each effect can be switched off, collapsed, moved earlier or later, or removed. They run top to bottom. **Presets** saves the layer's stack under a name and reuses it on any layer (Use replaces, Add appends).
- **Multi-select, copy/paste, undo** (v1.1): Ctrl- or Shift-click layers (in the preview or the list) to select several. Dragging one moves them all. `Ctrl+A` selects all unlocked layers and `Esc` clears the selection. `Ctrl+C` / `Ctrl+V` copy and paste layers (into another scene too), `Ctrl+D` duplicates, and Backspace removes the selection. `Ctrl+Z` undoes and `Ctrl+Shift+Z` / `Ctrl+Y` redoes. Each drag or slider gesture is one step, and switching scenes is not counted as an edit.
- **Studio mode** (v1.1, `⧉ Studio mode` above the preview): the top row is PREVIEW (the staged scene you edit) and the bottom row is PROGRAM (what is live). Clicking a scene stages it. **⇢ Transition** (or Enter) sends it live with the current transition, and the old live scene becomes the staged one.
- **Transitions** (left panel card): Cut, Fade, Morph, **Move** (layers with the same name in both scenes glide; others fade) and **Stinger** (a video file with a cut point, optionally with a packed track matte: side by side, top/bottom or matte-only, with invert). Fade, Morph and Move have a duration and an easing curve (Linear, Ease in/out/in-out, Overshoot, Bounce). The ▭/▯ toggle lets Portrait use its own transition.
- **Audio** (bottom): every audio source gets a fader, a mute button and a peak/RMS/hold meter. ⚙ opens the device, the **filter chain** (noise gate, compressor, 3-band EQ, gain, limiter, polarity invert; add, reorder, bypass, remove, with a gain-reduction readout), **routing** (pan, mono, sync offset up to 2 s, monitor mode, recording tracks 1–6, VOD mix) and **ducking** (turn this channel down while another one speaks: threshold, amount, attack, hold, release). **🔗 Global / Per-scene mix** works like Meld: in per-scene mode, mute and volume changes are remembered for the active scene only. v1 projects load unchanged: the old gate and compressor become the first two filters of the chain.
- **Top bar**: shows CPU, dropped frames, REC time and bitrate, LIVE time and bitrate (and ⟳ RECONNECTING), and the encoder in use. It also has **⟲ Replay / ✂ Clip**, **Settings**, **● Record**, and **Go Live** with a ▾ menu to start or stop each destination on its own (a dropped destination shows "reconnecting in N s" with **Retry now** and **Cancel**).
- **Auto-reconnect** (Settings → Encoder): a destination whose connection drops, or that sends nothing for the stall timeout, is retried with exponential backoff (2, 4, 8 … s, capped; 20 attempts by default, 0 = forever) while the recording and other destinations keep running. The LIVE timer keeps counting through a reconnect.
- **Replay buffer** (Settings → Recording): keeps the last 10–120 s of the *encoded* stream in memory (no second encode; capped at 600 MB per canvas) for the Landscape and/or Portrait canvas. **✂ Clip** writes `Weavr Clip <date> <canvas>.mkv` into the recording folder, starting on a keyframe. Running it keeps the encoder busy even when you are not live.
- **Monitoring** (Settings → Audio): channels set to *Monitor only* or *Monitor and output* play on a chosen output device (headphones) with its own volume. *Monitor only* channels are left out of every output.
- **Multitrack recording** (Settings → Audio): track 1 of every recording is always Master. Turn on extra tracks 1–6 (each the sum of the channels assigned to it, named as you like) and a **VOD** track (Master minus channels whose VOD box is unticked, e.g. music). Each extra bus is AAC-encoded once per canvas. Streams always carry Master only.
- **Chapter markers**: `add_chapter` (hotkey, control API, `weavr --action add_chapter`) marks the running recording. Chapters are written into the MKV (Matroska chapters) and into `<name>.chapters.txt` (FFmetadata) next to it, since MP4 remux cannot carry them; `ffmpeg -i rec.mp4 -i rec.chapters.txt -map_metadata 1 -codec copy out.mp4` adds them to an MP4.
- **Clock-drift correction** (Settings → Audio, on by default): every capture device is resampled very slightly (rubato, ±0.5 % max) by a PI controller that holds its buffer at 30 ms, so a USB mic and desktop audio on different clocks never drift, click or build up delay. A master **limiter** (-1 dBFS, 5 ms look-ahead) replaces v1's hard clip on master, tracks and VOD.
- **Virtual camera** (Settings → Virtual camera): sends a canvas to a v4l2loopback device as YUY2, so browsers, Zoom, Discord and OBS see Weavr as a webcam. Load the module once with `sudo modprobe v4l2loopback exclusive_caps=1 card_label=Weavr` (Arch: `pacman -S v4l2loopback-dkms`; the tab also shows how to load it at boot). Hotkey/API action `toggle_virtual_camera`.
- **Hotkeys** (Settings → Hotkeys): bind any action (record, go live, end stream, replay, clip, chapter, virtual camera, scene 1–9, mute any source) to a key combo; click *Set keys* and press it. They work while Weavr has focus. In the background, Weavr registers them with the xdg **GlobalShortcuts** portal where the desktop supports it (KDE, GNOME 48+). **On Hyprland** the tab prints ready-to-paste lines for `~/.config/hypr/hyprland.conf`, e.g. `bind = SUPER, F9, exec, weavr --action toggle_recording`; `weavr --action <name>` talks to the running window over the control API (which must be on) and exits. `weavr --list-actions` lists the names.
- **Settings**: resolution (720p, 1080p or 1440p short side), 30 or 60 fps, encoder (Auto, NVENC or x264), preset, bitrates and keyframe interval. You can add destinations from presets (YouTube, Twitch, TikTok, Custom), each tied to one canvas. Stream keys are saved to the system keyring. You can also set the recording folder and format, and the control API port.

Config lives in `~/.config/weavr/` (`project.toml` holds scenes, sources and mixer; `settings.toml` holds everything else). It autosaves 0.8 s after each edit and again on exit. **Stream keys are never written there.** They are stored in the Secret Service keyring under the service name `weavr-stream-keys`.

Recordings go to `~/Videos/Weavr/`. The default records to MKV, which is crash-safe, and remuxes losslessly to MP4 when you stop.

### Keyboard shortcuts and Hyprland binds

Built in (while the Weavr window has focus and you are not typing in a field or an Interact page):

| Keys | Action |
|---|---|
| `Ctrl+1…9` | switch to scene 1–9 |
| `Ctrl+Z` / `Ctrl+Shift+Z`, `Ctrl+Y` | undo / redo |
| `Ctrl+C` / `Ctrl+V` / `Ctrl+D` | copy / paste / duplicate layers |
| `Ctrl+A` / `Esc` | select all unlocked layers / clear selection |
| `Delete`, `Backspace` | remove the selected layer(s) |
| `Enter` | Studio mode: send the staged scene live |

Your own bindings live in **Settings → Hotkeys** (none are set by default). Actions: `toggle_recording`, `start_recording`, `stop_recording`, `go_live`, `end_stream`, `toggle_replay`, `save_clip`, `add_chapter`, `toggle_virtual_camera`, `scene:1…9`, `mute:<source>`; `weavr --list-actions` prints the exact list. Hyprland does not let apps grab global keys, so on Hyprland the tab prints lines to paste into `~/.config/hypr/hyprland.conf`, for example:

```ini
bind = SUPER, F9,  exec, weavr --action toggle_recording
bind = SUPER, F10, exec, weavr --action save_clip
bind = SUPER, F11, exec, weavr --action add_chapter
bind = SUPER SHIFT, 1, exec, weavr --action scene:1
```

`weavr --action` sends one request to the running window over the control API (Settings → Control must be on; default port 4456) and exits: 0 = done, 1 = Weavr refused, 3 = Weavr not running/reachable. Use the full path (`~/.cargo/bin/weavr`, `/usr/bin/weavr` after `makepkg -si`, or `…/target/release/weavr`) if it is not on `PATH`.

### WebSocket control API (for a Stream Deck later)

`ws://127.0.0.1:4456` (localhost only, no auth yet). Send JSON; an optional `id` is echoed back.

```json
{"id":1,"type":"switch_scene","scene":"Just Chatting"}
{"type":"start_recording"}   {"type":"stop_recording"}   {"type":"toggle_recording"}
{"type":"start_stream"}      {"type":"start_stream","destination":"YouTube"}
{"type":"stop_stream"}       {"type":"stop_stream","destination":"TikTok"}
{"type":"set_mute","source":"Microphone","muted":true}
{"type":"toggle_mute","source":"Microphone"}
{"type":"get_state"}
{"type":"set_studio_mode","enabled":true}
{"type":"set_staged_scene","scene":"BRB"}   {"type":"transition"}
{"type":"set_transition","kind":"Stinger","duration_ms":800,"canvas":"portrait"}
{"type":"set_effect_enabled","layer":"Camera","effect":"Chroma key","enabled":false}
{"type":"undo"}   {"type":"redo"}
{"type":"start_replay"}  {"type":"stop_replay"}  {"type":"toggle_replay"}  {"type":"save_clip"}
{"type":"add_chapter","title":"Q&A"}
{"type":"action","name":"toggle_virtual_camera"}   // any hotkey action: scene:2, mute:Mic, go_live …
```

The reply is `{"id":1,"ok":true,"state":{"scenes":[…],"active_scene":"…","recording":false,"streaming":[…],"audio":[…],"studio_mode":false,"replay":false,"virtual_camera":false}}`.
From a shell: `weavr --action save_clip` (or `--action scene:2 --port 4456`); exit code 0 = done, 1 = Weavr refused (message on stderr), 3 = Weavr not reachable.
Quick test: `websocat ws://127.0.0.1:4456` and paste a line.

---

## Browser source (v1.1)

Web pages as layers: alerts, chat, StreamElements/Streamlabs overlays, your own HTML, or Weavr's built-in widgets. Pages render off-screen in **WPE WebKit** through GStreamer's `wpesrc`, which Weavr finds at run time. Install it once:

```bash
sudo pacman -S --needed gst-plugin-wpe
gst-inspect-1.0 wpesrc >/dev/null && echo ok   # should print ok
```

If it's missing, the source shows "No web engine found…" with a **Copy install command** button. Install the package and restart Weavr; nothing needs rebuilding.

**Adding one:** Layers → `＋ Add source` → **Browser**. In its settings:
- **URL or local file:** an `https://` URL, `localhost:3000/...`, a `file://` URL, or a path such as `~/overlays/chat.html` (or **Local file…**). The page loads when you press Enter or leave the field, not on every keystroke.
- **Built-in widget ▾:** see below.
- **Size** (presets for 1080p, 720p, portrait and chat) is the page's viewport. Apply it with **Apply size**, which recreates the page. **FPS:** 10 to 60 (30 by default).
- **Transparent background** is on by default, along with OBS's default CSS (`background-color: rgba(0,0,0,0); margin: 0 auto; overflow: hidden`), so overlays key over the canvas.
- **Custom CSS** applies live, without a reload.
- **Page audio → mixer** gives the page its own fader, mute, gate and compressor. Several sounds playing at once are mixed together.
- **Shut down when not visible** stops the page (freeing CPU and RAM) while no visible layer in the active scene uses it, after a 1.5 s grace period so transitions can fade it out. It loads fresh when shown again. **Refresh when shown** reloads it each time it appears.
- **⟳ Reload** reloads the page, or restarts it if it's shut down.
- Sounds play without a click. WebKit normally blocks page audio until the user interacts, so Weavr gives each page user activation after it loads (a harmless Shift key press) so alerts can play their sounds.
- Pages get a small `window.obsstudio` shim and the `obsSourceVisibleChanged`/`obsSourceActiveChanged` events, so overlays written for OBS that check visibility behave as expected.

**Interact:** **🖱 Interact** opens a window showing the live page. Click into it, then move, click, scroll and type. Use it to log in to a dashboard, dismiss a cookie banner, or press a widget's button. While the page has focus, Weavr's own shortcuts (Delete, Ctrl+1…9, undo, copy/paste, Enter) and in-window hotkeys are paused. Click outside the page or close the window to get them back.

**Built-in widgets** are local, offline, and use your brand colours by default. Their settings appear as fields under the URL:
- **Lower third:** name and title with an accent bar, left or right, optionally hiding after N seconds.
- **Countdown:** minutes, or "until" a date/time (`2026-12-31T20:00`), with a title, text at zero and an accent colour.
- **Now playing / ticker:** a label plus scrolling items separated by `|`, with adjustable speed.

Widgets are written to `~/.local/share/weavr/widgets/` and configured through the URL (`weavr-widget:countdown?minutes=5&title=Starting%20soon`). Pages and scripts can update them live with `window.weavrUpdate({...})`. **Replay animation** re-runs the intro.

**Limitations (v1.1):**
- WebKit, not Chromium. Most overlays work, but a few vendors test only on Chrome, so a page may render slightly differently than in OBS. A Chromium (CEF) engine may come later.
- Frames come through system RAM (a CPU copy and un-premultiply per frame). Several 1080p60 pages cost noticeable CPU. Use 30 fps, a smaller size, or "Shut down when not visible".
- No per-page cookie or profile isolation yet, and no page zoom. Pages run with WebKit's default user agent.
- Interact sends basic keys and text (no IME), and there is no right-click context menu.
- Page audio goes through the normal mixer, so it can be monitored like any channel (Monitor only / Monitor and output), but there is no per-page volume inside the page itself.

Test it: `cargo test --test browser_render -- --ignored --nocapture` renders a real page through Weavr (alpha, CSS injection, a click via Interact, reload, shut down while hidden). It skips if `wpesrc` isn't installed.

---

## Architecture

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

---

## What's done vs TODO

### Implemented in v1 (compiles; logic unit-tested where it is pure)
- Dark Meld-like layout: scenes list, dual-canvas preview with toggles, layers panel, properties, mixer, top bar with health, settings window.
- Scenes: add, rename, duplicate, delete, reorder (menu and drag), `Ctrl+1…9`.
- Layers: add, rename, show/hide, lock, reorder, remove; per-canvas transform with drag/resize handles, snapping, numeric fields, Fit/Fill/Stretch, crop, rounded corners, opacity, per-canvas visibility.
- Transitions: Cut, Fade (real crossfade using two offscreen targets) and Morph (layers that share a source animate position, size, crop, corners and opacity; others fade).
- Sources: screen/window through the portal (with restore token, so the picker is skipped next time), V4L2 camera (MJPEG or raw through decodebin, optional size and fps), image, solid color, text (font family or file, size, color, multi-line), media file (looping, video and/or audio), microphone and desktop audio (`@DEFAULT_MONITOR@`) through pipewire-pulse.
- Mixer: per-source gain with smooth ramps, mute, meters, master gain and meter, Global or Per-scene link with per-scene overrides.
- Compositor: wgpu offscreen render of both canvases, preview textures shared with egui, triple-buffered async readback.
- Output: NVENC auto-detect with x264 fallback, AAC (fdk, libav or voaac), a tee into an MKV recording branch (MP4 remux on stop) and any number of RTMP/RTMPS branches, each started and stopped on its own, on either canvas. A failing destination never stops the others.
- Health (bitrate, drops, CPU, LIVE/REC timers), config autosave with `.bad` backups, stream keys in the keyring, WebSocket control API, PKGBUILD, `.desktop` file, SVG icon.

### Added in v1.1
- **Visual:** layer rotation (knob, numeric, 15° snap, rotated hit-testing and resize), flip, nine blend modes (exact W3C maths on the GPU, with a backdrop copy per blend layer), per-corner radius, shape presets (square / 9:16 / 16:9 with Fill, circle), the effect stack (chroma key with spill suppression, color correction, `.cube` 3D LUTs up to 128³, two-pass Gaussian blur, drop shadow, sharpen) with presets, undo/redo, multi-select, copy/paste, Studio mode, Move and Stinger transitions with easing curves and track mattes, a separate Portrait transition.
- **Browser source:** WPE WebKit pages with alpha, custom CSS, page audio into the mixer, visibility shutdown/refresh, Interact window, OBS shim, three offline widgets.
- **Audio:** filter chain (gate, compressor, 3-band EQ, gain, limiter, polarity; v1 gate/compressor migrate in), pan/mono, sync offset, ducking, adaptive drift correction (rubato), master/track/VOD limiter, monitoring output, buses for tracks 1–6 and VOD.
- **Output:** auto-reconnect with backoff and a stall watchdog, replay buffer + ✂ Clip, multitrack MKV + chapter markers (embedded and `.chapters.txt`), HEVC recordings with their own encoder (NVENC H.265 or x265), v4l2loopback virtual camera.
- **Control:** hotkeys (in-window, GlobalShortcuts portal, Hyprland binds), `weavr --action` / `--list-actions`, control API requests for studio mode, transitions, effects, undo/redo, replay, clips, chapters and any hotkey action.

### Added in v1.2
- **UX:** Meld-style three-column layout (Layers + Scenes with a splitter, canvases + mixer, Outputs + contextual Inspector), compact top bar, Phosphor icons that render (Inter's private-use glyphs removed), Meld 0.10.9-style mixer strips (peak readout, EDIT/CUE/MUTE), recording/live indicators, a transition popover that survives its dropdowns, first-run welcome with templates, sidebar Settings.
- **NVIDIA/Wayland guard:** start-up detection (sysfs/procfs + wgpu adapter), debounced swapchain reconfiguration (patched `egui-wgpu` 0.38.0 in `vendor/egui-wgpu`, see `src/resize_gate.rs` there), `--safe-mode`, `--backend`, `--xwayland`, `WEAVR_BACKEND`, `WEAVR_SAFE_MODE`, `WEAVR_XWAYLAND`, `WEAVR_RESIZE_DEBOUNCE_MS`, a crash marker in `$XDG_STATE_HOME/weavr/running` with a safe-mode offer, Settings › Advanced › Graphics with restart buttons.

### Verified here (headless sandbox: Debian, aarch64, no GPU)
- `cargo check --all-targets` and `cargo clippy --all-targets`: no warnings.
- 213 tests pass on `main` (v1.3): 198 unit tests, `gpu_compositor` (1), `gpu_visual` (5), `gst_output` (7), `resize_gate` (2), plus `browser_render` (2, `--ignored`, last run in v1.1):
  - `gpu_compositor` and `gpu_visual`: the real compositor, quad and effect shaders on **lavapipe (software Vulkan)**: placement, rounded corners, opacity, crossfade, readback, rotation, flip, blend modes, chroma key, saturation, LUT, blur, sharpen, drop shadow, stinger matte.
  - `gst_output`: the real GStreamer graph with **x264/x265 + avenc_aac**: MKV → MP4 remux while an RTMP branch fails cleanly, an HEVC recording with its own encoder, an RTMP branch that reconnects and gives up without disturbing the recording, a replay clip with both audio and video, a 1 video + 4 audio track MKV with three chapters.
  - `browser_render` (ignored by default, run with `--ignored`): a real page through `wpesrc`: alpha, CSS injection, the compositor, an Interact click, reload, shutdown while hidden.
  - The control API end to end over a real WebSocket, the `weavr --action` CLI, DSP/mixer/drift/ducking maths.

### Not verified (needs Pablo's machine)
- **v1.2 NVIDIA guard:** the 620-series driver bugs cannot be reproduced here (no NVIDIA GPU, no Wayland compositor). The debounce logic is unit-tested; in the sandbox the window runs on X11, where debouncing is off by design. Whether Weavr (which never creates a colour-management surface itself) triggers "CM Surface already exists" at all on 620.x is unknown.
- The OpenGL backend (`--backend gl`): it creates its device and starts the pipelines here, then the process dies with SIGILL about a second later. Under gdb the fault is in Mesa llvmpipe's LLVM JIT, so it is most likely this aarch64 sandbox's software driver, but that is not proven. On Pablo's machine safe mode uses XWayland + Vulkan, which works here.
- Launching the window at all (eframe on Wayland with NVIDIA Vulkan).
- NVENC encoding (`nvh264enc`, `nvh265enc`). Only x264/x265 were exercised.
- Portal screen capture, V4L2 cameras, pulsesrc mic and desktop audio, the portal file chooser, the monitor output on a real sink.
- A real RTMP/RTMPS ingest (YouTube, Twitch, TikTok) and a real reconnect against one. Only refused connections were tested.
- v4l2loopback (no kernel module in the sandbox) and the GlobalShortcuts portal.
- Keyring access (no Secret Service in the sandbox).
- WPE on an NVIDIA desktop (the test ran WPE's software path) and real overlay vendors (StreamElements/Streamlabs).
- A/V sync and drift correction over long sessions.

### Not done / TODO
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

---

## Known risks (NVIDIA + Hyprland)

1. **wgpu on Vulkan with the NVIDIA driver.** (See also [Troubleshooting › NVIDIA](#nvidia-on-wayland-hyprland) for the 620-series swapchain bugs and safe mode.) Weavr defaults to `WGPU_BACKEND=vulkan` and `WGPU_POWER_PREF=high`. It needs `nvidia-utils` (the Vulkan ICD) and `nvidia_drm.modeset=1`, which Omarchy sets. If the window fails to open or flickers, try `WGPU_BACKEND=gl ./target/release/weavr`. Older drivers paired with newer Hyprland can show explicit-sync or present glitches, so keep the driver at version 555 or newer. Since the compositor and egui share one wgpu device, a device loss (driver reset) will crash the app. Device-loss recovery is not handled.
2. **Screen capture on NVIDIA.** xdg-desktop-portal-hyprland hands out DMA-BUFs, and NVIDIA's modifier support has historically caused black or garbled frames. Weavr sets `always-copy=true` on `pipewiresrc` and converts in system memory, which trades CPU for robustness. If capture is black, update `xdg-desktop-portal-hyprland` and `pipewire`, and check `RUST_LOG=debug` for caps negotiation errors.
3. **Portal picker and restore tokens.** The first capture shows Hyprland's share picker. Weavr asks for a persistent restore token so later launches skip it. XDPH only issues one if you tick "Allow restore token" in the picker, or set `screencopy { allow_token_by_default = true }` in `~/.config/hypr/xdph.conf`.
4. **NVENC detection.** Weavr checks that `nvh264enc` (then `nvcudah264enc`; `nvh265enc` for HEVC recordings) can reach READY, which opens CUDA. A mismatch between the kernel module and `nvidia-utils` after an update (fixed by rebooting) makes it fall back to x264/x265 quietly. The top bar shows which encoder is in use. An HEVC recording plus two streamed canvases means three NVENC sessions; current drivers allow that on a GeForce card.
5. **CPU cost of the copy path.** Both canvases at 1080p60 mean about 1 GB/s of readback plus CPU colour conversion; browser pages, the replay buffer and the virtual camera (YUY2 conversion) add to it. Watch the drop counter and use 30 fps, fewer pages or one canvas if it climbs.
6. **Browser source (WPE) on NVIDIA.** WPE renders pages with EGL; on some NVIDIA setups it may fail to create a context or fall back to slow software rendering. If pages stay blank, run with `RUST_LOG=weavr=debug GST_DEBUG=wpe*:4` and try `LIBGL_ALWAYS_SOFTWARE=1` for a quick check.
7. **Hidden window.** Compositing and encoding run on their own thread, so switching workspaces doesn't stop the stream. Only the preview stops repainting. By design, but untested on Hyprland.
8. **Keyring.** If no Secret Service is running or unlocked, saving a key shows an error and Go Live refuses to start. It never falls back to plain text. On Omarchy, make sure `gnome-keyring-daemon` starts with the session.
9. **File chooser** needs `xdg-desktop-portal-gtk`. Without it, type paths into the fields.
10. **Global hotkeys on Hyprland.** Weavr does not use the GlobalShortcuts portal on Hyprland and prints `exec, weavr --action …` binds instead (see [Keyboard shortcuts](#keyboard-shortcuts-and-hyprland-binds)). They need the control API on (default port 4456).
11. **Virtual camera.** Needs `v4l2loopback-dkms` built for your kernel. With `exclusive_caps=1`, Chrome-based apps only list the camera while Weavr is sending; start it before opening the call.
12. **Audio devices.** The monitor output opens on a helper thread so the mix never stalls, but device names come from PipeWire through GstDeviceMonitor and can change after a reboot; re-pick the device if monitoring goes quiet. Drift correction resamples each capture device by at most ±0.5 %; a device further off than that (rare) will still drift.

---

## Troubleshooting

### NVIDIA on Wayland (Hyprland)

**Symptom:** Weavr closes, usually right after the window is resized or tiled, and the terminal shows

```
wp_color_manager_v1: error 1: CM Surface already exists
```

or Weavr segfaults when it quits.

**Why:** two bugs in NVIDIA's 620 driver series on Wayland, not in Weavr:

- *Colour-management surface leak* (NVIDIA bug 7209277, reported on 620.73.04 with an RTX 3060 Ti and Hyprland 0.57.2; [forum thread](https://forums.developer.nvidia.com/t/wp-color-management-surface-v1-not-destroyed-on-vkdestroyswapchainkhr-causing-cm-surface-already-exists-protocol-error-mpv-crash/391195), [mpv issue](https://github.com/mpv-player/mpv/issues/18868)). When a Vulkan swapchain is destroyed, the driver does not destroy the `wp_color_management_surface_v1` it created for that window. The next `get_surface()` for the same window makes the compositor disconnect the app. As of 10 Dec 2026 NVIDIA has a local repro and no fix; 620.85.02's notes only say "minor bug fixes and improvements", so treat it as **not fixed**. The mpv crash needed the app itself to create a colour surface after the driver's; Weavr (wgpu/winit) does not create one itself, so it should be exposed less, but that could not be tested here.
- *Multi-window swapchain segfault* (620.70.06, [thread](https://forums.developer.nvidia.com/t/bug-segfault-when-closing-a-multi-window-vulkan-app-under-wayland/389145)): destroying the last swapchain of an app with several Vulkan windows crashes in `libnvidia-glcore`. Weavr has one OS window (Interact, Settings and the mixer details are drawn inside it), so it has one swapchain and should not hit this.

**What Weavr does:** rebuilds its swapchain as rarely as possible (only after a resize settles, never for the same size; Settings › Advanced › Graphics shows the count), keeps one present mode and format for the whole session, and offers safe mode after an unclean exit.

**What you can do, in order:**

1. `weavr --safe-mode`: runs through XWayland, which avoids the Wayland Vulkan paths above (text may look slightly soft with fractional scaling). Make it permanent in Settings › Advanced › Graphics › *Always start in safe mode*.
2. `WEAVR_BACKEND=gl weavr` (or `--backend gl`): native Wayland with wgpu's OpenGL (EGL) backend instead of Vulkan.
3. Raise the resize debounce (Settings › Advanced › Graphics, up to 500 ms) if crashes only happen while dragging/tiling.
4. Different driver: both reports are on the 620 branch (620.70.06, 620.73.04). If none of the above helps, the 580 branch is worth a try; it isn't named in either report, but that is not proof it's unaffected.

**Other NVIDIA/Wayland variables:**

- `__NV_DISABLE_EXPLICIT_SYNC=1`: NVIDIA's documented workaround ([egl-wayland2 README](https://github.com/NVIDIA/egl-wayland2)) for a *different* protocol error, `wp_linux_drm_syncobj_manager_v1 ... surface already exists`. Use it only if that is the error you see; Settings › Advanced › Graphics can set it for you on NVIDIA + Wayland.
- Hyprland's NVIDIA page (as of Dec 2026) no longer lists environment variables and points to the [Arch wiki](https://wiki.archlinux.org/title/NVIDIA). The lines Omarchy and older Hyprland guides set, `env = LIBVA_DRIVER_NAME,nvidia`, `env = __GLX_VENDOR_LIBRARY_NAME,nvidia` and `env = NVD_BACKEND,direct`, are about VA-API and GLX; they don't change Weavr's Vulkan path, so leave them as Omarchy ships them. Weavr does need `nvidia_drm.modeset=1` (Omarchy sets it).
- `WGPU_BACKEND` set by you always wins over Weavr's choice.

**Reporting:** run `RUST_LOG=weavr=debug WAYLAND_DEBUG=1 weavr 2> weavr-wayland.log` and resize until it fails; the last `wp_color_manager_v1` lines show who created the surface.

---

## Development

```bash
cargo test                    # unit + integration tests (integration tests skip if GPU/plugins are absent)
cargo test --test browser_render -- --ignored   # real WPE page tests (needs gst-plugin-wpe)
# In a container without a user namespace, add WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1.
# On Mesa software rendering (llvmpipe) the test process can abort inside libLLVM's exit
# handlers *after* both tests report ok; that is a Mesa exit-time issue, not a test failure.
cargo clippy --all-targets
RUST_LOG=weavr=debug,warn GST_DEBUG=2 cargo run --release
```

License: MIT.
