# Results: what produced what, and what is current

Every result file carries its own manifest: the exact `argv`, the **harness binary sha256**, the sha256 of every input
file, the iotaDB source sha + binary sha256 + pin line, the upstream pins, the UTC time and the **workspace** the index
lived in. A result you cannot match to a harness is not a result.

## `results/final/` - the current harness

Produced by the workspace-scope harness (harness sha256 `a50ce6cb94c87e3f1f503187340adbbb28f78d721a691b0af433bd9bf158f684`),
against **iotadb `5b4b587ef81c56ea7ca10312c871cd2f40b9267f`** (binary sha256
`1bf24e0307e2c0ff33ad31292f401cba89aa89e5a8c870f0a97db0be3440abd4`, `pin_verified: true`):

| file | what |
|---|---|
| `iotadb-or.<site>.json`, `iotadb-and.<site>.json` | the iotaDB posting BM25 arm, both query modes, three build runs each |
| `control-random.<site>.json`, `control-reversed.<site>.json` | the negative controls: a random ranker and a reversed ranking |
| `isolation.json` | **the workspace isolation control**: two workspaces, one server, two tables, zero cross-hits |

The quality columns are unchanged from the previous iotaDB pin (`4d4e5af`): recall@10 on the hand-labelled held-out
queries is identical to three decimals for every arm, corpus and mode. The timings differ (the box is shared); the
quality numbers are the claim.

`isolation.json` says it in one line:

```
workspace_a personal   table_a corpus-t-8813b84af1748cfc   docs_a 190
workspace_b org:7      table_b corpus-t-ea49068009c64bbe   docs_b 273
a_docs_found_in_b []   b_docs_found_in_a []   a_only_word_hits_in_b 0   isolated true
```

A word that exists only in workspace A returns **nothing** from workspace B's table, on the same server.

## `results/INVALID-*` - superseded

These were produced by the pre-scope harness (harness sha256 `dbe2609e9f19bf9e…`, iotaDB pin `4d4e5af`) and by runs
whose pin or inputs did not hold. They are kept, not deleted, and they are not the current numbers. The `memvid-*` and
`maw` arms among them are pending a re-run with the current harness: the scope plumbing does not change what those
single-tenant systems do (their scope is RECORDED, NOT ENFORCED, and their notes say so), so their measured quality and
speed stand, but the manifest's harness sha256 no longer matches the binary in this tree.
