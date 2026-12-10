# User guide


> v1.2 moved things around (Layers are now top-left, layer settings are in the Inspector on the right, Settings is behind the gear, transitions are a chip under Scenes). The list below still describes every feature; see [What's new in v1.2](../CHANGELOG.md#12---2026-12-10) for where each one lives now.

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

## Keyboard shortcuts and Hyprland binds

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

The WebSocket control API is described in [control-api.md](control-api.md), and web-page layers in [browser-source.md](browser-source.md).
