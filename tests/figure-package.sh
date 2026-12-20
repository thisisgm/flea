#!/usr/bin/env bash
# Execute each package() into an owned scratch tree and resolve all installed relative ES imports.
set -euo pipefail
cd "$(dirname "$0")/.."
repo=$PWD
. tools/flea-sandbox-guard
sandbox_require "$FIXTURE_ROOT/flea-figure-package"
mkdir -p "$SANDBOX_ROOT"
box=$(mktemp -d "$SANDBOX_ROOT/flea-figure-package.XXXXXX")
printf 'figure package regression\n' > "$box/$SANDBOX_MARKER"
trap 'sandbox_remove "$box"' EXIT
# flea-bin's tree is the real binary tarball, staged around a stub binary that prints the version, as tests/third-party-licenses.py does.
host_arch=$(uname -m)
version=$(. packaging/flea-bin/PKGBUILD && printf '%s' "$pkgver")
mkdir -p "$box/stub"
printf '#include <stdio.h>\nint main(void) { puts("%s"); return 0; }\n' "$version" | cc -x c -o "$box/stub/flea" -
for companion in flea-gui flea-airdrop flea-airdropd; do
    cp "$box/stub/flea" "$box/stub/$companion"
done
TMPDIR="$box" SOURCE_DATE_EPOCH=1 packaging/flea-bin-tarball "$box/stub/flea" "$version" "$host_arch" "$box/stub" >/dev/null
for name in root flea-bin; do
    (
        if [ "$name" = root ]; then
            . "$repo/PKGBUILD"
            startdir="$repo"
        else
            . "$repo/packaging/$name/PKGBUILD"
        fi
        printf '%s\n' "${depends[@]}" > "$box/$name.depends"
        printf '%s\n' "${conflicts[@]}" > "$box/$name.conflicts"
        printf '%s\n' "${license[@]}" > "$box/$name.licenses"
        srcdir="$box/$name/src"
        pkgdir="$box/$name/pkg"
        CARCH=$host_arch
        mkdir -p "$srcdir/target/release"
        printf 'package binary fixture\n' > "$srcdir/target/release/flea"
        printf 'GUI package binary fixture\n' > "$srcdir/target/release/flea-gui"
        printf 'AirDrop CLI package binary fixture\n' > "$srcdir/target/release/flea-airdrop"
        printf 'AirDrop daemon package binary fixture\n' > "$srcdir/target/release/flea-airdropd"
        case "$name" in
            root) tree="$srcdir/$pkgname-$pkgver" ;;
            flea-bin) tree="$srcdir/$_pkgname-$pkgver-linux-$CARCH" ;;
        esac
        mkdir -p "$tree"
        if [ "$name" = flea-bin ]; then
            tar -xzf "$box/stub/flea-v$pkgver-linux-$CARCH.tar.gz" -C "$srcdir"
            for binary in flea flea-gui flea-airdrop flea-airdropd; do
                [ -x "$tree/$binary" ] || { echo "FAIL flea-bin tarball: missing $binary" >&2; exit 1; }
            done
        else
            for data in ui tools packaging shelf examples i18n LICENSE THIRD-PARTY-LICENSES.txt Makefile; do
                ln -s "$repo/$data" "$tree/$data"
            done
        fi
        for binary in flea flea-gui flea-airdrop flea-airdropd; do
            cp "$srcdir/target/release/$binary" "$tree/$binary"
        done
        # The root recipe's make install reads the binaries from the source tree's own target/.
        cp -r "$srcdir/target" "$tree/target"
        cd "$srcdir"
        package
    )
done
python3 -B tests/figure-package-check.py "$box" "$repo"
