#!/usr/bin/env bash
set -euo pipefail

TARGET="${1:?Usage: build-minimal-ffmpeg.sh <rust-target-triple>}"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CACHE_VERSION="$(tr -d '[:space:]' < "$REPO_ROOT/core/prpr-avc/ffmpeg-version")"
FFMPEG_COMMIT="140fd653aed8cad774f991ba083e2d01e86420c7"
LIBS_ROOT="${PRPR_AVC_LIBS:-$REPO_ROOT/core/prpr-avc/static-lib}"
if command -v cygpath >/dev/null 2>&1; then
  LIBS_ROOT="$(cygpath -u "$LIBS_ROOT")"
fi
OUT_DIR="$LIBS_ROOT/$TARGET"

if [ -f "$OUT_DIR/.version" ] && [ "$(tr -d '[:space:]' < "$OUT_DIR/.version")" = "$CACHE_VERSION" ]; then
  if [ -f "$OUT_DIR/libavcodec.a" ] || [ -f "$OUT_DIR/avcodec.lib" ]; then
    echo "[ffmpeg-min] Cache hit for $TARGET ($CACHE_VERSION)"
    exit 0
  fi
fi

TEMP_ROOT="${RUNNER_TEMP:-/tmp}"
if command -v cygpath >/dev/null 2>&1; then
  TEMP_ROOT="$(cygpath -u "$TEMP_ROOT")"
fi
WORK_DIR="$TEMP_ROOT/philive-ffmpeg-build-$TARGET"
SRC_DIR="$WORK_DIR/src"
BUILD_DIR="$WORK_DIR/build"
PREFIX_DIR="$WORK_DIR/prefix"
rm -rf "$WORK_DIR"
mkdir -p "$SRC_DIR" "$BUILD_DIR" "$PREFIX_DIR" "$OUT_DIR"

echo "[ffmpeg-min] Fetching FFmpeg $FFMPEG_COMMIT for $TARGET..."
curl -fsSL --retry 4 "https://github.com/FFmpeg/FFmpeg/archive/${FFMPEG_COMMIT}.tar.gz" \
  | tar -xz -C "$SRC_DIR" --strip-components=1

PREFIX_FLAG="$PREFIX_DIR"
if command -v cygpath >/dev/null 2>&1; then
  PREFIX_FLAG="$(cygpath -m "$PREFIX_DIR")"
fi

COMMON_FLAGS=(
  --prefix="$PREFIX_FLAG"
  --enable-static
  --disable-shared
  --enable-pic
  --enable-small
  --disable-programs
  --disable-doc
  --disable-avdevice
  --disable-avfilter
  --disable-network
  --disable-autodetect
  --disable-hwaccels
  --disable-iconv
  --disable-zlib
  --disable-bzlib
  --disable-lzma
  --disable-sdl2
  --disable-xlib
  --disable-vaapi
  --disable-vdpau
  --disable-videotoolbox
  --disable-audiotoolbox
  --disable-mediacodec
  --disable-vulkan
  --disable-everything
  --enable-protocol=file
  --enable-demuxer=mov,matroska,avi,flv,mpegts,mpegps,ogg,mp3,wav,flac,aac,h264,hevc,ivf
  --enable-parser=h264,hevc,vp8,vp9,av1,mpeg4video,mpegaudio,aac,vorbis,opus,flac
  --enable-decoder=h264,hevc,vp8,vp9,mpeg4,mjpeg,aac,mp3,mp3float,vorbis,opus,flac,pcm_s16le,pcm_s24le,pcm_f32le
  --enable-bsf=h264_mp4toannexb,hevc_mp4toannexb,aac_adtstoasc,extract_extradata
)

PLATFORM_FLAGS=()

case "$TARGET" in
  x86_64-pc-windows-msvc)
    PLATFORM_FLAGS+=(--toolchain=msvc --target-os=win64 --arch=x86_64 --disable-x86asm --disable-inline-asm --extra-cflags="-MD")
    ;;
  i686-pc-windows-msvc)
    PLATFORM_FLAGS+=(--toolchain=msvc --target-os=win32 --arch=x86_32 --disable-x86asm --disable-inline-asm --extra-cflags="-MD")
    ;;
  aarch64-pc-windows-msvc)
    PLATFORM_FLAGS+=(--toolchain=msvc --enable-cross-compile --target-os=win64 --arch=aarch64 --disable-asm --disable-inline-asm --extra-cflags="-MD")
    ;;
  x86_64-unknown-linux-gnu)
    PLATFORM_FLAGS+=(--target-os=linux --arch=x86_64 --cc=gcc --ar=ar --ranlib=ranlib --strip=strip --disable-x86asm)
    ;;
  i686-unknown-linux-gnu)
    PLATFORM_FLAGS+=(
      --enable-cross-compile
      --target-os=linux
      --arch=x86_32
      --cc="gcc -m32"
      --ar=ar
      --ranlib=ranlib
      --strip=strip
      --disable-x86asm
      --disable-inline-asm
    )
    ;;
  aarch64-unknown-linux-gnu)
    if command -v aarch64-linux-gnu-gcc >/dev/null 2>&1; then
      PLATFORM_FLAGS+=(
        --enable-cross-compile
        --target-os=linux
        --arch=aarch64
        --cross-prefix=aarch64-linux-gnu-
      )
    else
      PLATFORM_FLAGS+=(
        --enable-cross-compile
        --target-os=linux
        --arch=aarch64
        --cc="clang --target=aarch64-linux-gnu"
        --cxx="clang++ --target=aarch64-linux-gnu"
        --ar=llvm-ar
        --ranlib=llvm-ranlib
        --strip=llvm-strip
        --nm=llvm-nm
      )
    fi
    ;;
  aarch64-apple-darwin)
    SDK_PATH="$(xcrun --sdk macosx --show-sdk-path)"
    PLATFORM_FLAGS+=(
      --enable-cross-compile
      --target-os=darwin
      --arch=arm64
      --cc="clang -arch arm64"
      --cxx="clang++ -arch arm64"
      --as="clang -arch arm64"
      --sysroot="$SDK_PATH"
      --extra-cflags="-mmacosx-version-min=11.0"
      --extra-ldflags="-mmacosx-version-min=11.0"
    )
    ;;
  x86_64-apple-darwin)
    SDK_PATH="$(xcrun --sdk macosx --show-sdk-path)"
    PLATFORM_FLAGS+=(
      --enable-cross-compile
      --target-os=darwin
      --arch=x86_64
      --cc="clang -arch x86_64"
      --cxx="clang++ -arch x86_64"
      --as="clang -arch x86_64"
      --sysroot="$SDK_PATH"
      --disable-x86asm
      --extra-cflags="-mmacosx-version-min=10.15"
      --extra-ldflags="-mmacosx-version-min=10.15"
    )
    ;;
  aarch64-apple-ios)
    SDK_PATH="$(xcrun --sdk iphoneos --show-sdk-path)"
    PLATFORM_FLAGS+=(
      --enable-cross-compile
      --target-os=darwin
      --arch=arm64
      --cc="xcrun -sdk iphoneos clang -arch arm64"
      --cxx="xcrun -sdk iphoneos clang++ -arch arm64"
      --as="xcrun -sdk iphoneos clang -arch arm64"
      --ar="xcrun -sdk iphoneos ar"
      --ranlib="xcrun -sdk iphoneos ranlib"
      --strip="xcrun -sdk iphoneos strip"
      --sysroot="$SDK_PATH"
      --disable-asm
      --extra-cflags="-miphoneos-version-min=13.0"
      --extra-ldflags="-miphoneos-version-min=13.0"
    )
    ;;
  x86_64-apple-ios)
    SDK_PATH="$(xcrun --sdk iphonesimulator --show-sdk-path)"
    PLATFORM_FLAGS+=(
      --enable-cross-compile
      --target-os=darwin
      --arch=x86_64
      --cc="xcrun -sdk iphonesimulator clang -target x86_64-apple-ios13.0-simulator"
      --cxx="xcrun -sdk iphonesimulator clang++ -target x86_64-apple-ios13.0-simulator"
      --as="xcrun -sdk iphonesimulator clang -target x86_64-apple-ios13.0-simulator"
      --ar="xcrun -sdk iphonesimulator ar"
      --ranlib="xcrun -sdk iphonesimulator ranlib"
      --strip="xcrun -sdk iphonesimulator strip"
      --sysroot="$SDK_PATH"
      --disable-x86asm
      --disable-inline-asm
    )
    ;;
  aarch64-linux-android)
    NDK="${ANDROID_NDK_HOME:-${ANDROID_NDK:?ANDROID_NDK_HOME required}}"
    if command -v cygpath >/dev/null 2>&1; then NDK="$(cygpath -m "$NDK")"; fi
    HOST_TAG="linux-x86_64"
    case "$(uname -s)" in
      Darwin) HOST_TAG="darwin-x86_64" ;;
      MINGW*|MSYS*|CYGWIN*) HOST_TAG="windows-x86_64" ;;
    esac
    TC="$NDK/toolchains/llvm/prebuilt/$HOST_TAG"
    if [ "$HOST_TAG" = "windows-x86_64" ]; then
      ANDROID_CC="$TC/bin/clang --target=aarch64-linux-android26"
      ANDROID_CXX="$TC/bin/clang++ --target=aarch64-linux-android26"
    else
      ANDROID_CC="$TC/bin/aarch64-linux-android26-clang"
      ANDROID_CXX="$TC/bin/aarch64-linux-android26-clang++"
    fi
    PLATFORM_FLAGS+=(
      --enable-cross-compile
      --target-os=android
      --arch=aarch64
      --cc="$ANDROID_CC"
      --cxx="$ANDROID_CXX"
      --ar="$TC/bin/llvm-ar"
      --ranlib="$TC/bin/llvm-ranlib"
      --strip="$TC/bin/llvm-strip"
      --nm="$TC/bin/llvm-nm"
      --sysroot="$TC/sysroot"
    )
    ;;
  armv7-linux-androideabi)
    NDK="${ANDROID_NDK_HOME:-${ANDROID_NDK:?ANDROID_NDK_HOME required}}"
    if command -v cygpath >/dev/null 2>&1; then NDK="$(cygpath -m "$NDK")"; fi
    HOST_TAG="linux-x86_64"
    case "$(uname -s)" in
      Darwin) HOST_TAG="darwin-x86_64" ;;
      MINGW*|MSYS*|CYGWIN*) HOST_TAG="windows-x86_64" ;;
    esac
    TC="$NDK/toolchains/llvm/prebuilt/$HOST_TAG"
    if [ "$HOST_TAG" = "windows-x86_64" ]; then
      ANDROID_CC="$TC/bin/clang --target=armv7a-linux-androideabi26"
      ANDROID_CXX="$TC/bin/clang++ --target=armv7a-linux-androideabi26"
    else
      ANDROID_CC="$TC/bin/armv7a-linux-androideabi26-clang"
      ANDROID_CXX="$TC/bin/armv7a-linux-androideabi26-clang++"
    fi
    PLATFORM_FLAGS+=(
      --enable-cross-compile
      --target-os=android
      --arch=arm
      --cpu=armv7-a
      --cc="$ANDROID_CC"
      --cxx="$ANDROID_CXX"
      --ar="$TC/bin/llvm-ar"
      --ranlib="$TC/bin/llvm-ranlib"
      --strip="$TC/bin/llvm-strip"
      --nm="$TC/bin/llvm-nm"
      --sysroot="$TC/sysroot"
      --disable-asm
      --extra-cflags="-march=armv7-a -mfloat-abi=softfp -mfpu=neon"
    )
    ;;
  aarch64-unknown-linux-ohos)
    OHOS_NATIVE="${OHOS_NDK_HOME:?OHOS_NDK_HOME required}/native"
    if command -v cygpath >/dev/null 2>&1; then OHOS_NATIVE="$(cygpath -m "$OHOS_NATIVE")"; fi
    LLVM="$OHOS_NATIVE/llvm"
    SYSROOT="$OHOS_NATIVE/sysroot"
    PLATFORM_FLAGS+=(
      --enable-cross-compile
      --target-os=linux
      --arch=aarch64
      --cc="$LLVM/bin/clang --target=aarch64-linux-ohos --sysroot=$SYSROOT"
      --cxx="$LLVM/bin/clang++ --target=aarch64-linux-ohos --sysroot=$SYSROOT"
      --ar="$LLVM/bin/llvm-ar"
      --ranlib="$LLVM/bin/llvm-ranlib"
      --strip="$LLVM/bin/llvm-strip"
      --nm="$LLVM/bin/llvm-nm"
      --sysroot="$SYSROOT"
    )
    ;;
  *)
    echo "Unsupported FFmpeg target: $TARGET" >&2
    exit 1
    ;;
esac

if [[ "$(uname -s)" =~ ^(MINGW|MSYS|CYGWIN) ]] && ! command -v gcc >/dev/null 2>&1 && command -v clang >/dev/null 2>&1; then
  PLATFORM_FLAGS+=(--host-cc="clang --target=x86_64-pc-windows-msvc")
fi

cd "$SRC_DIR"
./configure "${COMMON_FLAGS[@]}" "${PLATFORM_FLAGS[@]}"
JOBS="$(getconf _NPROCESSORS_ONLN 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)"
if [[ "$TARGET" == *-windows-msvc ]]; then
  make -j"$JOBS" CCDEP=: CXXDEP=: ASDEP=: HOSTCCDEP=:
else
  make -j"$JOBS"
fi
make install

for lib in avcodec avformat avutil swresample swscale; do
  if [ -f "$PREFIX_DIR/lib/lib${lib}.a" ]; then
    cp -f "$PREFIX_DIR/lib/lib${lib}.a" "$OUT_DIR/lib${lib}.a"
  fi
  if [ -f "$PREFIX_DIR/lib/${lib}.lib" ]; then
    cp -f "$PREFIX_DIR/lib/${lib}.lib" "$OUT_DIR/${lib}.lib"
  elif [ -f "$PREFIX_DIR/lib/lib${lib}.a" ] && [[ "$TARGET" == *-windows-msvc ]]; then
    cp -f "$PREFIX_DIR/lib/lib${lib}.a" "$OUT_DIR/${lib}.lib"
  fi
done

printf '%s\n' "$CACHE_VERSION" > "$OUT_DIR/.version"
ls -lh "$OUT_DIR"
rm -rf "$WORK_DIR"
