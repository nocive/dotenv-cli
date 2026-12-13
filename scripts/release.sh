#!/usr/bin/env bash
# Prepare a release: bump the version and open a pull request for it.
#
#   scripts/release.sh <major|minor|patch> [-y]
#
# Starting from the latest origin/main, this:
#   1. computes the next version from Cargo.toml (major: 1.4.2 -> 2.0.0,
#      minor: 1.4.2 -> 1.5.0, patch: 1.4.2 -> 1.4.3);
#   2. creates the branch release/v<version>, bumps the version in
#      Cargo.toml and Cargo.lock, and commits;
#   3. pushes the branch (after asking, unless -y) and prints the link to
#      open the pull request.
#
# Merging that pull request releases it: once CI passes on main,
# .github/workflows/auto-release.yml builds, tests, tags and publishes
# v<version>. Your working tree must be clean; you end up back on the branch
# you started from.
set -euo pipefail

die() {
  echo "release.sh: $*" >&2
  exit 1
}

usage() {
  awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "$0" >&2
  exit "${1:-1}"
}

bump="" yes=false
for arg in "$@"; do
  case "$arg" in
    major | minor | patch) [ -z "$bump" ] || usage; bump="$arg" ;;
    -y | --yes) yes=true ;;
    -h | --help) usage 0 ;;
    *) usage ;;
  esac
done
[ -n "$bump" ] || usage

cd "$(git rev-parse --show-toplevel)"
remote=origin
package="dotenv-cli"

# The remote's default branch, usually main.
base=$(git symbolic-ref --short "refs/remotes/$remote/HEAD" 2>/dev/null || echo "$remote/main")
base_branch=${base#"$remote"/}

[ -z "$(git status --porcelain)" ] || die "the working tree has uncommitted changes; commit or stash them first"

echo "Fetching $remote..."
git fetch --quiet --tags "$remote" "$base_branch"

# The current version, from the base branch (not whatever is checked out).
current=$(git show "$base:Cargo.toml" | sed -n 's/^version = "\(.*\)"/\1/p' | head -n 1)
[[ "$current" =~ ^([0-9]+)\.([0-9]+)\.([0-9]+)$ ]] ||
  die "can't bump version '$current' from Cargo.toml: expected X.Y.Z"
major=${BASH_REMATCH[1]} minor=${BASH_REMATCH[2]} patch=${BASH_REMATCH[3]}
case "$bump" in
  major) next="$((major + 1)).0.0" ;;
  minor) next="$major.$((minor + 1)).0" ;;
  patch) next="$major.$minor.$((patch + 1))" ;;
esac
tag="v$next"
branch="release/$tag"

if ! git rev-parse --verify --quiet "refs/tags/v$current" >/dev/null; then
  echo "note: v$current (the version on $base_branch) has not been released yet." >&2
  echo "note: merging this skips it, and $tag is released instead." >&2
fi
! git rev-parse --verify --quiet "refs/tags/$tag" >/dev/null || die "tag $tag already exists"
! git rev-parse --verify --quiet "refs/heads/$branch" >/dev/null || die "branch $branch already exists locally"
[ -z "$(git ls-remote --heads "$remote" "$branch")" ] || die "branch $branch already exists on $remote"

echo "Releasing $current -> $next ($bump) on branch $branch, from $base."

start=$(git symbolic-ref --short -q HEAD || git rev-parse HEAD)
git switch --quiet -c "$branch" "$base"
# From here on, put the user back where they were if anything fails.
cleanup() {
  git reset --quiet --hard
  git switch --quiet "$start"
  git branch --quiet -D "$branch" 2>/dev/null || true
  echo "release.sh: aborted; removed the local branch $branch" >&2
}
trap cleanup EXIT

# Changes `version = "<current>"` to `version = "<next>"` in file $1: the
# first such line, or with `after`, the first one right after line $3.
set_version() {
  awk -v old="version = \"$current\"" -v new="version = \"$next\"" -v after="${3:-}" '
    !done && $0 == old && (after == "" || prev == after) { $0 = new; done = 1 }
    { print; prev = $0 }
    END { if (!done) exit 1 }
  ' "$1" > "$1.new" || { rm -f "$1.new"; die "version $current not found in $1"; }
  mv "$1.new" "$1"
}
# Cargo.toml: the first version line is the [package] version.
set_version Cargo.toml
# Cargo.lock: the version line right after this package's name. (There are
# no dependencies, so this is the only entry that changes.)
set_version Cargo.lock after "name = \"$package\""

if command -v cargo >/dev/null 2>&1; then
  cargo metadata --locked --offline --format-version 1 --no-deps >/dev/null ||
    die "Cargo.lock does not match Cargo.toml after the bump"
else
  echo "note: cargo not found, skipping the Cargo.lock check (CI runs it)" >&2
fi

git diff --stat
git commit --quiet -am "Release $tag"

if ! $yes; then
  read -r -p "Push $branch to $remote? [y/N] " answer
  [[ "$answer" =~ ^[Yy] ]] || die "not pushed"
fi
git push --quiet -u "$remote" "$branch"
trap - EXIT
git switch --quiet "$start"

# Link to open the pull request, for GitHub remotes.
url=$(git remote get-url "$remote")
repo=""
case "$url" in
  git@github.com:*) repo=${url#git@github.com:} ;;
  ssh://git@github.com/*) repo=${url#ssh://git@github.com/} ;;
  https://github.com/*) repo=${url#https://github.com/} ;;
esac
repo=${repo%/}
repo=${repo%.git}

echo
echo "Pushed $branch. Merging its pull request releases $tag."
if [ -n "$repo" ]; then
  echo "Open the pull request:"
  echo "  https://github.com/$repo/compare/$base_branch...$branch?expand=1"
else
  echo "Open a pull request from $branch into $base_branch."
fi
