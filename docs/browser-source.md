# Browser source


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
