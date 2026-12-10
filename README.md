<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/weavr-logo-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/weavr-logo-light.svg">
  <img alt="Weavr" src="assets/brand/weavr-logo-light.svg" height="72">
</picture>

<p><strong>A live streaming and recording studio for Linux, written in Rust.</strong><br>
One window, two canvases (Landscape and Portrait), every destination at once.</p>

[![CI](https://github.com/PabloTheThinker/weavr/actions/workflows/ci.yml/badge.svg)](https://github.com/PabloTheThinker/weavr/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-1F6FEB)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-stable-1F6FEB?logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Platform](https://img.shields.io/badge/platform-Linux%20%C2%B7%20Wayland-555)](docs/installation.md)
[![Status](https://img.shields.io/badge/status-alpha%20%E2%80%93%20untested%20on%20real%20hardware-FF9F0A)](docs/status.md)

<a href="#install">Install</a> ·
<a href="docs/user-guide.md">User guide</a> ·
<a href="docs/troubleshooting.md">Troubleshooting</a> ·
<a href="docs/architecture.md">Architecture</a> ·
<a href="CONTRIBUTING.md">Contributing</a> ·
<a href="CHANGELOG.md">Changelog</a>

</div>

<br>

![Weavr: scenes and layers on the left, the Landscape and Portrait canvases in the centre, outputs and the inspector on the right](docs/screenshots/studio.png)

> [!WARNING]
> **Weavr is alpha software and has never been run on real hardware.** It is built and tested in a headless Linux sandbox (aarch64, software Vulkan, no display). It has not yet been launched on an NVIDIA GPU, on Hyprland, or against a real camera, portal or streaming service. Expect first-run bugs, and please [report them](https://github.com/PabloTheThinker/weavr/issues/new/choose). See [docs/status.md](docs/status.md) for exactly what is and isn't verified.

## Why Weavr

Linux streamers have OBS, which can do anything but asks you to wire it all yourself. Weavr is a calmer take inspired by [Meld Studio](https://meldstudio.co): one window, one job per panel, and a design that stays out of the way.

- **Built for vertical and horizontal at once.** Every scene has a 16:9 Landscape and a 9:16 Portrait canvas. Stream YouTube in landscape and TikTok in portrait from the same scene, with one set of sources.
- **Native to Linux.** Rust, wgpu (Vulkan), GStreamer and PipeWire, with xdg-desktop-portal screen capture and Hyprland key binds. No Electron, no libobs, no plugins to install.
- **Safe by default.** Stream keys live in your system keyring, recordings are crash-safe MKV, and a dropped destination reconnects on its own without touching the others.

## Features

| | |
|---|---|
| **Canvases & scenes** | Landscape 16:9 + Portrait 9:16 side by side · scenes with Cut, Fade, Morph, Move and Stinger transitions · Studio mode (preview → program) · undo/redo |
| **Sources** | Screen and window capture (portal, restore tokens) · V4L2 camera · image · colour · text · media file · browser pages (WPE WebKit) with offline widgets · microphone and desktop audio |
| **Layers** | Snap-to-edge drag and resize · rotation and flip · per-corner radius and shapes · nine blend modes · effect stack: chroma key, colour correction, `.cube` LUTs, blur, drop shadow, sharpen |
| **Audio** | Per-source filter chain (gate, compressor, 3-band EQ, limiter) · ducking · clock-drift correction · monitoring output · recording tracks 1–6 + VOD mix |
| **Output** | Several RTMP(S) destinations at once, each on its own canvas · auto-reconnect · NVENC with x264 fallback · MKV → MP4 recording · HEVC recording · replay buffer with ✂ Clip · chapter markers · virtual camera (v4l2loopback) |
| **Control** | Hotkeys for every action · `weavr --action` for Hyprland `bind` lines · local WebSocket [control API](docs/control-api.md) for Stream Deck-style tools |
| **Graphics guard** | NVIDIA + Wayland detection · debounced swapchain rebuilds · `--safe-mode` (XWayland) and `--backend gl` · crash recovery prompt |

<table>
  <tr>
    <td><img src="docs/screenshots/first-run.png" alt="First run: a welcome sheet with scene templates"></td>
    <td><img src="docs/screenshots/live.png" alt="Streaming live to Twitch with the End stream button and live timer"></td>
    <td><img src="docs/screenshots/settings.png" alt="Settings with a sidebar for Studio, Output and Advanced"></td>
  </tr>
  <tr>
    <td align="center"><sub>First run</sub></td>
    <td align="center"><sub>Live</sub></td>
    <td align="center"><sub>Settings</sub></td>
  </tr>
</table>

<sub>Screenshots are from the real app rendered in a headless X server with software Vulkan (lavapipe); the canvas content is a demo clip. On a real desktop fonts and spacing may differ slightly.</sub>

## Install

There are no prebuilt binaries yet. Weavr builds from source on any Linux with Rust stable, a recent GStreamer (1.24 or newer recommended), PipeWire and a Vulkan driver.

### Arch Linux / Omarchy

```bash
# Runtime: GStreamer, PipeWire, portals, Vulkan, keyring
sudo pacman -S --needed gstreamer gst-plugins-{base,good,bad,ugly} gst-plugin-pipewire gst-libav \
  pipewire pipewire-pulse wireplumber xdg-desktop-portal xdg-desktop-portal-hyprland xdg-desktop-portal-gtk \
  vulkan-icd-loader gnome-keyring libsecret fontconfig ttf-dejavu
# NVIDIA only: Vulkan + NVENC userspace
sudo pacman -S --needed nvidia-utils
# Build tools
sudo pacman -S --needed base-devel pkgconf git rustup && rustup default stable

git clone https://github.com/PabloTheThinker/weavr && cd weavr
makepkg -si        # builds and installs /usr/bin/weavr, the .desktop entry and icons
```

The `PKGBUILD` builds from the checked-out sources and is structured to become an AUR package (`weavr-studio`) once Weavr has been tested on real hardware.

### Other distributions (build from source)

Install the equivalents of: GStreamer core + base/good/bad/ugly/libav plugins and the PipeWire plugin, PipeWire with pulse, xdg-desktop-portal (+ your desktop's backend), the Vulkan loader, libxkbcommon, Wayland and fontconfig development files, and a Secret Service keyring. On Debian/Ubuntu:

```bash
sudo apt install build-essential pkg-config libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
  gstreamer1.0-plugins-{good,bad,ugly} gstreamer1.0-libav gstreamer1.0-pipewire \
  libxkbcommon-dev libwayland-dev fontconfig libvulkan1 mesa-vulkan-drivers
cargo build --release
./target/release/weavr
```

Optional extras (virtual camera, Browser source, NVENC checks) are covered in **[docs/installation.md](docs/installation.md)**.

## Quick start

1. Launch **Weavr**. The welcome sheet offers scene templates (Just Chatting, Gameplay + Cam, Coding) or a first source.
2. Add sources with **＋** next to Layers: Screen, Camera, Mic, Browser, Image, Text.
3. Arrange each layer on the Landscape and Portrait canvases; the Inspector on the right holds its settings.
4. Open **Settings › Stream destinations**, add Twitch, YouTube, TikTok or a custom RTMP(S) server, and pick a canvas for each. Keys go to your keyring.
5. Press **Record** or **Go Live**.

Useful flags:

```bash
weavr --safe-mode            # XWayland, for NVIDIA + Wayland crashes (see Troubleshooting)
weavr --list-actions         # names for hotkeys and Hyprland binds
weavr --action save_clip     # trigger an action in the running window
RUST_LOG=weavr=debug weavr   # verbose logs
```

The full walkthrough, keyboard shortcuts and Hyprland bind examples are in the **[user guide](docs/user-guide.md)**.

## Documentation

| | |
|---|---|
| [Installation](docs/installation.md) | Full dependency list, GStreamer element check, virtual camera, packaging |
| [User guide](docs/user-guide.md) | Scenes, layers, effects, audio, outputs, hotkeys, config files |
| [Browser source](docs/browser-source.md) | Web overlays, Interact window, built-in widgets, limitations |
| [Control API](docs/control-api.md) | WebSocket requests and the `weavr --action` CLI |
| [Troubleshooting](docs/troubleshooting.md) | NVIDIA on Wayland, known risks, how to file a useful log |
| [Architecture](docs/architecture.md) | Module map, frame path, zero-copy plan |
| [Status](docs/status.md) | What is implemented, verified and still TODO |
| [Brand](docs/brand.md) | Logo files and usage |

## Roadmap

Weavr already streams to any RTMP(S) server with a stream key. Next, in order:

1. **Real-hardware smoke test** on Twitch, YouTube, Kick and X with stream keys (RTMPS), and the first round of fixes.
2. **Platform presets with limits and pre-flight checks** (bitrate, keyframe interval, audio caps per service) so a stream is never silently rejected.
3. **Per-destination encoders**, so Twitch and YouTube can each get the right bitrate from the same canvas.
4. **Connect Account** sign-in, starting with Twitch (no client secret needed), then Kick, then YouTube once Google verification is done. X stays stream-key only unless API access is granted.
5. Twitch Enhanced Broadcasting and YouTube HEVC over Enhanced RTMP; platform chat after Connect.
6. Zero-copy GPU path (DMA-BUF in, NVENC out) to cut CPU cost at 1080p60.

See [docs/status.md](docs/status.md) for the full TODO list.

## Contributing

Bug reports from real hardware are the most valuable contribution right now, especially from NVIDIA, AMD and Intel GPUs on Hyprland, KDE and GNOME. Please use the [bug report form](https://github.com/PabloTheThinker/weavr/issues/new?template=bug_report.yml); it asks for your GPU, driver and compositor.

Code contributions are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) for the build, test and style rules, and our [Code of Conduct](CODE_OF_CONDUCT.md). To report a security issue privately, see [SECURITY.md](SECURITY.md).

## License

Weavr is released under the [MIT License](LICENSE).

## Credits

- [Inter](https://rsms.me/inter/) by Rasmus Andersson, bundled under the [SIL Open Font License 1.1](assets/fonts/Inter-OFL.txt).
- [Phosphor Icons](https://phosphoricons.com) (MIT), via `egui-phosphor`.
- [egui](https://github.com/emilk/egui) and [wgpu](https://wgpu.rs); a patched copy of `egui-wgpu` 0.38 is vendored in [`vendor/egui-wgpu`](vendor/egui-wgpu) under its original MIT OR Apache-2.0 license.
- [GStreamer](https://gstreamer.freedesktop.org), [PipeWire](https://pipewire.org) and [WPE WebKit](https://wpewebkit.org), used at run time.
- Inspired by [Meld Studio](https://meldstudio.co) and [OBS Studio](https://obsproject.com). Weavr is an independent project and is not affiliated with either.
