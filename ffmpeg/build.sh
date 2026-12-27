#!/usr/bin/env bash
# Builds the cut-down FFmpeg the Windows app ships: H.264 (and HEVC) decoding on the GPU, nothing
# else. LGPL-2.1-or-later, as separate DLLs. Runs on Linux or WSL; needs git, make, gcc, curl, xz.
#
#   ./build.sh              H.264 and HEVC
#   HEVC=0 ./build.sh       H.264 only (see the patent note in docs/PLAN.md)
set -euo pipefail

FFMPEG_TAG=n8.1.4
FFMPEG_COMMIT=b591b1fc0f69af869a2462963b96ef8aeeb456b6
MINGW=llvm-mingw-20261215-ucrt-ubuntu-22.04-x86_64
MINGW_SHA256=7f4e94c4c3a22644d55d161c15c3c0cb4aae2373a83af87e460bb8c0af7058be
OUT="$(cd "$(dirname "$0")" && pwd)/out"
WORK="${WORK:-$HOME/.cache/phonecam-ffmpeg}"

mkdir -p "$WORK"
cd "$WORK"
if [ ! -d "$MINGW" ]; then
  curl -fsSLO "https://github.com/mstorsjo/llvm-mingw/releases/download/20261215/$MINGW.tar.xz"
  echo "$MINGW_SHA256  $MINGW.tar.xz" | sha256sum -c -
  tar xJf "$MINGW.tar.xz"
  rm "$MINGW.tar.xz"
fi
if [ ! -d src ]; then
  git clone -q --depth 1 -b "$FFMPEG_TAG" https://github.com/FFmpeg/FFmpeg.git src
fi
[ "$(git -C src rev-parse HEAD)" = "$FFMPEG_COMMIT" ] || { echo "unexpected FFmpeg source" >&2; exit 1; }

export PATH="$WORK/$MINGW/bin:$PATH"
codecs=h264
hw=h264_d3d11va,h264_d3d11va2
if [ "${HEVC:-1}" = 1 ]; then
  codecs+=,hevc
  hw+=,hevc_d3d11va,hevc_d3d11va2
fi
rm -rf build install
mkdir build
cd build
# No x86 assembly: the GPU does the decoding, so the CPU routines are never the fast path.
../src/configure --prefix="$WORK/install" \
  --arch=x86_64 --target-os=mingw32 --enable-cross-compile --cross-prefix=x86_64-w64-mingw32- \
  --cc=x86_64-w64-mingw32-clang --host-cc=gcc \
  --enable-shared --disable-static --disable-debug --enable-small --disable-autodetect \
  --disable-everything --disable-programs --disable-doc --disable-network --disable-x86asm \
  --disable-avdevice --disable-avfilter --disable-avformat --disable-swscale --disable-swresample \
  --enable-d3d11va --enable-decoder="$codecs" --enable-hwaccel="$hw" >configure.log \
  || { tail -20 configure.log ffbuild/config.log; exit 1; }
make -s -j"${JOBS:-6}"
make -s install

rm -rf "$OUT"
mkdir -p "$OUT"
cp -r "$WORK/install/include" "$OUT/"
cp "$WORK/install/bin/"av*-*.dll "$WORK/src/COPYING.LGPLv2.1" "$OUT/"
for lib in avcodec avutil; do cp "$WORK/install/lib/lib$lib.dll.a" "$OUT/$lib.lib"; done
x86_64-w64-mingw32-strip "$OUT"/*.dll
# The LGPL asks for the source next to the DLLs; every release carries it.
git -C "$WORK/src" archive --prefix="ffmpeg-$FFMPEG_TAG/" HEAD | xz -T0 >"$OUT/ffmpeg-source.tar.xz"
ls -l "$OUT"
