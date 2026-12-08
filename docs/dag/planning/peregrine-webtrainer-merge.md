# Merging peregrine-ng into webtrainer, and renaming webtrainer to peregrine

**Date:** 2026-11-23. **Owner decision.** The two repos become one, and the one is called
`peregrine`. The point is that there is no practical difference between the two paths: the
training path and the serving path stop being two repositories and become two halves of one.

## 0. The shape of the move

| step | what | why it is in this order |
|---|---|---|
| 1 | land **peregrine-ng's** open work in webtrainer | the serving half arrives first, while peregrine-ng still exists and still has its own PRs |
| 2 | land **webtrainer**'s open work in webtrainer | the training half's own PRs close before the history moves |
| 3 | the **rename**: `webtrainer` -> `peregrine` | last, so no PR is ever open against a name that is about to disappear |
| 4 | the **pins**: every dependent repo's dependency on either name, in the same PR as the rename | a pin to a renamed repo that is not updated in step 4 breaks the build of every consumer at once |

## 1. What step 1 actually contains

peregrine-ng's open work, in the order it must land:

- **PR #13** (`yokoszn/image-decision-boundary`): the image-conditioned decision path - the image
  lift read from the **modality crate** (webfold-ai/webfold-experiments PR #4), the typed read as a
  rank-one update, the serving surface's published capabilities, the chat route's refusal of an
  image part by name, and the base-vs-head latency evidence. It carries the `modalities` git dep
  and the modelfold pin at `729d436` (the same rev the modality crate pins, so one copy of the
  core).
- **the cannot-tell channel** (in flight): the typed decision's answer becomes a cell-backed
  interval, and the third outcome - CannotTell - is the cell's own interval, licensed by
  `meet_ofBounds_iff`. This is the item that is currently written down as a caveat; it is fixed
  before the merge, not after.
- the serving surface's remaining axum-to-servelet work, if it is not finished by then.

Each lands as its own PR against webtrainer, with the file moves made explicit (git records the
rename; the review sees it as a rename).

## 2. What step 3 (the rename) involves, in order

1. the **GitHub repository rename** (Settings -> rename), which keeps the old name redirecting
   for the fetch path;
2. the **crate name** in `Cargo.toml` (`peregrine`, and the package's directory layout follows the
   repo's own convention);
3. the **binary names** and the `[[bin]]` entries, and every path that names them (the launch
   scripts, the nix derivations, the compose files, the systemd units, the dashboards);
4. the **pins** in every dependent repo - `webtrainer`, `peregrine-ng`'s own consumers, the
   harness repos, the bench repos - each in a PR that lands with the rename, never after it;
5. the **CI and nix**: the flake inputs, the build matrix, the release workflow, the publish
   credentials (`CARGO_REGISTRY_TOKEN` is scoped to the crate name, so the publish step changes
   with the name);
6. the **docs**: the READMEs, the AGENTS.md, the proof tables, the evidence rows, the Operately
   task ids that carry the old name in their text (the record keeps the old name in the text, and
   the *links* are updated);
7. the **tags and releases**: the release tags are renamed or re-cut, and the release notes say
   which name the version was published under.

**History is preserved.** The rename is a rename: `git` keeps the commits, the authors and the
dates, and the old name stays in the history and in the redirects. Nothing is re-initialised, and
no commit is rewritten.

## 3. The invariants

- no PR is open against `webtrainer` or `peregrine-ng` when the rename lands;
- every dependent repo's pin is updated in the same PR as the rename, and the CI gate of each
  consumer is run at the rename head;
- the licences and the NOTICE files move with the code;
- the two crates' **own** identities do not merge silently: `webtrainer`'s `GramShard` and
  `peregrine-ng`'s decider are different code with different licences and different upstream
  pins; the merge keeps them apart and makes the difference explicit in the tree, rather than
  blending two Gram implementations into one (the same mistake the towers extraction avoided by
  moving whole modules instead of rewriting them);
- apeiron stays at **one** rev across the merged graph (`85b404b8`), and the `ai-gateway`'s
  drift (`d0eda322`) is fixed in the same sweep - see `claims-and-inventory.md`.

## 4. The order of work, and who does it

1. the open peregrine-ng PRs land in webtrainer (part by part, each with its own gate run);
2. webtrainer's own open PRs close;
3. the rename sweep, one repository at a time, with the pins landing in the same PR;
4. the README/AGENTS/docs sweep, and the release re-cut.

Nothing in this sequence requires a force push, and nothing rewrites a commit that is already
merged.
