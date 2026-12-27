#!/bin/sh
# Sourced by the Release workflow at its own trusted revision.
verify_release() {
    chrono-host-release "$@"
}

release_error() {
    echo "$*" >&2
    exit 1
}

tag_target() {
    gh api "$api/git/matching-refs/tags/$1" --jq \
        ".[] | select(.ref == \"refs/tags/$1\") | [.object.type,.object.sha] | join(\":\")"
}

publish_runtime() {
    set -eu
    case "$CHECK_BRANCH" in dev|main) ;; *) release_error "Unexpected branch" ;; esac
    case "$CHECK_NUMBER" in ''|0*|*[!0-9]*) release_error "Invalid check run number" ;; esac
    api=repos/$GITHUB_REPOSITORY
    attempt=$api/actions/runs/$CHECK_ID/attempts/$CHECK_ATTEMPT
    run=$(gh api "$attempt")
    printf '{"repository":"%s","branch":"%s","workflow":"file-checks.yml","sha":"%s","run":%s}\n' \
        "$GITHUB_REPOSITORY" "$CHECK_BRANCH" "$CHECK_SHA" "$run" | verify_release template-run-v1
    jobs=$(gh api "$attempt/jobs?per_page=100" --jq '.jobs')
    printf '{"sha":"%s","required_jobs":["check / push"],"step":"Canonical harness check","jobs":%s}\n' \
        "$CHECK_SHA" "$jobs" | verify_release template-acceptance-v1

    head=$(gh api "$api/git/ref/heads/$CHECK_BRANCH" --jq '.object.sha')
    if [ "$head" != "$CHECK_SHA" ]; then echo "Superseded push"; return; fi
    # The manifest starts with [package]. Read only its plain numeric version.
    version=$(gh api "$api/contents/Cargo.toml?ref=$CHECK_SHA" --jq '
        .content | @base64d | split("\n[")[0] | split("\n")[]
        | select(test("^version *= *\"(0|[1-9][0-9]*)[.](0|[1-9][0-9]*)[.](0|[1-9][0-9]*)\"$"))
        | split("\"")[1]')
    case "$version" in
        ''|*[!0-9.]*) release_error "Expected a single numeric Cargo package version" ;;
        0.1.0) echo "Preserving the original v0.1.0"; return ;;
    esac
    tag=v$version
    preview=false latest=true
    if [ "$CHECK_BRANCH" = dev ]; then
        stable=$(tag_target "$tag")
        if [ -n "$stable" ]; then echo "$tag already tagged. Bump the package version."; return; fi
        tag=$tag-alpha.$CHECK_NUMBER
        preview=true latest=false
    fi

    # Create-only refs prevent a race from attaching a release to a different commit.
    ref=$(tag_target "$tag")
    if [ -z "$ref" ]; then
        gh api --method POST "$api/git/refs" -f "ref=refs/tags/$tag" -f "sha=$CHECK_SHA" --silent
    elif [ "$ref" != "commit:$CHECK_SHA" ]; then
        release_error "Conflicting tag $tag"
    fi
    actual=$(gh api "$api/git/ref/tags/$tag" --jq '[.object.type,.object.sha] | join(":")')
    [ "$actual" = "commit:$CHECK_SHA" ] || release_error "Unexpected target for $tag"

    # A retry can resume after tag creation or after a lost release response.
    fields='[.draft,.prerelease,.target_commitish] | map(tostring) | join(":")'
    existing=$(gh api "$api/releases?per_page=100" --paginate --jq \
        ".[] | select(.tag_name == \"$tag\") | $fields")
    if [ -z "$existing" ]; then
        gh api --method POST "$api/releases" -f "tag_name=$tag" -f "target_commitish=$CHECK_SHA" \
            -F "prerelease=$preview" -f "make_latest=$latest" -f "name=$tag" \
            -f "body=Verified $CHECK_BRANCH push $CHECK_SHA. https://github.com/$GITHUB_REPOSITORY/actions/runs/$CHECK_ID/attempts/$CHECK_ATTEMPT" --silent
    elif [ "$existing" != "false:$preview:$CHECK_SHA" ]; then
        release_error "Conflicting release $tag"
    fi
    published=$(gh api "$api/releases/tags/$tag" --jq "$fields")
    [ "$published" = "false:$preview:$CHECK_SHA" ] || release_error "Unexpected release for $tag"
    final=$(tag_target "$tag")
    [ "$final" = "commit:$CHECK_SHA" ] || release_error "Unexpected tag after publishing $tag"
    echo "$tag verified at $CHECK_SHA"
}
