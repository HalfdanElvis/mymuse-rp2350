#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 3 && $# != 4 ]]; then
    echo "Usage: $0 PICO_SDK_DIR PICO_EXAMPLES_DIR BUILD_DIR [DR_LIBS_DIR]" >&2
    exit 2
fi

sdk=$(realpath "$1")
examples=$(realpath "$2")
build=$(realpath -m "$3")
features=bluetooth
dr_libs=
if [[ $# == 4 ]]; then
    dr_libs=$(realpath "$4")
    for header in dr_mp3.h dr_flac.h; do
        if [[ ! -f "$dr_libs/$header" ]]; then
            echo "Missing $dr_libs/$header" >&2
            exit 1
        fi
    done
    features=compressed-audio
fi
source_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
cd "$source_dir/../.."

cargo rustc --locked --release -p firmware --lib --features "$features" \
    --target thumbv8m.main-none-eabihf --target-dir "$build/rust" --crate-type staticlib

cmake -S "$source_dir" -B "$build" \
    -DPICO_SDK_PATH="$sdk" -DPICO_EXAMPLES_PATH="$examples" \
    -DMYMUSE_DR_LIBS_PATH="$dr_libs" \
    -DMYMUSE_RUST_LIB="$build/rust/thumbv8m.main-none-eabihf/release/libfirmware.a"
cmake --build "$build" --target mymuse_bluetooth --parallel
test -s "$build/mymuse_bluetooth.uf2"
printf '%s\n' "$build/mymuse_bluetooth.uf2"
