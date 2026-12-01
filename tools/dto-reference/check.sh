#!/bin/sh
# Check Ditto-RS's exported clips against Ditto's own code, in both directions.
#
#   tools/dto-reference/check.sh <Ditto source folder>
#
# 1. Builds the harness around Ditto's code (build.sh).
# 2. Makes the reference files again and compares what Ditto's code reads out of them with what
#    is in the repository (crates/ditto-core/tests/fixtures/dto).
# 3. Runs the tests that hold Ditto-RS to those files (tests/clip_file_reference.rs): it reads out
#    of what Ditto exported what Ditto itself does.
# 4. The other direction: Ditto-RS exports clips of every kind and Ditto's code imports them.
#
# Everything is written under target/dto-reference. Nothing leaves this computer.
set -eu
if [ $# -lt 1 ]; then
    echo "usage: $0 <Ditto source folder>" >&2
    exit 2
fi
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
work="$repo/target/dto-reference"
fixtures="$repo/crates/ditto-core/tests/fixtures/dto"

sh "$here/build.sh" "$1" "$work"
harness="$work/harness"

rm -rf "$work/fixtures"
python3 "$here/make_fixtures.py" "$harness" "$work/fixtures"
for text in "$work/fixtures"/*.txt; do
    cmp "$text" "$fixtures/$(basename "$text")"
done
for file in "$fixtures"/*.dto; do
    name="$(basename "$file" .dto)"
    "$harness" import "$file" | cmp - "$fixtures/$name.import.txt"
done
echo "the reference files in the repository are what Ditto's code makes and reads"

(cd "$repo" && cargo test -q -p ditto-core --test clip_file_reference)

rm -rf "$work/rust"
(cd "$repo" && DITTO_RS_DTO_REFERENCE_OUT="$work/rust" cargo test -q -p ditto-core --test clip_file_reference -- --ignored write_a_file_for_dittos_code_to_read)
"$harness" import "$work/rust/from-ditto-rs.dto" > "$work/rust/from-ditto-rs.import.txt"
cmp "$work/rust/from-ditto-rs.import.txt" "$work/rust/from-ditto-rs.expected.txt"
echo "Ditto's code imported what Ditto-RS exported, format for format:"
cut -c 1-100 "$work/rust/from-ditto-rs.import.txt"
