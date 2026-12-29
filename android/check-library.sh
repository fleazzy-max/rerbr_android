#!/bin/sh
# Fails when a library names a symbol that no Android library defines, at any API level.
#
# The library is linked `BIND_NOW`, so the loader resolves every relocation at `dlopen`, and the only libraries there
# are Android's own. A name none of them exports fails `System.loadLibrary`, and the phone reports it as a
# `NoClassDefFoundError` on the class whose static block loaded it, which says nothing about the symbol. APK 2 shipped
# `__gxx_personality_v0` that way and never started.
#
# A symbol that only newer API levels export is not a failure: it is a note, because the phone has to be new enough.
#
# Usage: check-library.sh <library.so> <sysroot> <triple> <min-api>
set -eu
so=$1
sysroot=$2
triple=$3
min_api=$4

root="$sysroot/usr/lib/$triple"
[ -f "$root/$min_api/libc.so" ] || { echo "no Android stubs under $root"; exit 1; }

exported() {
    for lib in libc.so libm.so libdl.so liblog.so libandroid.so; do
        [ -f "$1/$lib" ] && readelf --dyn-syms -W "$1/$lib"
    done | awk 'NF > 7 && $7 != "UND" {print $8}' | sed 's/@.*//' | sort -u
}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Every symbol any API level from the minimum up exports.
for dir in "$root"/*; do
    api=$(basename "$dir")
    case "$api" in ''|*[!0-9]*) continue ;; esac
    [ "$api" -ge "$min_api" ] || continue
    exported "$dir"
done | sort -u > "$tmp/any"
exported "$root/$min_api" > "$tmp/min"

readelf --dyn-syms -W "$so" | awk 'NF > 7 && $7 == "UND" {print $8}' | sed 's/@.*//' | sort -u > "$tmp/wanted"

missing=$(comm -23 "$tmp/wanted" "$tmp/any")
if [ -n "$missing" ]; then
    echo "  undefined, and no Android library defines them at any API level:"
    printf '    %s\n' $missing
    exit 1
fi

newer=$(comm -23 "$tmp/wanted" "$tmp/min")
if [ -n "$newer" ]; then
    echo "  these need a device newer than API $min_api:"
    printf '    %s\n' $newer
fi
echo "  every undefined symbol comes from an Android library"
