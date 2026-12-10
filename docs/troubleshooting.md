# Troubleshooting

Start with [NVIDIA on Wayland](troubleshooting.md#nvidia-on-wayland-hyprland) if Weavr closes when its window is resized or tiled.

## Known risks (NVIDIA + Hyprland)

1. **wgpu on Vulkan with the NVIDIA driver.** (See also [Troubleshooting › NVIDIA](troubleshooting.md#nvidia-on-wayland-hyprland) for the 620-series swapchain bugs and safe mode.) Weavr defaults to `WGPU_BACKEND=vulkan` and `WGPU_POWER_PREF=high`. It needs `nvidia-utils` (the Vulkan ICD) and `nvidia_drm.modeset=1`, which Omarchy sets. If the window fails to open or flickers, try `WGPU_BACKEND=gl ./target/release/weavr`. Older drivers paired with newer Hyprland can show explicit-sync or present glitches, so keep the driver at version 555 or newer. Since the compositor and egui share one wgpu device, a device loss (driver reset) will crash the app. Device-loss recovery is not handled.
2. **Screen capture on NVIDIA.** xdg-desktop-portal-hyprland hands out DMA-BUFs, and NVIDIA's modifier support has historically caused black or garbled frames. Weavr sets `always-copy=true` on `pipewiresrc` and converts in system memory, which trades CPU for robustness. If capture is black, update `xdg-desktop-portal-hyprland` and `pipewire`, and check `RUST_LOG=debug` for caps negotiation errors.
3. **Portal picker and restore tokens.** The first capture shows Hyprland's share picker. Weavr asks for a persistent restore token so later launches skip it. XDPH only issues one if you tick "Allow restore token" in the picker, or set `screencopy { allow_token_by_default = true }` in `~/.config/hypr/xdph.conf`.
4. **NVENC detection.** Weavr checks that `nvh264enc` (then `nvcudah264enc`; `nvh265enc` for HEVC recordings) can reach READY, which opens CUDA. A mismatch between the kernel module and `nvidia-utils` after an update (fixed by rebooting) makes it fall back to x264/x265 quietly. The top bar shows which encoder is in use. An HEVC recording plus two streamed canvases means three NVENC sessions; current drivers allow that on a GeForce card.
5. **CPU cost of the copy path.** Both canvases at 1080p60 mean about 1 GB/s of readback plus CPU colour conversion; browser pages, the replay buffer and the virtual camera (YUY2 conversion) add to it. Watch the drop counter and use 30 fps, fewer pages or one canvas if it climbs.
6. **Browser source (WPE) on NVIDIA.** WPE renders pages with EGL; on some NVIDIA setups it may fail to create a context or fall back to slow software rendering. If pages stay blank, run with `RUST_LOG=weavr=debug GST_DEBUG=wpe*:4` and try `LIBGL_ALWAYS_SOFTWARE=1` for a quick check.
7. **Hidden window.** Compositing and encoding run on their own thread, so switching workspaces doesn't stop the stream. Only the preview stops repainting. By design, but untested on Hyprland.
8. **Keyring.** If no Secret Service is running or unlocked, saving a key shows an error and Go Live refuses to start. It never falls back to plain text. On Omarchy, make sure `gnome-keyring-daemon` starts with the session.
9. **File chooser** needs `xdg-desktop-portal-gtk`. Without it, type paths into the fields.
10. **Global hotkeys on Hyprland.** Weavr does not use the GlobalShortcuts portal on Hyprland and prints `exec, weavr --action …` binds instead (see [Keyboard shortcuts](user-guide.md#keyboard-shortcuts-and-hyprland-binds)). They need the control API on (default port 4456).
11. **Virtual camera.** Needs `v4l2loopback-dkms` built for your kernel. With `exclusive_caps=1`, Chrome-based apps only list the camera while Weavr is sending; start it before opening the call.
12. **Audio devices.** The monitor output opens on a helper thread so the mix never stalls, but device names come from PipeWire through GstDeviceMonitor and can change after a reboot; re-pick the device if monitoring goes quiet. Drift correction resamples each capture device by at most ±0.5 %; a device further off than that (rare) will still drift.

---


## NVIDIA on Wayland (Hyprland)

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
