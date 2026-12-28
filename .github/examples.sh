#!/bin/sh
set -eu

result=0
output=$(cargo test --release --locked --all-features \
    --example commands --example workflow --example summer_board --example summer_jobs \
    --test booking --test latest --test window -- --include-ignored --test-threads=1 --show-output) || result=$?
printf '%s\n' "$output"
[ "$result" -eq 0 ] || exit "$result"

# Summer logs can interrupt "test ... ok". Read libtest's final success lists
# and the receipts for the two fault branches inside application_job_recovery.
listed=no
receipts=''
while IFS= read -r line; do
    case "$line" in
        successes:) listed=yes; continue ;;
        broker=*) ;;
        "    "*) [ "$listed" = yes ] || continue; line=${line#"    "} ;;
        *) listed=no; continue ;;
    esac
    receipts="$receipts
$line"
done <<EOF
$output
EOF

[ -s tests/examples.expected ] || exit 1
while IFS= read -r expected || [ -n "$expected" ]; do
    case "$receipts
" in
        *"
$expected
"*) ;;
        *) printf 'missing example result: %s\n' "$expected" >&2; exit 1 ;;
    esac
done < tests/examples.expected
