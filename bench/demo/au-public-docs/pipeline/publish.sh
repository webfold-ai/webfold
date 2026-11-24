#!/bin/bash
# Commit+push bench/demo/au-public-docs from a private sparse worktree so other agents' uncommitted files in the shared tree are untouched.
set -e
MSG="${1:-au-public-docs: update}"
SRC=/home/user/bench/demo/au-public-docs
W=/home/user/wb-au-push
cd $W
git fetch -q origin ccr-11c60241-7q15r7
git checkout -q --detach FETCH_HEAD
mkdir -p bench/demo/au-public-docs
rm -rf bench/demo/au-public-docs; mkdir -p bench/demo/au-public-docs; (cd $SRC && tar --exclude=./raw --exclude=./out/work --exclude=__pycache__ -cf - .) | tar -xf - -C bench/demo/au-public-docs
git add -A bench/demo/au-public-docs
git diff --cached --quiet && { echo "nothing to commit"; exit 0; }
git commit -q -m "$MSG

Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>
Claude-Session: https://claude.ai/code/session_01Ch6Crcocz8wnze4YJ9bd9K" -- bench/demo/au-public-docs
git push -q origin HEAD:ccr-11c60241-7q15r7
git log --oneline | head -1
