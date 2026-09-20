#!/usr/bin/env bash
# Push unique work, then delete dead agent worktrees.
# Logs to /home/ctown/projects/worktrees/webfold-scanner/cleanup.log
set -uo pipefail
LOG=/home/ctown/projects/worktrees/webfold-scanner/cleanup.log
DATA=/home/ctown/projects/worktrees/webfold-scanner/dead-list.txt
> "$LOG"

log() { echo "$(date -u +%H:%M:%S) $*" | tee -a "$LOG" ; }

# Parse dead-list.txt (skip MAIN lines). Columns: date | path | branch [| MAIN]
while IFS= read -r line; do
  path=$(echo "$line" | awk '{print $2}')
  branch=$(echo "$line" | awk '{print $3}')
  rest=$(echo "$line" | awk '{print $4}')
  [ -z "$path" ] && continue
  [ -z "$branch" ] && continue
  [ "$rest" = "MAIN" ] && { log "SKIP (main): $path"; continue; }
  # find parent repo
  parent=$(cd "$path" 2>/dev/null && git worktree list --porcelain 2>/dev/null | awk -F' ' '/^worktree /{w=$2} /^HEAD /{h=$2} END{print w}')
  # fallback: walk up looking for .git
  if [ -z "$parent" ]; then
    d=$path
    while [ "$d" != "/" ]; do
      if [ -d "$d/.git" ] || [ -f "$d/.git" ]; then parent=$d; break; fi
      d=$(dirname "$d")
    done
  fi
  log "----"
  log "WT: $path"
  log "BR: $branch"
  log "REPO: ${parent:-UNKNOWN}"
  # dirty check
  if cd "$path" 2>/dev/null; then
    dirty=$(git status --porcelain 2>/dev/null | wc -l)
    log "dirty_files: $dirty"
    # fetch and look for unique commits ahead of upstream
    git fetch --all 2>>"$LOG" >/dev/null
    upstream=$(git rev-parse --abbrev-ref --symbolic-full-name @{u} 2>/dev/null || echo "")
    if [ -n "$upstream" ]; then
      ahead=$(git rev-list --count "$upstream..HEAD" 2>/dev/null)
      log "ahead_of_upstream ($upstream): $ahead"
      if [ "${ahead:-0}" -gt 0 ]; then
        log "PUSH: $branch -> $upstream"
        if git push origin "$branch" 2>>"$LOG"; then
          log "push_ok"
        else
          log "push_FAILED (will still attempt removal)"
        fi
      fi
    else
      # no upstream — check vs parent's main
      parent_main=$(cd "$parent" 2>/dev/null && git symbolic-ref --short HEAD 2>/dev/null || echo "main")
      unique=$(git rev-list --count "$parent_main..HEAD" 2>/dev/null)
      log "unique_vs_parent_main ($parent_main): $unique"
      if [ "${unique:-0}" -gt 0 ]; then
        log "FORCE-PUSH unique commits: $branch -> origin/$branch"
        git push -f origin "$branch" 2>>"$LOG" && log "force_push_ok" || log "force_push_FAILED"
      fi
    fi
  fi
  # remove worktree + branch
  if [ -n "$parent" ]; then
    log "REMOVE worktree"
    if git -C "$parent" worktree remove --force "$path" 2>>"$LOG"; then
      log "worktree_removed"
    else
      log "worktree_remove_FAILED — trying detach+delete"
      git -C "$parent" worktree remove --force --force "$path" 2>>"$LOG" || log "still_failed"
    fi
    log "DELETE branch $branch"
    git -C "$parent" branch -D "$branch" 2>>"$LOG" && log "branch_deleted" || log "branch_delete_FAILED"
  fi
done < "$DATA"
log "DONE"
