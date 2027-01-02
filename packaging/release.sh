#!/usr/bin/env bash
# Build what a release is made of: one archive, and what it hashes to.
#
#   packaging/release.sh [folder]          default: target/release-files
#
# The workflow that publishes releases (.github/workflows/release.yml) runs this
# and adds nothing of its own to what comes out, so a release can be made and
# tried on any machine that can build Applause.
set -euo pipefail
cd "$(dirname "$0")/.."

out=${1:-target/release-files}
version=$(cargo metadata --locked --no-deps --format-version 1 |
    python3 -c 'import json, sys
print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"] == "applause-studio"))')
name=applause-$version-$(uname -m)-linux
built=${CARGO_TARGET_DIR:-target}/release

# All three at once: cargo unifies their features, so the command line hosts the
# plugins the GUI does.
cargo build --release --locked -p applause-studio -p applause-cli -p applause-tracker

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name/licenses" "$out"
install -s -m755 "$built"/{studio,applause,tracker} "$stage/$name/"
install -m644 README.md FEATURE_OVERVIEW.md LICENSE "$stage/$name/"
install -m755 packaging/add-to-menu.sh "$stage/$name/"
install -m644 web/icon.svg "$stage/$name/"
# The program has a font, a dictionary and the numbers of old speech chips in it,
# and reads voices as other programs do. Each license goes where that goes.
install -m644 crates/studio/assets/notation-OFL.txt \
    crates/speech/data/CMUDICT-LICENSE \
    crates/dsp/src/speech/MAME-LICENSE \
    crates/voices/src/ahead/{FLITE,HTS}-LICENSE "$stage/$name/licenses/"

# What was packed, and not what was built, has to start and find its libraries.
for program in studio applause tracker; do
    if ldd "$stage/$name/$program" | grep 'not found'; then
        echo "$program would not start" >&2
        exit 1
    fi
done
"$stage/$name/studio" --help >/dev/null
"$stage/$name/applause" --help >/dev/null

tar -C "$stage" --owner=0 --group=0 --sort=name -czf "$out/$name.tar.gz" "$name"
(cd "$out" && sha256sum "$name.tar.gz" >"$name.tar.gz.sha256")
echo "$out/$name.tar.gz"
