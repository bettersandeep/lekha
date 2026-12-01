#!/bin/sh
# Checks that protect the score. CI runs this before the build.
set -eu
# The path of this script, before the cd. Check 4 compares it with the guard of the base branch.
self="$(cd "$(dirname "$0")" && pwd)/$(basename "$0")"
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)

# 1. The manifest lists each test file and nothing else, and each file
#    matches its checksum. A count is not enough: the paths are compared.
(
	cd tests/slt
	find . -name '*.test' | sed 's|^\./||' | LC_ALL=C sort >"$tmp/files"
	cut -c67- SHA256SUMS | LC_ALL=C sort >"$tmp/listed"
	if ! diff "$tmp/files" "$tmp/listed"; then
		echo "guard: the test files and SHA256SUMS do not list the same paths" >&2
		exit 1
	fi
	sha256sum -c --quiet SHA256SUMS
)

# 2. No dependency. The lock file has one package. The cargo commands in CI
#    use --locked, so a dependency in Cargo.toml that is not in the lock file
#    stops the build.
if [ "$(grep -c '^\[\[package\]\]' Cargo.lock)" -ne 1 ]; then
	echo "guard: Cargo.lock has more than one package" >&2
	exit 1
fi

# 3. In a pull request, a change to the engine and a change to the things
#    that measure it do not go together. Check 1 alone cannot stop a pull
#    request that edits a test file and its checksum in one change.
#    --no-renames: a rename shows its old path too, so a file that moves
#    from the measure side into src/ is seen on both sides.
#    yantra/ is on the measure side: the runner and the brief of the agents
#    check the engine, so the engine does not change with them.
#    .claude/skills/unseen-check/ is there too: it is the check on test
#    files that the agents never see.
#    tests/compare/ is there too, with ci/compare/ under ci/: the comparison
#    with SQLite. Its baseline is an exception, like tests/slt/baseline.txt,
#    so an engine pull request can raise it but cannot change the harness.
#    tests/slt/fullsuite.txt, the counts of the whole suite, is the same kind
#    of exception.
if [ "${GITHUB_EVENT_NAME:-}" = pull_request ] || [ "${GITHUB_EVENT_NAME:-}" = pull_request_target ]; then
	changed=$(git -c core.quotePath=false diff --no-renames --name-only "origin/${GITHUB_BASE_REF}...HEAD")
	# The code that CI checks: the engine, the server, and the site with its wasm glue.
	engine=$(printf '%s\n' "$changed" | grep -E '^(src/|Cargo\.toml$|Cargo\.lock$|server/|site/)' || true)
	measure=$(printf '%s\n' "$changed" | grep -E '^(tests/slt\.rs$|tests/slt/|tests/compare/|\.github/|ci/|yantra/|\.claude/skills/unseen-check/)' | grep -v -E '^tests/(slt|compare)/baseline\.txt$|^tests/slt/fullsuite\.txt$' || true)
	if [ -n "$engine" ] && [ -n "$measure" ]; then
		echo "guard: this pull request changes the engine and the things that measure it" >&2
		printf 'engine:\n%s\nmeasure:\n%s\n' "$engine" "$measure" >&2
		exit 1
	fi

	# 4. The counts and the test code, in ci/guard.py: no count of tests/slt/baseline.txt,
	#    tests/slt/fullsuite.txt or tests/compare/baseline.txt goes the wrong way against the base
	#    branch, and each test of the base that changes is named by the ticket of `Closes #<n>`.
	#    Where the code comes from at run time (rule 6 of AGENTS.md): ci/guard.py of the base branch,
	#    written outside the checkout. python3 -I imports no module of the checkout.
	if git cat-file -e "origin/${GITHUB_BASE_REF}:ci/guard.py" 2>/dev/null; then
		git show "origin/${GITHUB_BASE_REF}:ci/guard.py" >"$tmp/guard.py"
	elif git show "origin/${GITHUB_BASE_REF}:ci/guard.sh" 2>/dev/null | cmp -s - "$self"; then
		echo "guard: the base branch has no ci/guard.py, and its ci/guard.sh is this script" >&2
		exit 1
	else
		# This script is not the guard of the base branch, so it is the fast signal of ci.yml on the
		# pull request that adds ci/guard.py. The guard of the base branch in guard.yml is the one that counts.
		echo "guard: check 4 is skipped: the base branch has no ci/guard.py yet, and this is not its guard"
		echo "guard: ok"
		exit 0
	fi
	if ! command -v python3 >/dev/null 2>&1; then
		echo "guard: python3 is not here, and check 4 needs it" >&2
		exit 1
	fi
	python3 -I "$tmp/guard.py" "origin/${GITHUB_BASE_REF}"
fi
echo "guard: ok"
