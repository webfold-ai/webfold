# Scanner kernel proof status

`scan_algebra.rs` is the clean-room algebraic model for scanner kernels. The
Lean results below concern the extracted finite model; they do not by themselves
establish that runtime callers invoke these kernels or satisfy their premises.

## Pipeline and current verification

`scan_algebra.rs` → Charon → Aeneas → generated `ScanMath.lean` →
`ScanProofs.lean`. Fresh regeneration and the focused proof gate passed:

```text
cd proof && ../proof/regen.sh --check && lake build ScannerProofs
```

The extraction check reported that the fresh model matched, and Lake completed
the scanner target successfully. At that checked source cut, SHA-256 identities were:
`scan_algebra.rs` `9429dbcf3b0be37a5f4e4838d2709985aa4cb3724b38fc62fd1a1cf9c6486c9b`,
`ScanMath.lean` `18a1f61d7b212757242aef2f470319a7979df257fec0c5134e768192cd9cc07f`,
and `ScanProofs.lean` `34f9d5151984dffb48252c834665d8e47c377fab73edc4807aa53ba959bbf9e2`.

An axiom inventory over the 21 public scanner theorems found no custom,
native-evaluation, or sorry axioms. The reported dependencies are Lean's
standard `propext`, `Classical.choice`, and `Quot.sound`, as applicable. This
scanner inventory is separate from the current 173-declaration Webfold/acquisition audit; it does
not change that count or establish a repository-wide zero-axiom result.

## Bounded grid inverse

`probe_ip_roundtrip` and `probe_port_roundtrip` are bounded inverse laws. They
require both `port_i < n_ports` and
`ip_i.val * n_ports.val + port_i.val ≤ Std.U64.max`, preserving the extracted
u64 wrapping arithmetic. Without the no-overflow premise, the inverse statement
is false. The regression witness
`ip_i = 6148914691236517205`, `n_ports = 3`, `port_i = 2` wraps the linearized
index to `1`, which decodes to `(0, 1)`. Removing the premise made the focused
proof gate fail; the premise was restored and the clean gate passed.

Runtime linkage remains open: `TargetPlan` does not call these model kernels,
and the current source does not establish that its callers satisfy the
no-overflow domain. The bounded Lean results are not runtime scan guarantees.

## Public scanner theorems

1. `odd_mult_is_odd_holds` — permutation multiplier is odd.
2. `blocked_never_emitted` / `unblocked_is_emitted` — blocklist gate behavior.
3. `rate_absorbing_at_cap` — rate gate at its cap.
4. `dedup_{ip,port,proto}_roundtrip` — packed dedup fields round-trip.
5. `syn_cookie_verifies` — SYN cookie verification round-trip.
6. `fp_match_unmatched_orthogonal` — complementary fingerprint decisions.
7. `cidr_host_roundtrip` — extracted CIDR host index round-trip.
8. `shard_in_range` / `shard_owns_self` — extracted shard mapping properties.
9. `probe_ip_roundtrip` / `probe_port_roundtrip` — bounded grid inverses above.
10. `classify_syn_ack_open` / `classify_rst_closed` /
    `classify_silent_filtered` — extracted TCP classification cases.
11. `retry_absorbing` / `retry_measure_decreases` — extracted retry bounds.
12. `backoff_le_cap` — extracted backoff cap.
13. `probe_grid_wrap_counterexample` — concrete finite-width counterexample to
    an unrestricted grid inverse.

Earlier numerical sweeps remain distinct evidence from these machine-checked
Lean statements; they are not evidence that `TargetPlan` uses the model kernels.
