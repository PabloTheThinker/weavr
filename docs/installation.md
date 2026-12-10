# Installing Weavr

> Weavr is alpha software and has not yet been run on real hardware. These steps are written for Arch Linux and Omarchy (Hyprland); other distributions need the equivalent GStreamer, PipeWire, portal and Vulkan packages.


## 1. Runtime and build dependencies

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

## 2. Check that the important GStreamer elements exist

```bash
for e in nvh264enc nvh265enc x264enc x265enc avenc_aac rtmp2sink flvmux matroskamux mp4mux pipewiresrc pulsesrc v4l2src v4l2sink wpesrc; do
  printf '%-14s' "$e"; gst-inspect-1.0 "$e" >/dev/null 2>&1 && echo ok || echo MISSING
done
vulkaninfo --summary | grep -i deviceName   # needs vulkan-tools; should list the RTX 3060
```

`nvh264enc` comes from the `nvcodec` plugin in gst-plugins-bad. It loads CUDA and NVENC from `nvidia-utils` at runtime. If it shows as MISSING, Weavr falls back to x264 on its own (x265 for HEVC recordings). `wpesrc` is only needed for the Browser source.

## 3. Build and run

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

## 4. Optional: install as a package (puts it in the launcher)

```bash
cd weavr
makepkg -si      # builds from the local checkout, installs /usr/bin/weavr + weavr.desktop + icon
```
