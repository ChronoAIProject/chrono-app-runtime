#!/bin/sh
# Simulate Cargo at the command boundary, including a successful zero-test run.
set -eu

cargo() {
    [ "$#" -eq 22 ] && [ "$*" = "test --release --locked --all-features --example commands --example workflow --example summer_board --example summer_jobs --test booking --test latest --test window -- --include-ignored --test-threads=1 --show-output" ] || return 64
    printf '%s\n' 'compiler diagnostic' >&2
    printf '%s\n' "$transcript"
    return "$cargo_status"
}

run_examples() { . .github/examples.sh; }

check() {
    status=0
    observed=$(run_examples 2>&1) || status=$?
    if [ "$status" != "$1" ] || [ "$observed" != "compiler diagnostic
$transcript${2:+
$2}" ]; then
        printf 'expected %s %s, received %s\n%s\n' "$1" "${2:-}" "$status" "$observed" >&2
        exit 1
    fi
    checks=$((checks + 1))
}

simulate() {
    transcript='test application_job_recovery ... log message
ok

successes:

---- application_job_recovery stdout ----'
    names=
    while IFS= read -r item; do
        if [ "$item" = "$1" ]; then
            # Neither a substring nor a name outside the passed list is a receipt.
            transcript="$transcript
    $item
test $item ... ignored"
            item="$item-extra"
        fi
        case "$item" in
            broker=*) transcript="$transcript
$item" ;;
            *) names="$names
    $item" ;;
        esac
    done < tests/examples.expected
    transcript="$transcript

successes:$names

test result: ok."
}

checks=0
cargo_status=0
simulate ''
check 0
cargo_status=101
check 101
cargo_status=0
transcript='running 0 tests
test result: ok. 0 passed'
check 1 'missing example result: paired_latency'
while IFS= read -r missing; do
    simulate "$missing"
    check 1 "missing example result: $missing"
done < tests/examples.expected
[ "$checks" -eq 28 ]
printf '%s example checks passed\n' "$checks"
