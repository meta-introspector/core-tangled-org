#!/usr/bin/env bash
# Build one repository per rebase case and record what `git rebase` makes of it, so the Rust side can
# be held to the real thing.
#
# Each case ends up as a directory containing a repository with these refs:
#
#   onto        the commit to replay onto
#   source      the tip of the commits to replay
#   expected    what `git rebase onto source` produced, absent if git stopped on a conflict
#
# A line per case is appended to `baseline.cases`:  <case-name> <conflicted:0|1>
set -eu -o pipefail

export GIT_CONFIG_GLOBAL=/dev/null
export GIT_CONFIG_SYSTEM=/dev/null
export GIT_AUTHOR_NAME=author
export GIT_AUTHOR_EMAIL=author@example.com
export GIT_COMMITTER_NAME=committer
export GIT_COMMITTER_EMAIL=committer@example.com
export GIT_TERMINAL_PROMPT=0

# Keep this in sync with `REBASE_COMMITTER_*` in tests/rebase/main.rs: the replayed commits must be
# byte-identical to git's, which means the committer has to match down to the second.
readonly REBASE_DATE="1700009999 +0000"

tick_time=1700000000
function tick() {
  tick_time=$((tick_time + 60))
  export GIT_AUTHOR_DATE="$tick_time +0000"
  export GIT_COMMITTER_DATE="$tick_time +0000"
}

function new_case() {
  local name=${1:?case name}
  mkdir -p "$name"
  cd "$name"
  tick_time=1700000000
  tick
  git init -q -b main .
  git config core.autocrlf false
}

# Run the reference rebase and record the result. Must be called from inside a case directory, with
# `onto` and `source` already pointing somewhere.
#
# The rebase runs on a *detached* HEAD on purpose: rebasing the `source` branch would move it to the
# result, and then `onto..source` would be git's output rather than the input we want to replay.
function record() {
  local name=${1:?case name}
  shift
  git symbolic-ref HEAD refs/heads/source
  git reset -q --hard source
  git clean -qfdx
  git checkout -q --detach source
  local conflicted=0
  if GIT_COMMITTER_DATE="$REBASE_DATE" git rebase "$@" onto >/dev/null 2>&1; then
    git branch -f expected HEAD
  else
    conflicted=1
    git rebase --abort >/dev/null 2>&1 || true
  fi
  echo "$name $conflicted" >> ../baseline.cases
  cd ..
}

function commit() {
  tick
  local message=${1:?message}
  git add -A
  git commit -q --allow-empty -m "$message"
}

# A commit carrying arbitrary extra headers, written by hand because `git commit` cannot make one.
# Usage: commit_with_headers <message> <header-line>...
function commit_with_headers() {
  tick
  local message=${1:?message}
  shift
  git add -A
  local tree parent
  tree="$(git write-tree)"
  parent="$(git rev-parse HEAD)"
  {
    echo "tree $tree"
    echo "parent $parent"
    echo "author $GIT_AUTHOR_NAME <$GIT_AUTHOR_EMAIL> $GIT_AUTHOR_DATE"
    echo "committer $GIT_COMMITTER_NAME <$GIT_COMMITTER_EMAIL> $GIT_COMMITTER_DATE"
    local header
    for header in "$@"; do echo "$header"; done
    echo
    echo "$message"
  } > .commit-raw
  local id
  id="$(git hash-object -t commit -w --stdin < .commit-raw)"
  rm -f .commit-raw
  git update-ref HEAD "$id"
}

# --- linear: three commits replayed onto an advanced base -------------------------------------
new_case linear
  echo base > base.txt && commit base
  git branch fork
  echo one > one.txt && commit "onto one"
  echo two > two.txt && commit "onto two"
  git branch onto
  git symbolic-ref HEAD refs/heads/fork && git reset -q --hard fork && git clean -qfdx
  echo a > a.txt && commit "pick a"
  echo b > b.txt && commit "pick b"
  echo c > c.txt && commit "pick c"
  git branch source
record linear

# --- extra headers: git drops them, we must not -----------------------------------------------
new_case extra-headers
  echo base > base.txt && commit base
  git branch fork
  echo one > one.txt && commit "onto one"
  git branch onto
  git symbolic-ref HEAD refs/heads/fork && git reset -q --hard fork && git clean -qfdx
  echo a > a.txt && commit_with_headers "pick with change-id" \
    "change-id zzzzkzkzkzkzkzkzkzkzkzkzkzkz" "x-custom just because"
  echo b > b.txt && commit "plain follow-up"
  git branch source
record extra-headers

# --- a stale signature must be stripped -------------------------------------------------------
new_case stale-signature
  echo base > base.txt && commit base
  git branch fork
  echo one > one.txt && commit "onto one"
  git branch onto
  git symbolic-ref HEAD refs/heads/fork && git reset -q --hard fork && git clean -qfdx
  echo a > a.txt && commit_with_headers "signed pick" \
    "gpgsig -----BEGIN PGP SIGNATURE-----" \
    "mergetag not-really-a-tag"
  git branch source
record stale-signature

# --- content conflict on the same line --------------------------------------------------------
new_case conflict
  printf 'one\ntwo\nthree\n' > file.txt && commit base
  git branch fork
  printf 'one\nONTO\nthree\n' > file.txt && commit "onto changes the middle"
  git branch onto
  git symbolic-ref HEAD refs/heads/fork && git reset -q --hard fork && git clean -qfdx
  printf 'one\nSOURCE\nthree\n' > file.txt && commit "source changes the middle"
  git branch source
record conflict

# --- already applied upstream: becomes empty, so git drops it ---------------------------------
new_case becomes-empty
  echo base > base.txt && commit base
  git branch fork
  echo shared > shared.txt && commit "onto adds shared"
  git branch onto
  git symbolic-ref HEAD refs/heads/fork && git reset -q --hard fork && git clean -qfdx
  echo shared > shared.txt && commit "source adds the very same shared"
  echo after > after.txt && commit "and something else"
  git branch source
record becomes-empty

# --- started empty: git keeps it --------------------------------------------------------------
new_case starts-empty
  echo base > base.txt && commit base
  git branch fork
  echo one > one.txt && commit "onto one"
  git branch onto
  git symbolic-ref HEAD refs/heads/fork && git reset -q --hard fork && git clean -qfdx
  commit "deliberately empty"
  echo a > a.txt && commit "pick a"
  git branch source
record starts-empty

# --- rename on one side, edit on the other: rename detection has to kick in --------------------
new_case rename-and-edit
  printf 'alpha\nbeta\ngamma\ndelta\nepsilon\nzeta\neta\ntheta\n' > old-name.txt && commit base
  git branch fork
  git mv old-name.txt new-name.txt && commit "onto renames the file"
  git branch onto
  git symbolic-ref HEAD refs/heads/fork && git reset -q --hard fork && git clean -qfdx
  printf 'alpha\nbeta\ngamma\ndelta\nepsilon\nzeta\neta\nTHETA\n' > old-name.txt && commit "source edits the file"
  git branch source
record rename-and-edit

# --- the source is already based on the tip: pure reparenting ----------------------------------
new_case already-based
  echo base > base.txt && commit base
  git branch onto
  echo a > a.txt && commit "pick a"
  echo b > b.txt && commit "pick b"
  git branch source
record already-based --no-ff
