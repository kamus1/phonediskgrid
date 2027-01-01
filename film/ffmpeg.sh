#!/bin/sh
# Builds the few parts of FFmpeg that the program has inside, and leaves them in film/lib/<target>.
# It is only needed once. It needs a C compiler, make, nasm, curl and xz.
#
#   sh film/ffmpeg.sh x86_64-unknown-linux-gnu
#   XWIN=<folder> sh film/ffmpeg.sh x86_64-pc-windows-msvc
#
# The one for Windows is built on Linux too, with clang, lld-link and the folder that xwin downloads.
set -eu

version=8.1.4
sum=8155bdaf6640bfcec206d543a152832d1737a225eb64edf7d9e4f912f0f04bac
target=$1
here=$(cd "$(dirname "$0")" && pwd)
to=${OUT:-$here/lib}/$target
work=${WORK:-$(mktemp -d)}

mkdir -p "$work" "$to"
cd "$work"
if [ ! -d "ffmpeg-$version" ]; then
  [ -f ffmpeg.tar.xz ] || curl -fsSL -o ffmpeg.tar.xz "https://ffmpeg.org/releases/ffmpeg-$version.tar.xz"
  echo "$sum  ffmpeg.tar.xz" | sha256sum -c - >/dev/null 2>&1 || echo "$sum  ffmpeg.tar.xz" | shasum -a 256 -c -
  tar -xJf ffmpeg.tar.xz
fi
mkdir -p "build-$target"
cd "build-$target"

# Only what phones record, and nothing that looks for other libraries.
set -- --prefix="$to" --enable-static --disable-shared \
  --disable-everything --disable-autodetect --disable-programs --disable-doc --disable-debug \
  --disable-network --disable-avdevice --disable-avfilter \
  --enable-demuxer=mov,matroska,avi,gif,image_jpeg_pipe,image_webp_pipe,image_bmp_pipe \
  --enable-decoder=hevc,h264,mpeg4,h263,vp8,vp9,prores,mjpeg,webp,gif,bmp \
  --enable-decoder=aac,mp3,opus,vorbis,amrnb,amrwb,alac,pcm_s16le,pcm_s16be,pcm_s24le,pcm_f32le \
  --enable-parser=hevc,h264,mpeg4video,h263,vp8,vp9,mjpeg,webp,aac,mpegaudio,opus,vorbis

case $target in
*-windows-msvc)
  # First the ones of clang: the ones of Microsoft with the same names are not for it.
  in="-isystem $(clang -print-resource-dir)/include -isystem $XWIN/crt/include"
  for part in ucrt um shared; do in="$in -isystem $XWIN/sdk/include/$part"; done
  libs="-fuse-ld=lld -L$XWIN/crt/lib/x86_64 -L$XWIN/sdk/lib/um/x86_64 -L$XWIN/sdk/lib/ucrt/x86_64"
  set -- "$@" --enable-cross-compile --target-os=win64 --arch=x86_64 --host-cc=clang \
    --cc="clang --target=$target" --ar=llvm-ar --ranlib=llvm-ranlib --nm=llvm-nm --strip=true \
    --extra-cflags="$in -fms-runtime-lib=static -D_CRT_SECURE_NO_WARNINGS" \
    --extra-ldflags="$libs -fms-runtime-lib=static"
  ;;
*-apple-darwin)
  arch=$(echo "${target%%-*}" | sed 's/aarch64/arm64/')
  set -- "$@" --enable-pic --enable-cross-compile --target-os=darwin --arch="$arch" --cc="clang -arch $arch"
  ;;
*) set -- "$@" --enable-pic ;;
esac

"$work/ffmpeg-$version/configure" "$@"
make -j"${JOBS:-4}"
make install
cp "$work/ffmpeg-$version/COPYING.LGPLv2.1" "$to/"
