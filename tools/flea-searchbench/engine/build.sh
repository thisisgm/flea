#!/bin/bash
set -euo pipefail
export LC_ALL=C.UTF-8
export PYTHONDONTWRITEBYTECODE=1
unset LANGUAGE
H=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
UNIT=$(dirname -- "$H")
W=$(cd -- "$H/../../.." && pwd -P)

if [[ ${1:-} != --inside ]]; then
    REV=${1:-${FINDBENCH_FLEA_REV:-HEAD}}
    candidate=$(git -C "$W" rev-parse --verify --end-of-options "$REV^{commit}")
    CURRENT=${FINDBENCH_CURRENT_SOURCES:?absolute current rival source root required}
    [[ $CURRENT = /* && -d $CURRENT ]] || exit 2
    CURRENT=$(cd -- "$CURRENT" && pwd -P)
    # Sample input: flea-0.3.12<TAB>f21789e56cc4b0877caa3156fff7bce52a8dd9c2
    while IFS=$'\t' read -r source expected; do
        [[ $source = flea-0.3.12 ]] && continue
        [[ $(git -C "$CURRENT/$source" rev-parse HEAD) = "$expected" ]] || exit 2
        [[ -z $(git -C "$CURRENT/$source" status --porcelain) ]] || exit 2
    done < "$H/rival-pins.tsv"
    anchor=$(awk -F'\t' '$1 == "flea-0.3.12" {print $2}' "$H/rival-pins.tsv")
    [[ $(git -C "$W" rev-parse --verify "$anchor^{commit}") = "$anchor" ]] || exit 2
    BUILD=$(mktemp -d "$UNIT/build.XXXXXXXX")
    printf '%s\n' findbench1 > "$BUILD/.findbench-root"
    printf 'BUILD_ROOT=%s\n' "$BUILD"
    printf '%s\n' "$candidate" > "$BUILD/flea-commit.txt"
    git -C "$W" rev-parse "$candidate^{tree}" > "$BUILD/flea-tree.txt"
    mkdir "$BUILD/flea-source"
    git -C "$W" archive "$candidate" | tar -x -C "$BUILD/flea-source"
    printf '%s\n' "$CURRENT" > "$BUILD/current-source-root.txt"
    for source in fff fsearch fsearch-nd; do printf '%s\t%s\n' "$source" "$(git -C "$CURRENT/$source" rev-parse HEAD)"; done > "$BUILD/current-sources.tsv"
    mkdir "$BUILD/anchor-source"
    git -C "$W" archive "$anchor" | tar -x -C "$BUILD/anchor-source"
    printf '%s\n' "$anchor" > "$BUILD/anchor-commit.txt"
    sha256sum "$H/flea-metrics.patch" > "$BUILD/metrics-patch.sha256"
    python3 -B "$H/provenance.py" write "$H" "$BUILD"
    image_tag=localhost/flea-findbench1:arch
    podman build --tag "$image_tag" --file "$H/Containerfile" "$H" > "$BUILD/image-build.log" 2>&1
    podman image inspect --format '{{.Id}}' "$image_tag" > "$BUILD/image-id"
    image_id=$(cat "$BUILD/image-id")
    inside=/work/tools/flea-searchbench/$(basename -- "$BUILD")
    podman run --rm --userns=keep-id --cap-drop=all --security-opt=no-new-privileges \
        --volume "$W:/work:ro" --volume "$UNIT:/work/tools/flea-searchbench:rw" \
        --volume "$CURRENT:/current:ro" "$image_id" \
        /bin/bash /work/tools/flea-searchbench/engine/build.sh --inside "$inside" \
        > "$BUILD/build.log" 2>&1
    printf 'BUILD_ROOT=%s\n' "$BUILD"
    exit 0
fi

BUILD=${2:?marked build root required}
[[ $BUILD = "$UNIT"/build.* && -f $BUILD/.findbench-root ]] || exit 2
mkdir -p "$BUILD/tmp" "$BUILD/cargo" "$BUILD/xdg/config" "$BUILD/xdg/cache" "$BUILD/xdg/data"
export TMPDIR="$BUILD/tmp" CARGO_HOME="$BUILD/cargo"
export XDG_CONFIG_HOME="$BUILD/xdg/config" XDG_CACHE_HOME="$BUILD/xdg/cache" XDG_DATA_HOME="$BUILD/xdg/data"
python3 -B "$H/provenance.py" check "$H" "$BUILD"
cp -a "$H" "$BUILD/project"
cp /current/fff/Cargo.lock "$BUILD/project/Cargo.lock"
GIT_CEILING_DIRECTORIES="$BUILD" git -C "$BUILD/flea-source" apply "$H/flea-metrics.patch"
GIT_CEILING_DIRECTORIES="$BUILD" git -C "$BUILD/anchor-source" apply "$H/flea-metrics.patch.v0.3.12"
# Keep the standalone tag out of the enclosing candidate workspace.
printf '\n[workspace]\n' >> "$BUILD/anchor-source/Cargo.toml"
rustc -Vv > "$BUILD/rustc.txt"
cargo -V > "$BUILD/cargo.txt"
pacman -Q > "$BUILD/packages.txt"
uname -a > "$BUILD/kernel.txt"
pkg-config --modversion gtk+-3.0 gio-unix-2.0 pango libpcre2-8 icu-uc > "$BUILD/c-libraries.txt"
# Seed the standalone lock from the pinned workspace; retain the final resolved lock and its diff.
cargo fetch --manifest-path "$BUILD/project/Cargo.toml"
diff -u /current/fff/Cargo.lock "$BUILD/project/Cargo.lock" > "$BUILD/lock-diff.txt" || [[ $? = 1 ]]
cargo metadata --offline --locked --format-version 1 --manifest-path "$BUILD/project/Cargo.toml" > "$BUILD/cargo-metadata.json"
cargo tree --offline --locked -e normal --manifest-path "$BUILD/project/Cargo.toml" > "$BUILD/cargo-tree.txt"
/usr/bin/time -v -o "$BUILD/rust-build.time" \
    cargo build --release --offline --locked --manifest-path "$BUILD/project/Cargo.toml" --target-dir "$BUILD/target"
cargo fetch --locked --manifest-path "$BUILD/flea-source/Cargo.toml"
for variant in flea flea-anchor; do
    source=flea-source
    [[ $variant = flea ]] || source=anchor-source
    /usr/bin/time -v -o "$BUILD/$variant-build.time" \
        cargo build --release --offline --locked --bin flea --manifest-path "$BUILD/$source/Cargo.toml" --target-dir "$BUILD/$variant-target"
done
mapfile -t names < "$H/fsearch-driver/sources.txt"
c_sources=()
for name in "${names[@]}"; do c_sources+=("/current/fsearch/src/$name"); done
read -r -a c_flags <<< "$(pkg-config --cflags gtk+-3.0 gio-unix-2.0 pango libpcre2-8 icu-uc)"
read -r -a c_libs <<< "$(pkg-config --libs gtk+-3.0 gio-unix-2.0 pango libpcre2-8 icu-uc)"
/usr/bin/time -v -o "$BUILD/c-build.time" \
    cc -std=gnu11 -O3 -DNDEBUG -D_GNU_SOURCE -D_FILE_OFFSET_BITS=64 -DPCRE2_CODE_UNIT_WIDTH=8 \
    -ffunction-sections -fdata-sections -I"$H/fsearch-driver" -I/current/fsearch/src \
    "${c_flags[@]}" "$H/fsearch-driver/main.c" "${c_sources[@]}" \
    -Wl,--gc-sections "${c_libs[@]}" -lm -o "$BUILD/target/release/fsearch-driver"
binaries=("$BUILD"/target/release/*-driver "$BUILD/flea-target/release/flea" "$BUILD/flea-anchor-target/release/flea")
stat --printf='%n\t%s\n' "${binaries[@]}" > "$BUILD/binary-bytes.tsv"
sha256sum "${binaries[@]}" > "$BUILD/binaries.sha256"
find "$BUILD/flea-source" -type f -print0 | sort -z | xargs -0 sha256sum > "$BUILD/source.sha256"
find "$BUILD/anchor-source" -type f -print0 | sort -z | xargs -0 sha256sum > "$BUILD/anchor-source.sha256"
printf '%s\n' complete > "$BUILD/BUILD-COMPLETE"

