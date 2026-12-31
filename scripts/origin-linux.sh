#!/bin/sh
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
if [ -f "$here/libonnxruntime.so" ]; then
    export ORT_DYLIB_PATH="$here/libonnxruntime.so"
fi
exec "$here/origin-desktop" "$@"
