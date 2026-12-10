# Contributing to Weavr

Thanks for helping! Weavr is a young project maintained by one person, so small, focused contributions are easiest to review.

## The most useful thing right now: real-hardware reports

Weavr has only been built and tested in a headless sandbox. If you run it on a real desktop, whether it works or not, please open an issue with the [bug report form](https://github.com/PabloTheThinker/weavr/issues/new?template=bug_report.yml). It asks for your GPU, driver, compositor and logs, which is exactly what is needed. See [docs/troubleshooting.md](docs/troubleshooting.md) for how to collect a useful log.

## Before you start

- For anything bigger than a small fix, open an issue first so we can agree on the approach.
- Check the [roadmap](README.md#roadmap) and [docs/status.md](docs/status.md) to see what is planned.
- By contributing, you agree that your contributions are licensed under the [MIT License](LICENSE), and you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Building

You need Rust stable and the system packages listed in [docs/installation.md](docs/installation.md) (GStreamer with its development headers, PipeWire, the xdg portals, a Vulkan driver).

```bash
git clone https://github.com/PabloTheThinker/weavr && cd weavr
cargo build
RUST_LOG=weavr=debug,warn GST_DEBUG=2 cargo run --release
```

## Tests and checks

CI runs these on every pull request; please run them locally first:

```bash
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --no-fail-fast
```

- The GPU tests (`tests/gpu_compositor.rs`, `tests/gpu_visual.rs`) run on any Vulkan driver, including Mesa's software driver (lavapipe, `mesa-vulkan-drivers`). Without an adapter they print "skipping" and pass.
- The GStreamer tests (`tests/gst_output.rs`) need x264, x265, `avenc_aac`, `rtmp2sink` and the muxers; missing elements are skipped.
- The browser tests are `#[ignore]`d. Run them with `cargo test --test browser_render -- --ignored` (needs `gst-plugin-wpe`). In a container without a user namespace add `WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1`. On Mesa llvmpipe the process can abort in libLLVM's exit handlers *after* both tests report ok; that is a Mesa exit-time issue, not a test failure.
- Keep pure logic (layout maths, DSP, transitions, config) in modules that can be unit-tested without a GPU or a desktop. See [docs/architecture.md](docs/architecture.md).

## Code style

- `rustfmt` with the repository's `rustfmt.toml` (long, flat lines are fine).
- No new `clippy` warnings.
- Prefer small, readable functions and comments that explain *why*.
- Never log or persist stream keys or other secrets.

## UI and design rules

Weavr follows one small design system (see `src/ui/theme.rs`):

- Graphite neutrals, and **one** accent: Signal Blue `#1F6FEB` for fills, `#589BFF` for blue text and icons on dark.
- Red `#FF453A` only for LIVE and REC. Green only for the tally and healthy meters. Amber only for warnings.
- No gradients, glows or glass. Inter for text, Phosphor for icons.
- Use the shared controls in `theme.rs` (segmented control, number field, switch, list row) instead of styling widgets by hand.
- Include before/after screenshots in UI pull requests.

## Commits and pull requests

- One logical change per pull request; keep unrelated formatting changes out.
- Write commit messages in the imperative ("Add Kick preset"), with a short body explaining why when it isn't obvious.
- Update `README.md`, `docs/` and `CHANGELOG.md` when behaviour changes.
