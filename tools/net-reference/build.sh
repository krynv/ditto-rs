#!/bin/sh
# The reference for Ditto-RS's network code: Ditto's own encryption and its CSendInfo class,
# built into a small command-line harness, so that what Ditto-RS sends and receives can be
# compared with what Ditto's code makes of the same input.
#
#   tools/net-reference/build.sh <Ditto source folder> [build folder]
#
# builds <build folder>/harness (default: target/net-reference/harness). The Ditto source is
# the checkout of https://github.com/sabrogden/Ditto; nothing in it is changed or copied.
# Needs clang++ and nothing else; written on macOS, should do on Linux as well.
#
# Compiled as they are, straight from the Ditto source folder:
#   EncryptDecrypt/Encryption.cpp, rijndael.cpp, sha2.cpp, MemUtil.cpp   (CEncryption)
#   src/ServerDefines.h                                                  (CSendInfo)
#   src/SendSocket.cpp, src/RecieveSocket.cpp                            (the socket classes)
#   src/FileSend.cpp, src/FileRecieve.cpp, src/Md5.cpp                   (copying files)
# Added here:
#   shim/              stand-ins for the Windows and application headers those files include
#   random_shim.cpp    stands in for NewRandom.cpp, which gathers entropy from Win32 calls:
#                      it hands out the bytes the harness is given, so every message can be
#                      made again, byte for byte
#   ditto_wire.cpp     fills CSendInfo the way Client.cpp does and hands out its bytes
#   harness.cpp        the commands that work on files (see its first lines), and the order
#                      in which a connection uses the pieces, transcribed from Client.cpp,
#                      SendSocket.cpp, RecieveSocket.cpp and Server.cpp
#   harness_net.cpp    the commands that use a socket on 127.0.0.1: what Client.cpp and
#                      Server.cpp do around Ditto's own socket classes
#   harness_files.cpp  the commands that copy files: what Client.cpp and Server.cpp do around
#                      Ditto's own file code
#
# With the harness:
#   make_fixtures.py   wrote crates/ditto-core/tests/fixtures/net (see tests/net_reference.rs)
#   check.sh           makes the fixtures again and compares them with the ones in the
#                      repository, lets Ditto's code read what Ditto-RS encrypts and sends,
#                      and lets the two exchange clips over 127.0.0.1
#   layout.sh          prints how the Microsoft compiler lays out CSendInfo (32 and 64 bit)
#
# Written and used on macOS. Not tried on Linux, where the names in the #include lines of
# Ditto's sources, written for a file system that ignores case, would need attention first.
set -eu
if [ $# -lt 1 ] || [ ! -f "$1/EncryptDecrypt/Encryption.cpp" ] || [ ! -f "$1/src/ServerDefines.h" ]; then
    echo "usage: $0 <Ditto source folder> [build folder]" >&2
    exit 2
fi
here="$(cd "$(dirname "$0")" && pwd)"
ditto="$(cd "$1" && pwd)"
enc="$ditto/EncryptDecrypt"
out="${2:-$here/../../target/net-reference}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"

# -fms-extensions: accept the Microsoft dialect the sources are written in (__int8, ui64 ...).
# -DBSD=199506: makes sha2.cpp include <machine/endian.h> and not the glibc-only <byteswap.h>;
#               it then sets the byte order itself (little-endian, as on Windows).
flags="-std=c++14 -O2 -fms-extensions -I $here/shim -I $enc"
case "$(uname -s)" in
    Darwin | *BSD) flags="$flags -DBSD=199506" ;;
esac
quiet="-Wno-everything" # the Ditto sources are not ours to tidy
ours="-Wall -Wno-unused-function -Wno-nonportable-include-path -Wno-ignored-attributes"

for src in rijndael sha2 Encryption MemUtil; do
    clang++ $flags $quiet -c "$enc/$src.cpp" -o "$out/$src.o"
done
clang++ $flags $ours -c "$here/random_shim.cpp" -o "$out/random_shim.o"
clang++ -std=c++14 -O2 -Wall -I "$ditto/src" -c "$here/ditto_wire.cpp" -o "$out/ditto_wire.o"
clang++ $flags $ours -c "$here/harness.cpp" -o "$out/harness.o"

# The socket classes include the application's headers (stdafx.h, CP_Main.h, Options.h ...),
# which need MFC and Windows. So they are compiled in a folder of links: the two sources and
# the headers that are Ditto's own point into the Ditto source folder, and each application
# header is one line that includes shim/app_shim.h. A source file looks for its headers beside
# itself first, which is why the links are needed. -fms-extensions also lets the compiler
# read the backslashes in their #include lines.
tree="$out/tree"
mkdir -p "$tree/src" "$tree/Shared"
ln -sfn "$enc" "$tree/EncryptDecrypt"
for name in SendSocket.cpp SendSocket.h RecieveSocket.cpp RecieveSocket.h ServerDefines.h FileSend.cpp FileSend.h FileRecieve.cpp FileRecieve.h Md5.cpp Md5.h; do
    ln -sfn "$ditto/src/$name" "$tree/src/$name"
done
for name in stdafx.h StdAfx.h cp_main.h CP_Main.h Options.h Misc.h Winsock2.h FileTransferProgressDlg.h Server.h Path.h UnicodeMacros.h shlwapi.h; do
    echo '#include <files_shim.h>' > "$tree/src/$name"
done
echo '#include <files_shim.h>' > "$tree/Shared/TextConvert.h"
for src in SendSocket RecieveSocket FileSend FileRecieve Md5; do
    clang++ $flags $quiet -I "$tree/src" -c "$tree/src/$src.cpp" -o "$out/$src.o"
done
for src in harness_net harness_files; do
    clang++ $flags $ours -Wno-null-conversion -I "$tree/src" -c "$here/$src.cpp" -o "$out/$src.o"
done

clang++ -o "$out/harness" "$out/rijndael.o" "$out/sha2.o" "$out/Encryption.o" "$out/MemUtil.o" "$out/random_shim.o" "$out/ditto_wire.o" "$out/harness.o" "$out/SendSocket.o" "$out/RecieveSocket.o" "$out/harness_net.o" "$out/FileSend.o" "$out/FileRecieve.o" "$out/Md5.o" "$out/harness_files.o"
echo "built $out/harness"
