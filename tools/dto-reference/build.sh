#!/bin/sh
# The reference for Ditto-RS's exported clips: Ditto's own import and export code, built into a
# small command-line harness, so that files can be exchanged with it.
#
#   tools/dto-reference/build.sh <Ditto source folder> [build folder]
#
# builds <build folder>/harness (default: target/dto-reference/harness). The Ditto source is the
# checkout of https://github.com/sabrogden/Ditto; nothing in it is changed or copied. Needs
# clang, clang++ and zlib. Written and used on macOS, not tried elsewhere.
#
# Compiled as they are, straight from the Ditto source folder:
#   src/Clip_ImportExport.cpp                  (CClip_ImportExport)
#   src/sqlite/CppSQLite3.cpp                  (the wrapper)
#   src/sqlite/sqlite3mc_amalgamation.c        (Ditto's SQLite)
# Cut out of Ditto's files, unchanged, and compiled with harness.cpp:
#   src/ClipIds.cpp                            CClipIDs::CreateExportSqliteDB and Export
#   src/Misc.cpp                               GetFormatID and GetFormatName
# Added here:
#   shim/app_shim.h    stands in for Windows, MFC and the rest of Ditto
#   shim/zlib.h        zlib with the 32-bit numbers it has on Windows (and zlib_32.cpp)
#   harness.cpp        the commands (see its first lines)
#
# With the harness:
#   make_fixtures.py   wrote crates/ditto-core/tests/fixtures/dto
#                      (see tests/clip_file_reference.rs)
#   check.sh           makes them again and compares, and lets Ditto's code read what Ditto-RS
#                      exports
set -eu
if [ $# -lt 1 ] || [ ! -f "$1/src/Clip_ImportExport.cpp" ]; then
    echo "usage: $0 <Ditto source folder> [build folder]" >&2
    exit 2
fi
here="$(cd "$(dirname "$0")" && pwd)"
ditto="$(cd "$1" && pwd)/src"
out="${2:-$here/../../target/dto-reference}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"

# The sources include their headers by name from the folder they are in. So they are compiled in
# a folder of links: what is Ditto's own points into its source folder, and every other header
# they name is one line that includes shim/app_shim.h. -fms-extensions lets the compiler read the
# backslashes in their #include lines.
tree="$out/tree"
mkdir -p "$tree/sqlite"
for name in Clip_ImportExport.cpp Clip_ImportExport.h sqlite/CppSQLite3.cpp sqlite/CppSQLite3.h sqlite/sqlite3mc_amalgamation.h; do
    ln -sfn "$ditto/$name" "$tree/$name"
done
for name in stdafx.h StdAfx.h sqlite/StdAfx.h Misc.h Clip.h clip.h UnicodeMacros.h basetsd.h minwindef.h tchar.h WinBase.h WinUser.h afx.h afxstr.h zconf.h; do
    echo '#include <app_shim.h>' > "$tree/$name"
done
# `long` is 32 bits wide in every Windows build of Ditto. It is 64 bits wide here, so from the
# point on where Clip_ImportExport.cpp has read the headers of others it stands for `int`.
printf '%s\n' '#include <app_shim.h>' '#include "sqlite/CppSQLite3.h"' '#define long int' > "$tree/CP_Main.h"
tr -d '\r' < "$ditto/ClipIds.cpp" | sed -n -e '/^BOOL CClipIDs::CreateExportSqliteDB/,/^}/p' -e '/^BOOL CClipIDs::Export/,/^}/p' > "$tree/ClipIds_export.inc"
tr -d '\r' < "$ditto/Misc.cpp" | sed -n -e '/^CLIPFORMAT GetFormatID/,/^}/p' -e '/^CString GetFormatName/,/^}/p' > "$tree/Misc_formats.inc"

# -fshort-wchar: wchar_t is 16 bits wide, as on Windows. -fno-builtin: no loop over such text is
# turned into a call of this system's wcslen, whose wchar_t is 32 bits wide.
flags="-std=c++17 -O1 -fshort-wchar -fno-builtin -fms-extensions -I $here/shim -I $tree"
quiet="-w" # the Ditto sources are not ours to tidy
ours="-Wall -Wno-nonportable-include-path -Wno-unused-function -Wno-format -Wno-nonnull"
clang -O1 $quiet -c "$ditto/sqlite/sqlite3mc_amalgamation.c" -o "$out/sqlite.o"
clang++ $flags $quiet -c "$tree/sqlite/CppSQLite3.cpp" -o "$out/CppSQLite3.o"
clang++ $flags $quiet -c "$tree/Clip_ImportExport.cpp" -o "$out/Clip_ImportExport.o"
clang++ $flags $ours -c "$here/harness.cpp" -o "$out/harness.o"
clang++ -std=c++17 -O1 -Wall -c "$here/zlib_32.cpp" -o "$out/zlib_32.o"
clang++ -o "$out/harness" "$out/sqlite.o" "$out/CppSQLite3.o" "$out/Clip_ImportExport.o" "$out/harness.o" "$out/zlib_32.o" -lz
echo "built $out/harness"
