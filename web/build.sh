#!/usr/bin/env bash
# Build the page: the whole app for a browser, and what is around it.
#
#   web/build.sh [folder]          default: target/page
#   QUICK=1 web/build.sh           to try a change
#
# What it needs: rustup, and Emscripten's `emcc` on the PATH, at the versions
# below. The workflow that publishes the page (.github/workflows/pages.yml)
# reads them from here and runs this.
#
# A page is served, and not opened from a disk: `web/serve.py` does it.
set -euo pipefail
cd "$(dirname "$0")/.."

rust=1.100.1
emscripten=7.0.5
case ${1:-} in
--rust) echo $rust && exit ;;
--emscripten) echo $emscripten && exit ;;
esac

out=${1:-target/page}
target=wasm32-unknown-emscripten

have=$(emcc -dumpversion)
if [ "$have" != "$emscripten" ]; then
    echo "emcc is $have, and this was made with $emscripten: going on" >&2
fi

link=(
    # Threads are real ones. The program has one of its own, so that it may
    # wait, and draws on the canvas from there.
    -pthread
    -sPROXY_TO_PTHREAD
    -sPTHREAD_POOL_SIZE=8
    -sOFFSCREENCANVAS_SUPPORT=1
    -sMIN_WEBGL_VERSION=2
    -sMAX_WEBGL_VERSION=2
    -sSTACK_SIZE=4MB
    -sDEFAULT_PTHREAD_STACK_SIZE=4MB
    -sINITIAL_MEMORY=256MB
    -sALLOW_MEMORY_GROWTH
    -sMAXIMUM_MEMORY=4GB
    -sENVIRONMENT=web,worker
    -sFORCE_FILESYSTEM
    -lidbfs.js
    --js-library "$PWD/web/devices.js"
    --js-library "$PWD/web/window.js"
    --pre-js "$PWD/web/home.js"
)
# Growing memory that threads share is slow to reach from JavaScript, which
# hardly reaches for it here.
link+=(-Wno-pthreads-mem-growth)

# For trying a change: a larger page that is a little slower, much sooner.
if [ -n "${QUICK:-}" ]; then
    link+=(-O1)
    export CARGO_PROFILE_WEB_LTO=off CARGO_PROFILE_WEB_STRIP=false
fi

flags="-C target-feature=+atomics,+bulk-memory,+mutable-globals,+simd128"
for arg in "${link[@]}"; do
    flags+=" -C link-arg=$arg"
done

# The standard library that comes with Rust is built without threads for this
# target, so it is built here, with the switches only a nightly takes otherwise.
export RUSTC_BOOTSTRAP=1
export CARGO_TARGET_WASM32_UNKNOWN_EMSCRIPTEN_RUSTFLAGS=$flags
${CARGO:-cargo "+$rust"} build --locked --profile web --target $target \
    -Z build-std=std,panic_abort \
    -p applause-studio --no-default-features --bin studio

built=${CARGO_TARGET_DIR:-target}/$target/web
mkdir -p "$out"
cp "$built"/studio.{js,wasm} web/{isolate.js,worklet.js,icon.svg,picture.png} "$out/"
# The page says how far the download is, and asks for the files by what is in
# them, so that a browser never puts an old one beside a new one.
build=$(cat "$out"/{studio.js,studio.wasm,worklet.js} | sha256sum | cut -c1-12)
sed -e "s/@BUILD@/$build/" -e "s/@SIZE@/$(stat -c %s "$out/studio.wasm")/" \
    -e "s/@PACKED@/$(gzip -c "$out/studio.wasm" | wc -c)/" \
    web/index.html >"$out/index.html"
ls -l "$out"
