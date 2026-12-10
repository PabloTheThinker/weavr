# Changelog

All notable changes to Weavr. Dates are the day each version was finished.

## [1.3] - 2026-12-10

Also in this release: a new Weavr logo and app icon (two woven strands forming a W), hicolor PNG icons, the window icon, and the documentation moved into `docs/`.

**A design pass, not a feature release.** Same features as v1.2; the window now follows one graphite + Signal Blue design system.

- **Palette:** graphite neutrals (background `#0F0F11`, surfaces `#252528` / `#343438`) and one accent, Signal Blue (`#1F6FEB`, with hover/pressed states and a lighter `#589BFF` for blue text). Semantic tokens replace the old mix: `ACCENT_TEXT`, `TALLY` (green, on-air/live tally), `LIVE` / `LIVE_FILL` (red, End stream). The purple gradient, the second accent and the cyan/mint/OK colours are gone. Go Live is a solid blue button. Faint text was raised to 5.2:1 contrast. (The interim monochrome icon from this pass was replaced by the new logo before release.)
- **Type scale:** six text sizes (22 / 15 / 13 / 12 / 11 / 10 px) in Inter, tabular digits for every number that changes (CPU, fps, dB, timers, X/Y/W/H).
- **Spacing and shape:** a 4/8 px spacing grid (2 to 32 px tokens), 28 px rows and toolbar buttons, 24 px controls, radii 4 / 6 / 8 / 10, consistent panel margins.
- **Control kit:** one shared set of controls used everywhere: segmented controls (canvas view, Fit/Fill/Stretch, Settings › Video resolution and frame rate), bordered number fields with a focus ring and X/Y/W/H prefixes, icon toggles, popup buttons, a small switch, a fader, and list rows with a single "selected" signal (a blue fill).
- **Layout:** Edit/Studio as a segmented control in the top bar with live stats (encoder, CPU, fps, dropped) beside Clip / Record / Go Live; a Landscape / Portrait / Both view switch and a Fit menu above the canvases; canvas captions with size and fps; the Inspector opens with a header (icon, layer name, source type and how many layers share it) and collapsed sections with a one-line summary each (Source, Crop & shape, Style, Effects); a compact mixer row per source; the first-run welcome is a centred sheet with templates and source buttons.

**Untested on real hardware.** v1.3 was built and checked only in the headless sandbox: the screenshots come from Xvfb + lavapipe (software rendering), and the redesign has never been seen on Hyprland, an NVIDIA GPU or a real HiDPI display, so spacing and font rendering may look different there.

## [1.2] - 2026-12-10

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

**NVIDIA + Hyprland guard** (see [Troubleshooting › NVIDIA](docs/troubleshooting.md#nvidia-on-wayland-hyprland)):

- Weavr detects an NVIDIA driver + Wayland at start (`/sys/module/nvidia/version`, then the GPU it actually got) and logs what it found.
- The window's swapchain is rebuilt **only after a resize has settled** (120 ms by default) and never for an unchanged size, so tiling resizes no longer rebuild it dozens of times a second. The present mode and format never change at runtime.
- **Safe mode**: `weavr --safe-mode` (or `WEAVR_SAFE_MODE=1`) runs through XWayland, or on the OpenGL backend when there is no XWayland. Also `--backend gl|vulkan` / `WEAVR_BACKEND=gl|vulkan` and `--xwayland`.
- If Weavr didn't close cleanly last time, the next start offers **Restart in safe mode**.
- **Settings › Advanced › Graphics** shows the GPU, driver, display path and swapchain rebuild count, and lets you pick the renderer, XWayland, safe mode, the resize debounce and the NVIDIA explicit-sync workaround (applied on the next start; there are Restart buttons).

Old v1.x `settings.toml` files load unchanged; every new field has a default.

## [1.1] - 2026-12-08

- **Visual:** layer rotation (knob, 15° snap), flip, per-corner radius and shape presets, nine blend modes, a per-layer effect stack (chroma key, colour correction, `.cube` LUT, blur, drop shadow, sharpen) with presets, Move and Stinger transitions with easing curves and track mattes, a separate Portrait transition, Studio mode (preview/program), undo/redo, multi-select, copy/paste.
- **Browser source:** web pages as layers through WPE WebKit (`gst-plugin-wpe`): transparent overlays, custom CSS, page audio into the mixer, an Interact window, OBS-compatible `window.obsstudio` events, and offline widgets (lower third, countdown, ticker).
- **Audio:** per-source filter chain (gate, compressor, 3-band EQ, gain, limiter, polarity), pan/mono, sync offset, ducking, clock-drift correction, a master limiter, a monitoring (headphones) output, recording tracks 1–6 and a VOD mix.
- **Output:** auto-reconnect for dropped destinations, a replay buffer with ✂ Clip, multitrack MKV recordings with chapter markers, optional HEVC recording with its own encoder, and a v4l2loopback virtual camera.
- **Control:** hotkeys for every action (in-window, GlobalShortcuts portal, or Hyprland `bind` lines calling `weavr --action …`), and new control API requests for all of the above.

Old v1 `project.toml` / `settings.toml` files load unchanged; every new field has a default.

## [1.0] - 2026-12-07

First version: dual Landscape/Portrait canvases, scenes with Cut/Fade/Morph transitions, layers with transform, crop, corner radius and opacity, screen/camera/image/colour/text/media/audio sources, a mixer with gate and compressor, MKV recording with MP4 remux, several RTMP(S) destinations at once, NVENC with an x264 fallback, stream keys in the system keyring and a WebSocket control API.
