#!/bin/sh
# Compiles GPUI's Direct3D 11 shaders (gpui_renderer_d3d11) to .cso files in this folder.
#
# A Windows release build of GPUI needs them, and only Microsoft's fxc.exe makes them; a Linux
# container has no fxc, so this runs the Windows SDK's own fxc.exe under Wine, in a throwaway
# Debian container. Nothing runs on the host. Run it again after updating gpui_renderer_d3d11.
#
#   sh tools/gpui-shaders/build.sh            (from the repository root, in Git Bash)
#
# Then build with GPUI_SHADERS_DIR=/work/tools/gpui-shaders.
set -e
SDK_BIN="${SDK_BIN:-C:/Program Files (x86)/Windows Kits/10/bin/10.0.26100.0/x64}"
VERSION="${GPUI_D3D11_VERSION:-0.3.0}"
HERE="$(cd "$(dirname "$0")" && pwd -W 2>/dev/null || pwd)"

MSYS_NO_PATHCONV=1 docker run --rm --memory 3g \
  -v voicechain-cargo:/usr/local/cargo/registry:ro \
  -v "$SDK_BIN:/sdk:ro" \
  -v "$HERE:/out" \
  -e VERSION="$VERSION" \
  debian:trixie-slim sh -ec '
    dpkg --add-architecture i386
    apt-get update -qq >/dev/null
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends wine64 wine >/dev/null
    export WINEDEBUG=-all WINEPREFIX=/tmp/wp XDG_RUNTIME_DIR=/tmp
    mkdir -p /tmp/s /tmp/fxc
    cp /sdk/fxc.exe /sdk/d3dcompiler_47.dll /tmp/fxc/
    cd /tmp/s
    tar xzf $(ls /usr/local/cargo/registry/cache/*/gpui_renderer_d3d11-$VERSION.crate | head -1)
    cp gpui_renderer_d3d11-$VERSION/src/shaders.hlsl /tmp/fxc/
    cd /tmp/fxc
    for m in quad opaque_quad shadow path_tile underline monochrome_sprite subpixel_sprite polychrome_sprite; do
      wine fxc.exe /nologo /T vs_4_1 /E ${m}_vertex /Fo ${m}_vs.cso /O3 shaders.hlsl >/dev/null
      wine fxc.exe /nologo /T ps_4_1 /E ${m}_fragment /Fo ${m}_ps.cso /O3 shaders.hlsl >/dev/null
    done
    cp *.cso /out/
    ls -la /out/*.cso
  '
