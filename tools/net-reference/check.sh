#!/bin/sh
# Check Ditto-RS's network code against Ditto's own, in both directions.
#
#   tools/net-reference/check.sh <Ditto source folder>
#
# 1. Builds the harness around Ditto's code (build.sh).
# 2. Makes the reference files again and compares them with the ones in the repository
#    (crates/ditto-core/tests/fixtures/net): those are what Ditto's code produces.
# 3. Runs the tests that hold Ditto-RS to those files (tests/net_reference.rs): it decrypts
#    what Ditto encrypted, and encrypts and sends, byte for byte, what Ditto does.
# 4. The other direction with fresh random bytes: Ditto-RS writes messages and a whole
#    connection of its own clips, and Ditto's code reads them (CEncryption::Decrypt, driven
#    the way RecieveSocket.cpp and Server.cpp drive it).
# 5. Over a socket on 127.0.0.1: first Ditto's sending side to Ditto's receiving side, to
#    see that the harness itself is sound, then the app's own listener and sender (the test
#    clips_cross_between_this_app_and_dittos_own_socket_code in app/src/network/tests.rs)
#    with Ditto's SendSocket.cpp and RecieveSocket.cpp at the other end, clips going both
#    ways, with the right password and with a wrong one.
# 6. Copied files, over a socket on 127.0.0.1 and in both directions, between the app and Ditto's
#    FileSend.cpp and FileRecieve.cpp (the test
#    files_cross_between_this_app_and_dittos_own_file_code in app/src/network/tests/files.rs).
#
# Everything is written under target/net-reference. Nothing leaves this computer.
set -eu
if [ $# -lt 1 ]; then
    echo "usage: $0 <Ditto source folder>" >&2
    exit 2
fi
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
work="$repo/target/net-reference"
fixtures="$repo/crates/ditto-core/tests/fixtures/net"

sh "$here/build.sh" "$1" "$work"
harness="$work/harness"

rm -rf "$work/fixtures"
python3 "$here/make_fixtures.py" "$harness" "$work/fixtures"
diff -r "$work/fixtures" "$fixtures"
echo "the reference files in the repository are what Ditto's code makes"

(cd "$repo" && cargo test -q -p ditto-core --test net_reference)

rm -rf "$work/rust"
(cd "$repo" && DITTO_RS_NET_REFERENCE_OUT="$work/rust" cargo test -q -p ditto-core --test net_reference -- --ignored write_messages_for_dittos_code_to_read)
count=0
tab="$(printf '\t')"
while IFS="$tab" read -r name password random; do
    case "$name" in '#'* | '') continue ;; esac
    "$harness" dec "$password" "$work/rust/$name.rust.enc" "$work/rust/$name.out"
    cmp "$work/rust/$name.out" "$fixtures/$name.plain"
    count=$((count + 1))
done < "$fixtures/messages.txt"
echo "Ditto's code decrypted the $count messages Ditto-RS encrypted"

"$harness" session-recv "$work/rust/session_app.rust.stream" LetMeIn > "$work/rust/session_app.received.txt"
diff "$work/rust/session_app.received.txt" "$work/rust/session_app.rust.expected.txt"
echo "Ditto's receiving side kept the clips Ditto-RS sent, format for format:"
cat "$work/rust/session_app.received.txt"

# Ditto to Ditto over a socket. The receiver prints the port it was given first.
"$harness" net-recv LetMeIn > "$work/socket.received.txt" &
receiver=$!
port=""
tries=0
while [ -z "$port" ] && [ "$tries" -lt 100 ]; do
    port="$(sed -n 's/^listening //p' "$work/socket.received.txt")"
    [ -n "$port" ] || sleep 0.1
    tries=$((tries + 1))
done
"$harness" net-send "$port" LetMeIn 23443 DESKTOP-ABC1234 10.0.0.7 \
    clip "Hello from Ditto" 1 fmt CF_UNICODETEXT "$fixtures/text.data" \
    clip CF_DIB 0 fmt CF_DIB "$fixtures/image_dib.data"
wait "$receiver"
grep -q '^kept 2$' "$work/socket.received.txt"
echo "Ditto's sending side reached Ditto's receiving side over 127.0.0.1"

(cd "$repo" && DITTO_RS_NET_REFERENCE_HARNESS="$harness" cargo test -q -p ditto-rs --bin ditto-rs -- --ignored clips_cross_between_this_app_and_dittos_own_socket_code)
echo "the app and Ditto's socket code exchanged clips over 127.0.0.1, both ways"

(cd "$repo" && DITTO_RS_NET_REFERENCE_HARNESS="$harness" cargo test -q -p ditto-rs --bin ditto-rs -- --ignored files_cross_between_this_app_and_dittos_own_file_code)
echo "the app and Ditto's file code copied files over 127.0.0.1, both ways"
