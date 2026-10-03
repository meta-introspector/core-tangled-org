#!/usr/bin/env bash
# a deterministic sha1 repo that touches every read path the knot serves:
# several timezones, branches, a merge, annotated and lightweight tags, binary,
# executable, symlink, unicode and no-trailing-newline files, a rename, a
# submodule, and a hand-built commit with gpgsig and change-id headers.
set -euo pipefail

dir=${1:?usage: fixture.sh <dir>}
rm -rf "$dir"
git init -q -b main --object-format=sha1 "$dir"
cd "$dir"
git config core.autocrlf false
git config commit.gpgsign false
git config tag.gpgsign false

at() {
  export GIT_AUTHOR_NAME="${3:-Alice Example}" GIT_AUTHOR_EMAIL="${4:-alice@example.com}"
  export GIT_COMMITTER_NAME="${5:-Alice Example}" GIT_COMMITTER_EMAIL="${6:-alice@example.com}"
  export GIT_AUTHOR_DATE="$1" GIT_COMMITTER_DATE="$2"
}

commit() {
  git add -A
  git commit -q --allow-empty -m "$1"
}

at "2026-01-05T10:00:00+05:30" "2026-01-05T10:00:00+05:30"
mkdir -p src docs
printf '# parity\n\nA fixture for comparing knots.\n' > README.md
printf 'fn main() {\n    println!("hello");\n}\n' > src/main.rs
printf 'pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n\npub fn sub(a: i32, b: i32) -> i32 {\n    a - b\n}\n' > src/lib.rs
printf 'pub fn old() {}\n' > src/old.rs
printf '# guide\n\nsome docs\n' > docs/guide.md
printf 'MIT\n' > LICENSE
commit "initial import"
git tag -a v0.1 -m "first release

with a body paragraph"

at "2026-01-06T09:30:00+00:00" "2026-01-06T11:15:00-04:00" "Bob Example" "bob@example.com"
mkdir -p go assets
printf 'package main\n\nfunc main() {}\n' > go/main.go
printf '#!/bin/sh\necho hi\n' > script.sh
chmod +x script.sh
ln -s README.md link
printf '\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89' > assets/pixel.png
head -c 3000 /dev/zero | tr '\0' '\001' > assets/blob.bin
commit "add go, assets, a script and a link"
base=$(git rev-parse HEAD)

git checkout -q -b feature
at "2026-01-07T08:00:00+09:00" "2026-01-07T08:00:00+09:00" "Carol Example" "carol@example.com"
printf 'package main\n\nimport "fmt"\n\nfunc main() {\n\tfmt.Println("feature")\n}\n' > go/main.go
commit "feature: print something"
at "2026-01-07T09:00:00+09:00" "2026-01-07T09:00:00+09:00" "Carol Example" "carol@example.com"
printf 'feature notes\n' > NOTES.txt
commit "feature: add notes"

git checkout -q main
at "2026-01-08T12:00:00+00:00" "2026-01-08T12:00:00+00:00"
printf 'pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n\npub fn sub(a: i32, b: i32) -> i32 {\n    a - b\n}\n\npub fn mul(a: i32, b: i32) -> i32 {\n    a * b\n}\n' > src/lib.rs
git rm -q docs/guide.md
mkdir -p unicode
printf 'naïve\n' > "unicode/naïve file.txt"
printf 'no newline at the end' > nonl.txt
commit "lib: multiply, drop the guide, add unicode

Longer body explaining the change.

  - with an indented list
  - and trailing spaces   "
git tag v0.2

at "2026-01-09T18:45:00-08:00" "2026-01-09T18:45:00-08:00"
git merge -q --no-ff feature -m "Merge branch 'feature'"

at "2026-01-10T07:00:00+01:00" "2026-01-10T07:00:00+01:00"
git mv src/old.rs src/new.rs
seq 1 4000 | sed 's/^/line /' > big.txt
printf '[submodule "vendor/dep"]\n\tpath = vendor/dep\n\turl = https://example.com/dep.git\n\tbranch = stable\n' > .gitmodules
git add -A
git update-index --add --cacheinfo "160000,$base,vendor/dep"
git commit -q -m "rename, big file, submodule"

# a commit only a hand-built object can make: gpgsig and change-id headers
tree=$(git rev-parse HEAD^{tree})
parent=$(git rev-parse HEAD)
raw=$(mktemp)
{
  printf 'tree %s\n' "$tree"
  printf 'parent %s\n' "$parent"
  printf 'author Dana Example <dana@example.com> 1768150800 +0200\n'
  printf 'committer Dana Example <dana@example.com> 1768154400 -0130\n'
  printf 'gpgsig -----BEGIN PGP SIGNATURE-----\n \n iQEzBAABCAAdFiEE\n -----END PGP SIGNATURE-----\n'
  printf 'change-id kxqyrzlmnoptwsuv\n'
  printf '\n'
  printf 'signed: a commit with extra headers\n\nand a body.\n'
} > "$raw"
signed=$(git hash-object -t commit -w --literally "$raw")
rm -f "$raw"
git update-ref refs/heads/main "$signed"

# a branch that only points at a tag object, and one more branch tip
git branch stale "$base"
git tag -a v0.3 -m "annotated on main" main

git gc -q --prune=now
git rev-parse HEAD >/dev/null
