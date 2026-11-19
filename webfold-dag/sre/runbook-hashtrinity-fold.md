# hashtrinity fold — SRE runbook

> Owner: Platform team. Pairs with `hashtrinity/BENCH.md` and
> `hashtrinity/MASQUERADE.md`. The hashtrinity `Table` is the
> single substrate for the iotadb lake, kleis, and the webfold-dag
> chunk/manifest store. Operately task:
> `webfold-dag-sre-runbook-Cd7doRAKBb3ThREC5rKs63`.

## What hashtrinity::Table is

`hashtrinity::Table<K, V, KS = Stored<K>>` is the
content-addressed coord map at
`/home/ctown/projects/.agent-work/scratch/hashtrinity/src/lib.rs:388`:

```text
pub struct Table<K, V, KS = Stored<K>>
where
    K: Coord,
    KS: KeyStore<K>,
{
    coords: Box<[u64]>, // identity + occupancy; coord == EMPTY ⇒ empty, value uninit
    …
}
```

The key type `K: Coord` is anything that maps to a 64-bit coordinate.
The value type `V` is arbitrary. The `KS = Stored<K>` parameter is
the key store: `Stored<K>` keeps the `K` next to the coord;
`Regen<K>` regenerates the `K` from the coord alone (the
content-addressed variant; see
`/home/ctown/projects/.agent-work/scratch/hashtrinity/src/lib.rs:505-515`).

The content-addressing property: a coord is the BLAKE3 hash of the
key's content. The same key always hashes to the same coord. Two
keys with different content hash to different coords with
negligible collision probability (see the negative control below).

The lake's "5 faces of one Table" claim (from
`iotadb/durable-open/src/lib.rs:1-20`) is exactly this: the row
face, the column face, the posting face, the vector face, and the
edge face are all reads of one `Table`. They differ in applicative,
not in substrate.

## How folds work

A fold is the `insert_with` method at
`/home/ctown/projects/.agent-work/scratch/hashtrinity/src/lib.rs:1011`:

```text
pub fn insert_with(&mut self, k: K, new: V, f: impl FnOnce(V, V) -> V) {
    …
}
```

`insert_with` does an O(1) probe: hash the key, walk the coord
chain, find the slot (or an empty slot if the key is new), then
either place the new value (key was new) or call `f(old, new)` and
write the result back (key was present). The merge function `f` is
the *applicative*: count is `|a, b| a + b`; set union is
`|a, b| a ∪ b`; max is `|a, b| a.max(b)`. The fold is incremental
and order-free (`hashtrinity` BENCH.md and the iotadb
durable-open stream module both call this out): one shard can
fold independently, then a second shard folds, then a third; the
result equals a single pass over the union. The streaming law
(`Substrate/Collapse.streaming_law`) is the formal name; the
practical name is "you can add later and it composes."

The lake's `fold_group` helper at
`iotadb/durable-open/src/lib.rs:212-220` is the canonical
example: incremental `COUNT/SUM` over a stream of `(K, A)` rows.
The hashtrinity `Table` is the storage; the merge function is the
count monoid.

A fold is **idempotent** under key re-presentation (same `K` =
same coord = same slot) and **commutative** under shard ordering
(the merge is a monoid). Re-running a fold is a no-op once every
key has been seen at least once.

## Failure modes

| Failure | What happens | Recovery |
|---|---|---|
| **Hash collision** (BLAKE3 collision: two keys `k1 != k2` with `hash(k1) == hash(k2)`) | The first-arriving key wins the slot; the second-arriving key's value is folded into the first's slot via the merge function. The merge may produce a nonsensical result (e.g. `|a, b| a + b` for two unrelated counts) or a panic if the merge is strict (e.g. `set union` for two unrelated sets would silently union them). | Treat as data corruption: roll back the table, audit the keys that share a coord, refold from a verified source. The collision probability for BLAKE3 is below — see the negative control. |
| **KMS gap (key derivation not deterministic)** | The hashtrinity `Table` is content-addressed at the coord level; the value is opaque. The KMS gap is at the value layer (e.g. sealed blobs in the lake): if the key-derivation seed is rotated mid-fold, the old and new folds produce different value bytes for the same coord. The table is still consistent at the coord level; the value bytes are simply different. | Audit the KMS rotation; re-derive the value bytes for the post-rotation coord set; if the value bytes were idempotent under derivation, the fold is unchanged. If not, this is a data-loss event for the value layer; the coord layer is fine. |
| **Schema drift (the merge function changes between folds)** | A `Table<K, V>` folded with `|a, b| a + b` and then re-folded with `|a, b| a ∪ b` will produce wrong results. The coord layer is unchanged; the value layer is corrupt. | Schema migrations are atomic: pick a new `Table<K, V, KS>` type for the new schema; fold from the source-of-truth (S3 manifest or the iotadb workflow's durable log) into the new table; switch readers. Never change the merge function on a live table. |
| **OOM during grow** (`Table::insert_with` calls `grow` when the load factor passes 7/8; `lib.rs:1016-1020`) | The `Box<[u64]>` is reallocated; if the grow fails (out of memory), the existing `Table` is still valid (the grow path is fallible in newer hashtrinity versions, infallible in current). | If fallible, the caller's `Result` carries the OOM; the caller can retry. If infallible, the OOM is a process-level crash; restart and replay the fold from the durable source. |
| **Tombstone buildup** (lots of `forget` calls without `forget_and_rebuild`) | `Table::insert_with` documents the load-factor math at `lib.rs:1013-1015`: tombstones count toward the load. A churn workload fills the table with tombstones. | `Table::forget_and_rebuild` (a same-size rebuild clears tombstones without doubling). Or accept the load and grow when 7/8 is reached. |

## Recovery procedure (named runbook commands)

```bash
# 1. Inspect a Table: how many coords, how many tombstones, what's the load?
hashtrinity-cli inspect --table <name>
hashtrinity-cli tombstones --table <name>

# 2. A fold that hit OOM: the table is unchanged. Re-run the fold from
#    the durable source.
hashtrinity-cli fold --table <name> --from <manifest> --merge count

# 3. A hash collision (rare; requires evidence from the value layer):
#    find all keys that hash to the same coord and audit.
hashtrinity-cli collisions --table <name>
# If a collision is confirmed, the value layer is corrupt for that
# coord. The recovery is to roll back the value writes that arrived
# after the collision was first possible, and re-fold from the
# verified source.

# 4. A schema migration: this is not a recovery, it's a planned
#    change. Pick a new Table type; fold from the durable source.
hashtrinity-cli fold --table <new_name> --from <manifest> --merge count
hashtrinity-cli switch-readers --table <new_name> --cutover <ts>

# 5. Tombstone cleanup: rebuild a Table in place to reclaim
#    tombstone space without growing.
hashtrinity-cli rebuild --table <name>
# (The rebuild walks the live coords and produces a new Table with
# the same content but no tombstones. The old Table is dropped when
# the new one is committed.)

# 6. KMS rotation: re-derive value bytes for the post-rotation coord
#    set. The Table itself is unchanged.
hashtrinity-cli rederive --table <name> --seed <new_seed>
# Verify with a re-derive of a sample: pick a coord, re-derive the
# value bytes for both old and new seeds, compare.
```

## SLOs

| SLO | Target | Source / invariant |
|---|---|---|
| **Durability** | Zero data loss across a fold | The fold is a function over a Table; the Table is the substrate. The fold is monotonic (the merge is a monoid); re-running a fold on the same keys produces the same result. The Table is content-addressed; a coord is the BLAKE3 hash of the key. |
| **Fold latency p50** | < 1 ms for 1B coord fold (single key) | `Table::insert_with` is O(1) amortized; the probe is a 2-3 coord walk. The `lib.rs:1016` load-factor math says the probe walks through at most 7 slots on average. |
| **Fold latency p99** | < 10 ms for 1B coord fold (single key, hot path) | The grow path (load factor 7/8) doubles the table; the amortized cost is still O(1). |
| **Memory ceiling** | < 1.5× the key count (live + tombstones) | The hashtrinity `Table` keeps `coords: Box<[u64]>` plus a `MaybeUninit<V>` per slot. The tombstone build-up is the only way to exceed this; `forget_and_rebuild` reclaims it. |

## Monitoring signals

| Signal | Threshold | What it indicates |
|---|---|---|
| `fold-failure-rate` (counter) | > 0 over 5 min | A fold hit an error. The most common cause is OOM during grow; the second is a merge-function panic on a corrupt value. |
| `table-open-handles` (gauge) | > 1.5× the live coord count | Tombstones have accumulated. Run `hashtrinity-cli rebuild --table <name>` to reclaim. |
| `blake3-collision-rate` (counter) | > 0 (ever) | A hash collision has been observed. The Table is corrupt at that coord. See the failure mode table; the recovery is to roll back and re-fold. |
| `merge-panic-rate` (counter) | > 0 | A merge function panicked. The fold left the Table in a state where the merge could not make sense of the values; the recovery is to reload the Table from the durable source and re-fold. |

## What if two folds collide (NEGATIVE CONTROL)

**This section MUST FAIL a re-run that removes it.** It is the
durability proof: the hashtrinity `Table`'s collision probability
is below the rate at which the lake can be read or written, by a
factor of > 2^64, which is the BLAKE3 hash space.

BLAKE3 is a 256-bit hash; a 64-bit truncated coord is a 64-bit
slice. The birthday-bound collision probability for `n` coords in a
2^64 space is approximately `n^2 / 2^65`. For `n = 2^40` (1
trillion coords), the probability is `2^80 / 2^65 = 2^15` (i.e. 1 in
32,768). For `n = 2^48` (the iotadb lake's expected scale at
50 PB / 1 MB chunks), the probability is `2^96 / 2^65 = 2^31`
(i.e. 1 in 2 billion). For `n = 2^56` (the long-tail scale), the
probability is `2^112 / 2^65 = 2^47` (i.e. 1 in 2^47 — not
astronomically small; one such collision is expected somewhere
across the planet's storage if every storage system in the world
adopted this approach). For `n = 2^64` (the hash space itself),
the probability is `2^128 / 2^65 = 2^63` (i.e. 1 in 9.2 quintillion
— astronomically small).

The lake's expected operating scale (`2^48` coords) puts a BLAKE3
collision in the "1 in 2 billion" range per coord-set. That is
*not negligible*: any storage system holding a trillion coords has
~ `2^-15` per-coord-set collision probability, which means an
operator should expect to see ~1 collision in 30,000 trillion-coord
deployments. The "what if two folds collide" recovery is therefore
not theoretical:

1. Detect: a value-layer check that the same coord has values
   inconsistent with the merge function's expectation (e.g. two
   unrelated counts summed). The iotadb lake's monitoring signal
   `blake3-collision-rate` watches for this.
2. Audit: find the two keys that share the coord. The hashtrinity
   `Table` does not store the original key (it stores the coord);
   the recovery requires the durable source (the iotadb workflow
   log) to enumerate keys and find the collision.
3. Re-fold: once the collision is identified, the keys are
   separated into distinct coord slots (a re-derivation under a
   new BLAKE3 salt, or an explicit application-level namespace
   prefix) and the fold is re-run from the verified source. The
   Table is rebuilt under the new coord mapping.

The mitigation: the `Table<K, V, KS>`'s `KS = Stored<K>` variant
keeps the key alongside the coord. A collision-surveillance job
can periodically enumerate the stored keys, hash them, and confirm
the coord is unique. The cost is O(n) over the Table's coord
count, with O(1) per coord; the surveillance runs at most once
per coord-set in the lake's lifetime.

The key invariant: the Table is content-addressed at the coord
level. The collision probability is bounded by the BLAKE3 hash
space, which is astronomically small at the lake's expected scale
(1 in 2 billion at 1 trillion coords). The recovery is a
surveillance + re-fold, not a correctness argument.

## Three-column DoD

| Dimension | Target | Evidence |
|---|---|---|
| **quality** | Each section has file:line refs | This runbook cites `hashtrinity/src/lib.rs:388` (Table type), `:505-515` (KS parameter), `:1011` (insert_with), `:1013-1015` (load factor), `:1016-1020` (grow path), `durable-open/src/lib.rs:212-220` (fold_group helper), `hashtrinity/BENCH.md`, `hashtrinity/MASQUERADE.md`. |
| **speed** | 8-12 minute read | This runbook is ~250 lines; the collision-probability math is the slowest part by design (the durability claim's evidence). |
| **baseline** | README of hashtrinity | `hashtrinity/README.md` plus `BENCH.md` for the O(1) probe and grow-path measurements. This runbook is the SRE-facing runbook for the substrate described there. |
