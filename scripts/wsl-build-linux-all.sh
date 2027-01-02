#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:-0.4.0}"
WIN_REPO="/mnt/d/.dev/philive"
WORK_ROOT="/tmp/philive-linux-build"

if [ "$(id -u)" -eq 0 ]; then
  export DEBIAN_FRONTEND=noninteractive
  rm -f /etc/apt/sources.list.d/*redis* || true
  if ! dpkg --print-foreign-architectures | grep -qx i386; then
    dpkg --add-architecture i386
  fi
  if ! dpkg --print-foreign-architectures | grep -qx arm64; then
    if [ -f /etc/apt/sources.list.d/ubuntu.sources ] && ! grep -q '^Architectures:' /etc/apt/sources.list.d/ubuntu.sources; then
      sed -i 's/^Types: deb$/Types: deb\nArchitectures: amd64 i386/' /etc/apt/sources.list.d/ubuntu.sources
    fi
    cat <<'EOF' >/etc/apt/sources.list.d/arm64-ports.list
deb [arch=arm64] http://ports.ubuntu.com/ubuntu-ports noble main restricted universe multiverse
deb [arch=arm64] http://ports.ubuntu.com/ubuntu-ports noble-updates main restricted universe multiverse
deb [arch=arm64] http://ports.ubuntu.com/ubuntu-ports noble-security main restricted universe multiverse
EOF
    dpkg --add-architecture arm64
  else
    if [ -f /etc/apt/sources.list.d/ubuntu.sources ]; then
      sed -i 's/^Architectures: amd64$/Architectures: amd64 i386/' /etc/apt/sources.list.d/ubuntu.sources || true
    fi
  fi
  apt-get update || true
  apt-get install -y pkg-config make curl tar rsync gcc-multilib libc6-dev-i386 \
    libc6-dev:arm64 libgcc-13-dev:arm64 \
    libasound2-dev libasound2-dev:i386 libasound2-dev:arm64 \
    libwayland-dev libwayland-dev:i386 libwayland-dev:arm64 clang llvm lld || true
  exec su - ubuntu -c "bash '$WIN_REPO/scripts/wsl-build-linux-all.sh' '$VERSION'"
fi

export PATH="$HOME/.cargo/bin:$PATH"
export PHILIVE_VERSION="$VERSION"

rustup target add x86_64-unknown-linux-gnu i686-unknown-linux-gnu aarch64-unknown-linux-gnu

mkdir -p "$WORK_ROOT"
rsync -a --delete \
  --exclude='target' \
  --exclude='release' \
  --exclude='.git' \
  --exclude='platforms/ohos/entry/build' \
  --exclude='platforms/ohos/.hvigor' \
  --exclude='platforms/ohos/oh_modules' \
  --exclude='platforms/android/build*' \
  "$WIN_REPO/" "$WORK_ROOT/"

cd "$WORK_ROOT"

# 1. Build minimal static FFmpeg for all 3 Linux targets + i686 Windows MSVC static libs!
for T in x86_64-unknown-linux-gnu i686-unknown-linux-gnu aarch64-unknown-linux-gnu; do
  bash scripts/build-minimal-ffmpeg.sh "$T"
done

# Sync built Linux static FFmpeg back to Windows repo cache for reuse
mkdir -p "$WIN_REPO/core/prpr-avc/static-lib"
rsync -a "$WORK_ROOT/core/prpr-avc/static-lib/" "$WIN_REPO/core/prpr-avc/static-lib/"

# Also cross-compile i686-pc-windows-msvc minimal static FFmpeg using clang --target=i686-pc-windows-msvc + MSVC/SDK x86 libs!
I686_WIN_OUT="$WIN_REPO/core/prpr-avc/static-lib/i686-pc-windows-msvc"
CACHE_VERSION="$(tr -d '[:space:]' < "$WORK_ROOT/core/prpr-avc/ffmpeg-version")"
FFMPEG_COMMIT="140fd653aed8cad774f991ba083e2d01e86420c7"
if [ ! -f "$I686_WIN_OUT/.version" ] || [ ! -f "$I686_WIN_OUT/avcodec.lib" ]; then
  echo "[wsl] Cross-compiling minimal FFmpeg static libs for i686-pc-windows-msvc..."
  WIN_SDK_INC="/mnt/c/Program Files (x86)/Windows Kits/10/Include/10.0.26100.0"
  WIN_SDK_LIB="/mnt/c/Program Files (x86)/Windows Kits/10/Lib/10.0.26100.0"
  MSVC_INC="/mnt/c/Program Files (x86)/Microsoft Visual Studio/18/BuildTools/VC/Tools/MSVC/14.51.36231/include"
  MSVC_LIB="/mnt/c/Program Files (x86)/Microsoft Visual Studio/18/BuildTools/VC/Tools/MSVC/14.51.36231/lib/x86"
  FF_TMP="/tmp/philive-ffmpeg-win32"
  rm -rf "$FF_TMP"
  mkdir -p "$FF_TMP/src" "$FF_TMP/build" "$FF_TMP/prefix" "$I686_WIN_OUT"
  curl -fsSL --retry 4 "https://github.com/FFmpeg/FFmpeg/archive/${FFMPEG_COMMIT}.tar.gz" \
    | tar -xz -C "$FF_TMP/src" --strip-components=1
  cat <<WRAP > "$FF_TMP/win32-clang.sh"
#!/usr/bin/env bash
exec clang --target=i686-pc-windows-msvc -fuse-ld=lld \
  -Wno-deprecated-declarations -Wno-incompatible-pointer-types \
  -isystem "$MSVC_INC" \
  -isystem "$WIN_SDK_INC/ucrt" \
  -isystem "$WIN_SDK_INC/shared" \
  -isystem "$WIN_SDK_INC/um" \
  -L"$MSVC_LIB" \
  -L"$WIN_SDK_LIB/ucrt/x86" \
  -L"$WIN_SDK_LIB/um/x86" \
  "\$@"
WRAP
  chmod +x "$FF_TMP/win32-clang.sh"
  (
    cd "$FF_TMP/build"
    "$FF_TMP/src/configure" \
      --prefix="$FF_TMP/prefix" \
      --enable-cross-compile \
      --target-os=win32 \
      --arch=x86_32 \
      --cc="$FF_TMP/win32-clang.sh" \
      --ar=llvm-ar \
      --ranlib=llvm-ranlib \
      --strip=llvm-strip \
      --nm=llvm-nm \
      --enable-static --disable-shared --enable-small \
      --disable-programs --disable-doc --disable-avdevice --disable-avfilter \
      --disable-network --disable-autodetect --disable-hwaccels --disable-x86asm --disable-inline-asm \
      --disable-iconv --disable-zlib --disable-bzlib --disable-lzma --disable-sdl2 --disable-vulkan \
      --disable-everything \
      --enable-protocol=file \
      --enable-demuxer=mov,matroska,avi,flv,mpegts,mpegps,ogg,mp3,wav,flac,aac,h264,hevc,ivf \
      --enable-parser=h264,hevc,vp8,vp9,av1,mpeg4video,mpegaudio,aac,vorbis,opus,flac \
      --enable-decoder=h264,hevc,vp8,vp9,mpeg4,mjpeg,aac,mp3,mp3float,vorbis,opus,flac,pcm_s16le,pcm_s24le,pcm_f32le \
      --enable-bsf=h264_mp4toannexb,hevc_mp4toannexb,aac_adtstoasc,extract_extradata
    make -j"$(nproc)"
    make install
  ) || echo "[wsl] WARN: i686-pc-windows-msvc FFmpeg cross-compile skipped (will still build Linux 12 + Windows x86 PLS)"
  if [ -f "$FF_TMP/prefix/lib/libavcodec.a" ]; then
    for lib in avcodec avformat avutil swresample swscale; do
      cp -f "$FF_TMP/prefix/lib/lib${lib}.a" "$I686_WIN_OUT/${lib}.lib"
      cp -f "$FF_TMP/prefix/lib/lib${lib}.a" "$I686_WIN_OUT/lib${lib}.a"
    done
    printf '%s\n' "$CACHE_VERSION" > "$I686_WIN_OUT/.version"
    echo "[wsl] Built i686-pc-windows-msvc static FFmpeg successfully!"
  fi
  rm -rf "$FF_TMP"
fi

mkdir -p "$WIN_REPO/release"

build_linux_arch() {
  local ARCH="$1"
  local TRIPLE="$2"
  echo "[wsl] Building PLC, PLS, PLR, PLD, PLH, PLP for Linux $ARCH ($TRIPLE)..."
  (
    if [ "$ARCH" = "x86" ]; then
      export PKG_CONFIG_ALLOW_CROSS=1
      export PKG_CONFIG_PATH=/usr/lib/i386-linux-gnu/pkgconfig
      export CARGO_TARGET_I686_UNKNOWN_LINUX_GNU_LINKER=gcc
      export CFLAGS_i686_unknown_linux_gnu="-m32"
    elif [ "$ARCH" = "arm64" ]; then
      export PKG_CONFIG_ALLOW_CROSS=1
      export PKG_CONFIG_PATH=/usr/lib/aarch64-linux-gnu/pkgconfig
      if command -v aarch64-linux-gnu-gcc >/dev/null 2>&1; then
        export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc
        export CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc
        export AR_aarch64_unknown_linux_gnu=aarch64-linux-gnu-ar
      else
        cat <<'WRAP' > /tmp/aarch64-clang-linker.sh
#!/usr/bin/env bash
exec clang --target=aarch64-linux-gnu -fuse-ld=lld "$@"
WRAP
        chmod +x /tmp/aarch64-clang-linker.sh
        export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=/tmp/aarch64-clang-linker.sh
        export CC_aarch64_unknown_linux_gnu=/tmp/aarch64-clang-linker.sh
        export AR_aarch64_unknown_linux_gnu=llvm-ar
      fi
    fi

    cargo build --release --target "$TRIPLE" \
      -p philive-client \
      -p philive-server \
      -p philive-renderer \
      -p philive-dashboard \
      -p philive-hub \
      -p philive-player
    cargo build --release --target "$TRIPLE" -p philive-unified
  )
  cp -f "target/$TRIPLE/release/philive-client"    "$WIN_REPO/release/PLC-${VERSION}-linux-${ARCH}"
  cp -f "target/$TRIPLE/release/philive-server"    "$WIN_REPO/release/PLS-${VERSION}-linux-${ARCH}"
  cp -f "target/$TRIPLE/release/philive-renderer"  "$WIN_REPO/release/PLR-${VERSION}-linux-${ARCH}"
  cp -f "target/$TRIPLE/release/philive-dashboard" "$WIN_REPO/release/PLD-${VERSION}-linux-${ARCH}"
  cp -f "target/$TRIPLE/release/philive-hub"       "$WIN_REPO/release/PLH-${VERSION}-linux-${ARCH}"
  cp -f "target/$TRIPLE/release/philive-player"    "$WIN_REPO/release/PLP-${VERSION}-linux-${ARCH}"
  cp -f "target/$TRIPLE/release/philive-unified"   "$WIN_REPO/release/PLU-${VERSION}-linux-${ARCH}"
}

build_linux_arch "x86_64" "x86_64-unknown-linux-gnu"
build_linux_arch "x86"    "i686-unknown-linux-gnu"
build_linux_arch "arm64"  "aarch64-unknown-linux-gnu"

echo "WSL_LINUX_ALL_18_OK"
