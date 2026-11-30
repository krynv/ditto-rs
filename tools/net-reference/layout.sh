#!/bin/sh
# Print how the Microsoft compiler lays out CSendInfo, for 64-bit, 32-bit and ARM Windows.
# clang knows the Microsoft ABI on every system, and laying out a record needs no Windows
# headers. The offsets printed are the ones in crates/ditto-core/src/net/wire.rs.
#
#   tools/net-reference/layout.sh <Ditto source folder>
set -eu
if [ $# -lt 1 ] || [ ! -f "$1/src/ServerDefines.h" ]; then
    echo "usage: $0 <Ditto source folder>" >&2
    exit 2
fi
here="$(cd "$(dirname "$0")" && pwd)"
for target in x86_64-pc-windows-msvc i686-pc-windows-msvc aarch64-pc-windows-msvc; do
    echo "#### $target"
    clang++ --target="$target" -fsyntax-only -Xclang -fdump-record-layouts -I "$1/src" "$here/layout.cpp"
done
