# Maintainer: Pablo Navarro <pablo@vektraindustries.com>
# Local build: run `makepkg -si` in the project folder (it builds from the
# checked-out sources; no download needed).
pkgname=weavr-studio
pkgver=0.1.0
pkgrel=1
pkgdesc="Meld Studio-style live streaming and recording studio for Linux (Wayland), written in Rust"
arch=('x86_64')
url="https://pablothethinker.com"
license=('MIT')
depends=(
  'gstreamer' 'gst-plugins-base' 'gst-plugins-good' 'gst-plugins-bad' 'gst-plugins-ugly'
  'gst-plugin-pipewire' 'gst-libav'
  'pipewire' 'pipewire-pulse' 'wireplumber'
  'xdg-desktop-portal' 'xdg-desktop-portal-hyprland'
  'vulkan-icd-loader' 'fontconfig' 'libxkbcommon' 'wayland' 'dbus'
)
optdepends=(
  'nvidia-utils: NVENC hardware encoding and Vulkan on NVIDIA'
  'gnome-keyring: Secret Service keyring for stream keys'
  'kwallet: alternative Secret Service keyring'
  'v4l-utils: camera diagnostics'
  'gst-plugin-wpe: Browser source (WPE WebKit)'
  'v4l2loopback-dkms: virtual camera (Weavr as a webcam)'
  'xdg-desktop-portal-gtk: file picker for images, media, LUTs and stingers'
)
makedepends=('cargo' 'pkgconf')  # satisfied by rustup or rust
provides=('weavr-studio')
conflicts=()
options=(!lto)
source=()
sha256sums=()

_srcdir() { echo "${startdir}"; }

prepare() {
  cd "$(_srcdir)"
  export RUSTUP_TOOLCHAIN=stable
  cargo fetch --locked --target "$(rustc -vV | sed -n 's/host: //p')"
}

build() {
  cd "$(_srcdir)"
  export RUSTUP_TOOLCHAIN=stable
  export CARGO_TARGET_DIR="${srcdir}/target"
  cargo build --frozen --release
}

check() {
  cd "$(_srcdir)"
  export RUSTUP_TOOLCHAIN=stable
  export CARGO_TARGET_DIR="${srcdir}/target"
  cargo test --frozen --release --lib
}

package() {
  cd "$(_srcdir)"
  # The binary is named `weavr` (the crate name).
  install -Dm755 "${srcdir}/target/release/weavr" "${pkgdir}/usr/bin/weavr"
  install -Dm644 packaging/weavr.desktop "${pkgdir}/usr/share/applications/weavr.desktop"
  install -Dm644 packaging/weavr.svg "${pkgdir}/usr/share/icons/hicolor/scalable/apps/weavr.svg"
  install -Dm644 README.md "${pkgdir}/usr/share/doc/${pkgname}/README.md"
}
