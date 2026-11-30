#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 4 ]]; then
    echo "Usage: $0 PICO_SDK_DIR PICO_EXAMPLES_DIR PICO_EXTRAS_DIR BUILD_DIR" >&2
    exit 2
fi

sdk=$(realpath "$1")
examples=$(realpath "$2")
extras=$(realpath "$3")
build=$(realpath -m "$4")
boards=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/boards" && pwd)

for required in "$sdk/pico_sdk_init.cmake" \
    "$sdk/lib/btstack/example/a2dp_source_demo.c" \
    "$sdk/lib/cyw43-driver/src/cyw43.h" \
    "$examples/CMakeLists.txt" "$extras/CMakeLists.txt"; do
    if [[ ! -f "$required" ]]; then
        echo "Missing $required. Check the paths and initialize the SDK submodules." >&2
        exit 1
    fi
done

cmake -S "$examples" -B "$build" -G "Unix Makefiles" \
    -DPICO_SDK_PATH="$sdk" \
    -DPICO_EXTRAS_PATH="$extras" \
    -DPICO_BOARD_HEADER_DIRS="$boards" \
    -DPICO_BOARD=mymuse_rp2350b_plus_w \
    -DPICO_PLATFORM=rp2350-arm-s \
    -DPICO_STDIO_USB=1 \
    -DBTSTACK_EXAMPLES_ALL=1

mapfile -t targets < <(cmake --build "$build" --target help |
    awk '$2 ~ /^[^/]*a2dp_source_demo(_background)?$/ {print $2}')
if [[ ${#targets[@]} != 1 ]]; then
    echo "Expected one A2DP source demo target, found ${#targets[@]}." >&2
    exit 1
fi

cmake --build "$build" --target "${targets[0]}"
find "$build" -name "${targets[0]}.uf2" -print
