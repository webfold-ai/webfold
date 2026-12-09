# Cluster access

Status: **rule, 2026-12-10.** Operately task
`part-2b-the-private-fork-WYX0QW7vzLZ451dM1oJVR`.

Every agent, CI job and service reaches a Proxmox VE or Proxmox Backup Server
cluster through the Tasmanian Cloud fork of proxxx
([`Tasmanian-Cloud/proxxx`](https://github.com/Tasmanian-Cloud/proxxx), private,
MIT, upstream `fabriziosalmi/proxxx` at
`6540b1a886c9392a574e572428dbd7aaccae7057`). The fork keeps upstream's
`LICENSE` and copyright line and adds `NOTICE.md`.

## The rule

- One client. The fork's PVE REST client, PBS client, SSH layer, TLS pinning
  and audit chain are the client. A service does not carry a second
  hand-rolled Proxmox client.
- No root SSH plus `pct`, `qm` or `pvesh`. `ssh root@<pve> 'pct exec …'` is
  not a sanctioned path; invoke the fork instead. Its SSH gateway is the
  audited path when a command must run on a node.
- No shared admin token in a service environment. The fork's profile holds
  the cluster credential, and the agent identity of the caller is recorded
  next to every mutation.
- A read is a read. A write is planned first.

## The plan and the apply

An agent does not approve its own mutation. It plans it, and a human (or an
approval service holding an enrolled identity's key) signs the plan hash.

Plan:

```sh
proxxx delete 100 --yes --plan --agent ci-runner-7
```

The command runs its reads and stops before the first mutation. The mutation
is recorded, not sent. The output is one JSON document:

```json
{
  "schema": "proxxx.plan/v1",
  "operation": "delete",
  "target": "vmid 100 on pve1",
  "agent": "ci-runner-7",
  "profile": "pve1",
  "risk": {
    "refused": false,
    "max_level": "WARN",
    "items": [{ "level": "WARN", "description": "guest has been up for 12 days" }]
  },
  "calls": [
    { "channel": "pve", "method": "DELETE", "path": "/nodes/pve1/lxc/100" }
  ],
  "exit_code": 0,
  "plan_hash": "sha256:1f0c…"
}
```

`plan_hash` is SHA-256 over the canonical JSON of the other fields. The plan
is stored at `<config_dir>/plans/<plan-hash>.json`, mode 0600.

Approval, signed with Ed25519 by a key under `<config_dir>/approvers/`
(the fleet's enrolled identities, exported as OpenSSH ed25519 public keys):

```json
{
  "schema": "proxxx.approval/v1",
  "decision_id": "dec-2026-12-10-0001",
  "plan_hash": "sha256:1f0c…",
  "approver": "alice@webfold.ai",
  "issued_at": "2026-12-10T09:00:00Z",
  "signature": "base64(ed25519 signature)"
}
```

The document lives at `<config_dir>/approvals/<decision-id>.json`.

Apply:

```sh
proxxx delete 100 --yes --apply dec-2026-12-10-0001 --agent ci-runner-7
```

The fork re-plans the same command, re-derives the hash, loads the approval,
checks the decision id, the plan hash, the enrolled approver key and the
signature, writes the audit record, and then runs the command. A changed
cluster produces a different plan hash, and the approval is refused. A
missing, invalid, unsigned or stale approval exits `8` and sends nothing.

## The audit record

Every PVE REST mutation and SSH command writes a write-ahead entry and an
outcome entry to the local SQLite audit log, each row chained with
HMAC-SHA256 over the previous row. An applied plan writes:

| Column | Value |
| :--- | :--- |
| `action` | `AGENT-APPLY <decision-id>` |
| `user` | the operating system identity (`getuid()` based) |
| `vmid`, `node` | from the planned call's path |
| `params_json` | `{"plan_hash": …, "decision_id": …, "approver": …, "agent": …}` |
| `result` | `sent`, then `exit <code>` or the scrubbed error |

`proxxx audit verify` recomputes the chain.

## Exit codes

`0` success, `2` usage, `3` configuration, `4` authentication or
authorization, `5` not found, `6` pre-flight risk refused, `7` cluster
transient, `8` refused by a local lock (read-only profile, incident freeze,
`--secure`, an unverifiable approval, or an audit write failure), `9` waiting
for approval.

## Linking the fork from a service

A service that already has a store depends on the fork without its default feature:

```text
# Cargo.toml
proxxx = { git = "ssh://git@github.com/Tasmanian-Cloud/proxxx.git", rev = "<40-hex>", default-features = false, features = ["store-redb"] }
```

`store-redb` is the house store and pulls no `libsqlite3-sys`. The default `store-sqlite` feature is for the standalone binary and for upstream parity; a service must not enable it, nor leave default features on.

## What is not sanctioned

- A root SSH key on a Proxmox host used by a script, a CI job or a daemon.
- A PVE API token copied into a service's environment.
- A second Proxmox client in a service or a library.
- A mutation executed from a plan whose hash no approval names.

The fork's own page is `docs/integrations/agent-mode.md` in the proxxx
repository.
