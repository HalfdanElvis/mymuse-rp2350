#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 3 ]]; then
    echo "Usage: $0 PICO_SDK_DIR PICO_EXAMPLES_DIR BUILD_DIR" >&2
    exit 2
fi

sdk=$(realpath "$1")
examples=$(realpath "$2")
build=$(realpath -m "$3")
source_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
cd "$source_dir/../.."

cargo rustc --locked --release -p firmware --lib --features bluetooth \
    --target thumbv8m.main-none-eabihf --target-dir "$build/rust" --crate-type staticlib

cmake -S "$source_dir" -B "$build" \
    -DPICO_SDK_PATH="$sdk" -DPICO_EXAMPLES_PATH="$examples" \
    -DMYMUSE_RUST_LIB="$build/rust/thumbv8m.main-none-eabihf/release/libfirmware.a"
cmake --build "$build" --target mymuse_bluetooth --parallel
test -s "$build/mymuse_bluetooth.uf2"
printf '%s\n' "$build/mymuse_bluetooth.uf2"
