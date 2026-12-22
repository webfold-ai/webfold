# Hosts - running seo-suite in webfold (item 782)

The upstream suite documented 10 agent hosts; this port collapses them onto
the hosts webfold actually targets. Hosts outside this matrix are recorded
here rather than dropped.

| Host | Support | Notes |
|---|---|---|
| Claude Code | First-class | skills discovery, SessionStart hook (`hooks/hooks.json`), the seven commands, the three subagents; install via `install.sh` or the repo path |
| AGENTS.md-standard hosts (codex, cursor, copilot, gemini-cli, windsurf, goose, amp, kiro) | Supported | the scripts are plain stdlib Python invoked as printed by SKILL.md; frontmatter features (subagents, commands) are Claude Code surfaces and are skipped elsewhere |
| zcode | Out of scope | the upstream's `.zcode-plugin/` packaging was recorded N-A in the coverage record; revisit if webfold adds the host |

Host-specific conventions carried from the upstream and adapted:

- **Context budgets**: SKILL.md stays under the 500-line frontmatter-contract
  limit; deep material lives in `references/` and is linked, not inlined.
- **Frontmatter**: `name` + `description` under 1024 chars; metadata keys
  are advisory for hosts that ignore them.
- **Discovery paths**: `install.sh` places the package in `~/.claude/skills/`
  or the project's `.claude/skills/`; `scripts/playbook.py skill-dir` prints
  the resolved install location at run time.
- **Hooks**: the SessionStart playbook injection uses the Claude Code hook
  schema; other hosts run `playbook.py context` manually at session start.
