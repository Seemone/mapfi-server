#!/usr/bin/env bash
# Builds one download of the server into dist/.
#
# Usage: scripts/package.sh <macos-universal|linux-x86_64|linux-aarch64|windows-x86_64>
set -euo pipefail
cd "$(dirname "$0")/.."

name=${1:?which download to build}
bin=mapfi-server
case "$name" in
  macos-universal)
    targets="aarch64-apple-darwin x86_64-apple-darwin"
    export MACOSX_DEPLOYMENT_TARGET=11.0
    ;;
  linux-x86_64) targets=x86_64-unknown-linux-musl ;;
  linux-aarch64) targets=aarch64-unknown-linux-musl ;;
  windows-x86_64)
    targets=x86_64-pc-windows-msvc
    bin=mapfi-server.exe
    # No Visual C++ runtime to install first.
    export RUSTFLAGS="-C target-feature=+crt-static"
    ;;
  *) echo "unknown download: $name" >&2; exit 2 ;;
esac

out="${CARGO_TARGET_DIR:-target}"
stage="$out/package/mapfi-server-$name"
mkdir -p "$stage" dist
built=()
for target in $targets; do
  cargo build --release --locked --target "$target"
  built+=("$out/$target/release/$bin")
done
if [ "$name" = macos-universal ]; then
  lipo -create "${built[@]}" -output "$stage/$bin"
  codesign --force --sign - "$stage/$bin"
else
  cp "${built[0]}" "$stage/$bin"
fi

cp LICENSE "$stage/LICENSE.txt"
cp docs/download-readme.txt "$stage/README.txt"
# shellcheck disable=SC2086 # one word per target
python3 scripts/third_party_licenses.py $targets > "$stage/THIRD-PARTY-LICENSES.txt"

# The packaged program itself has to work, not only the test build.
MAPFI_CONFIG="$out/package/selftest-$name.toml" "$stage/$bin" selftest > "$out/package/selftest-$name.json"

if [ "$name" = windows-x86_64 ]; then
  python3 - "$stage" "dist/mapfi-server-$name" <<'PY'
import pathlib
import shutil
import sys

stage = pathlib.Path(sys.argv[1])
shutil.make_archive(sys.argv[2], "zip", stage.parent, stage.name)
PY
else
  tar -czf "dist/mapfi-server-$name.tar.gz" -C "$out/package" "mapfi-server-$name"
fi
ls -l dist
