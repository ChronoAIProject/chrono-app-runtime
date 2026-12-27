#!/bin/sh
# No network, subprocess tools or credentials. Source the same publisher used by Actions.
set -u
. .github/release.sh

GITHUB_REPOSITORY=ChronoAIProject/chrono-app-runtime
CHECK_SHA=0123456789abcdef0123456789abcdef01234567
CHECK_ID=11 CHECK_ATTEMPT=2 CHECK_NUMBER=7
root=repos/$GITHUB_REPOSITORY

verify_release() {
    IFS= read -r input
    case "$1" in
        template-run-v1)
            [ "$input" = "{\"repository\":\"$GITHUB_REPOSITORY\",\"branch\":\"$CHECK_BRANCH\",\"workflow\":\"file-checks.yml\",\"sha\":\"$CHECK_SHA\",\"run\":{}}" ] || exit 81
            [ "$scenario" != bad_run ] || exit 71 ;;
        template-acceptance-v1)
            [ "$input" = "{\"sha\":\"$CHECK_SHA\",\"required_jobs\":[\"check / push\"],\"step\":\"Canonical harness check\",\"jobs\":[]}" ] || exit 82
            [ "$scenario" != bad_job ] || exit 72 ;;
        *) exit 83 ;;
    esac
}

gh() {
    [ "$1" = api ] || exit 84
    shift
    case "$1" in
        "$root/actions/runs/11/attempts/2") echo '{}' ;;
        "$root/actions/runs/11/attempts/2/jobs?per_page=100") echo '[]' ;;
        "$root/git/ref/heads/$CHECK_BRANCH")
            if [ "$scenario" = stale ]; then echo newer; else echo "$CHECK_SHA"; fi ;;
        "$root/contents/Cargo.toml?ref=$CHECK_SHA")
            case $scenario in
                invalid) return 0 ;;
                legacy) echo 0.1.0 ;;
                *) echo 0.1.1 ;;
            esac ;;
        "$root/git/matching-refs/tags/v0.1.1"*)
            if [ "${published-}" != "" ]; then
                if [ "$scenario" = changed ]; then echo commit:other; else echo "commit:$CHECK_SHA"; fi
                return
            fi
            case $scenario:$1 in
                sealed:*/v0.1.1|collision:*/"$expected_tag") echo commit:other ;;
                resume:*/"$expected_tag"|exists:*/"$expected_tag"|wrong_channel:*/"$expected_tag") echo "commit:$CHECK_SHA" ;;
                network:*) exit 73 ;;
            esac ;;
        "$root/releases?per_page=100")
            case $scenario in
                exists) echo "false:$preview:$CHECK_SHA" ;;
                wrong_channel) echo "false:false:$CHECK_SHA" ;;
            esac ;;
        --method)
            [ "$2" = POST ] || exit 85
            case "$3" in
                "$root/git/refs")
                    [ "$*" = "--method POST $root/git/refs -f ref=refs/tags/$expected_tag -f sha=$CHECK_SHA --silent" ] || exit 86
                    echo created-ref ;;
                "$root/releases")
                    case " $* " in
                        *" -f tag_name=$expected_tag -f target_commitish=$CHECK_SHA -F prerelease=$preview -f make_latest=$latest "*) ;;
                        *) exit 87 ;;
                    esac
                    echo created-release
                    [ "$scenario" != lost_response ] || exit 74 ;;
                *) exit 88 ;;
            esac ;;
        "$root/git/ref/tags/$expected_tag")
            if [ "$scenario" = moved ]; then echo commit:other; else echo "commit:$CHECK_SHA"; fi ;;
        "$root/releases/tags/$expected_tag")
            if [ "$scenario" = draft ]; then echo "true:$preview:$CHECK_SHA"; else echo "false:$preview:$CHECK_SHA"; fi ;;
        *) exit 89 ;;
    esac
}

check() {
    scenario=$1 CHECK_BRANCH=$2
    if [ "$CHECK_BRANCH" = main ]; then
        expected_tag=v0.1.1 preview=false latest=true
    else
        expected_tag=v0.1.1-alpha.7 preview=true latest=false
    fi
    trace=$(publish_runtime 2>&1)
    rc=$?
    case "$trace" in
        *created-ref*created-release*) writes=both ;;
        *created-release*) writes=release ;;
        *created-ref*) writes=ref ;;
        *) writes=none ;;
    esac
    if [ "$rc:$writes" != "$3" ]; then
        echo "$scenario/$CHECK_BRANCH expected $3, got $rc:$writes" >&2
        echo "$trace" >&2
        exit 1
    fi
    echo "ok $scenario/$CHECK_BRANCH"
}

check publish dev 0:both
check publish main 0:both
check unsupported feature 1:none
check bad_run dev 71:none
check bad_job main 72:none
check invalid dev 1:none
check legacy main 0:none
check stale dev 0:none
check sealed dev 0:none
check collision main 1:none
check collision dev 1:none
check resume main 0:release
check exists dev 0:none
check wrong_channel dev 1:none
check network main 73:none
check lost_response dev 74:both
check moved main 1:ref
check draft dev 1:both
check changed dev 1:both
CHECK_NUMBER=00
check invalid_number dev 1:none
