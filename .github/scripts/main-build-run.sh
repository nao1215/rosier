#!/usr/bin/env bash
# Prints the id of the Release Smoke run on main that built the release
# archives for a commit, so release.yml can publish them instead of building
# them a third time. A run still going is waited for: the tag is usually
# pushed a few seconds after the merge that started it.
#
# Prints nothing, and exits 0, when no run can supply them: none was started
# for the commit, it failed or was cancelled, an archive has expired, or the
# wait ran out. release.yml then builds the archives itself.
#
#   main-build-run.sh <owner/repo> <commit> [seconds to wait, default 3600]
set -euo pipefail

repo=$1
sha=$2
wait=${3:-3600}

# One artifact per job of build-artifacts.yml.
want=(
  dist-x86_64-unknown-linux-gnu
  dist-aarch64-unknown-linux-gnu
  dist-x86_64-alpine-linux-musl
  dist-aarch64-alpine-linux-musl
  dist-x86_64-pc-windows-msvc
  dist-aarch64-pc-windows-msvc
  dist-aarch64-apple-darwin
)

deadline=$((SECONDS + wait))
while :; do
  # Only a push to main of this repository: a pull request, even one from
  # this repository, must not be able to supply what a release publishes.
  runs=$(gh api "repos/${repo}/actions/workflows/release-smoke.yml/runs?head_sha=${sha}&event=push&branch=main&per_page=20" |
    jq --arg sha "${sha}" --arg repo "${repo}" '[.workflow_runs[]
      | select(.event == "push" and .head_branch == "main" and .head_sha == $sha
               and .head_repository.full_name == $repo
               and .path == ".github/workflows/release-smoke.yml")]')
  id=$(jq -r '[.[] | select(.conclusion == "success")] | first | .id // empty' <<<"${runs}")
  [ -n "${id}" ] && break
  running=$(jq '[.[] | select(.status != "completed")] | length' <<<"${runs}")
  if [ "${running}" -eq 0 ]; then
    echo "No Release Smoke run passed on main for ${sha}." >&2
    exit 0
  fi
  if [ "${SECONDS}" -ge "${deadline}" ]; then
    echo "Release Smoke on main for ${sha} did not finish within ${wait} s." >&2
    exit 0
  fi
  echo "Waiting for Release Smoke on main for ${sha}." >&2
  sleep 60
done

have=$(gh api "repos/${repo}/actions/runs/${id}/artifacts?per_page=100" |
  jq -r '.artifacts[] | select(.expired | not) | .name')
for name in "${want[@]}"; do
  if ! grep -qxF "${name}" <<<"${have}"; then
    echo "Release Smoke run ${id} has no ${name} (expired, or never uploaded)." >&2
    exit 0
  fi
done
echo "${id}"
