# The claims we do not make, the work we have, and what directly uses apeiron

**Date:** 2026-11-23. **Branch:** `yokoszn/crw-search-query-plan` (PR webfold-ai/webfold#190).

## 1. The two claims, explored to the end

### 1.1 "A named MLPerf/MLCommons benchmark has been completed to its rules"

**Not claimed, and the wording that stays true:** *our rows are adapted suites under our harness,
not official submissions.*

What MLPerf's rules actually require (the Benchmark Rules v4.x shape): the **official harness**
(or an audited one), the **reference implementation unmodified** in the systems it compares, the
**submission** in the cycle's format, the **audited results** published by MLCommons, and the
**conformance** of the reported numbers to the rules' reporting requirements (which system,
which scenario, which model, which hardware, which software versions). Three consequences follow.

| path | what it costs | what we would have to give up | what we could then claim |
|---|---|---|---|
| **A. submit to the next cycle** | a full system: dataloader + training + inference + the model's reference accuracy, on the benchmark's hardware, with the submission's paperwork and deadlines | the closed-form path is not a reference implementation and would be a *new system* in the rules' sense (it would need its own conformance case) | "an MLPerf Training/Inference submission, audited, at cycle N" |
| **B. run the official harness against our stack** | the official harness must accept a non-reference system (the rules allow it for the "other" column, with the reference kept) and the results must be reported under the cycle's rules | the adapted-suite labelling; our rows become official-system rows | "run under the official harness, in the cycle's report, as a non-reference system" |
| **C. keep calling them adapted suites** | nothing | nothing | what we say now: comparable rows under our harness |

**The exploration's conclusion:** C now, and the path to B is the one worth preparing - B needs the
harness to accept our system, which needs the *same* conformance the rules demand of any system
(the accuracy target on the reference model, the same data pipeline, the same hardware budget).
`apeiron/examples/mlperf_gpu_h2h.rs` is the pattern in miniature - fold, spectrum, solve, table
with the SGD baseline ✓ - and it is a **pattern**, not a submission: it runs one scenario, on one
GPU path, against one baseline, with no conformance case.

**What would have to be true for A or B, item by item** (the list is the work): the dataloader is
the benchmark's, unmodified; the model is trained by our closed form *and* the reference, on the
same data, to the same accuracy target; the inference path is measured with the benchmark's
timing rules (not ours); the hardware is the benchmark's; the results carry the benchmark's
metadata; and a human reads the submission. Until every one of those is true, the row says
"adapted suite", and the word "completed" is not used.

### 1.2 "Closed-form training is superior in general"

**Not claimed, and not supported. The corpus is twelve rows.**

What a general claim needs, and what twelve rows cannot give:

1. **A population, not a selection.** "Superior in general" quantifies over the workloads; twelve
   rows are twelve workloads. Unless the twelve were *sampled* from a stated population, the claim
   is about twelve cases.
2. **Power.** The claim needs an effect size and a variance estimate to say how many rows it takes.
   The rows we have give a variance estimate; they do not give the population it was drawn from.
   So the honest form is "on these twelve workloads", and the power analysis says how many rows
   the next corpus needs.
3. **The controls, per row and in the same family.** The floor is the reservoir baseline (random
   features + ridge) and the incumbent is the SGD/Adam training of the same model on the same
   data ✓; the shuffled control is the same pipeline over a destroyed correspondence ✓. A claim
   that beats the floor but not the shuffle carries no signal, and that is checked per row.
4. **The statistic.** Paired over rows (statfold's paired *t*, or exact McNemar where the
   outcome is binary), with n, the method and an interval on every number ✓.
5. **A pre-registration.** The rows, the metric, the exclusions and the analysis are fixed before
   the next run, or the next corpus is a selection of the rows that flattered the first one.

**The wording ladder** (what each step buys): *twelve rows* -> *a sample from a stated population*
-> *the workload class X* -> *in general*. Each rung needs the rung below it; the corpus is at
rung one, and the claim we may make today is rung one.

## 2. The work we have - the architectures and the domain towers

The instruction to remember the architectures is right: the search work is the one place where
the house had a *score* but no *architecture*, and the cell path is that architecture.

| family | what it is | where | the workloads it serves |
|---|---|---|---|
| the count language model (Family COUNT) | the decoder; Kneser-Ney backoff | `modelfold` (`countlm`), `webtrainer` | segmentation, counting, serving |
| the Gram + ridge (the fold) | the ranking read over a folded statistic | `apeiron::learn::gram`, `webtrainer::GramShard`, `statfold::gram` | ranking over folded statistics; the image lift's read |
| the interval cell | `a + b*x` with the dial; `mul` (the meet), `norm_form`, `upper`/`lower` | `apeiron::cell` | **the search score and its bounds**; the cannot-tell channel |
| the spectral lift (`arch::speclane`) | the lift the cone measures | `modelfold` | the image lift; the domain towers |
| the vision tower | OCR/document vision, teacher-gated CLIP | the modality crate (`migrated/modalities`, was modelfold) | document vision |
| the medical tower | imaging, the ontology, the report surface | the modality crate | radiology reports |
| the audio tower | cavity/LPC features, ASR, diarization, music | the modality crate | audio |
| the rotor LM | the fixed-state recurrence | the modality crate | long-context serving |
| the sparse FFT | the spectral transform | the modality crate | audio/medical spectra |
| the quantizers | GPTQ, ternary, vector codebooks | `modelfold::quant` | the postings' codes; the inference path |
| the GPU path | SIMT, the carrier, the barrier analysis | `modelfold::gpu`, `apeiron::carrier` | the training and inference kernels |
| the training families | countlm, foldtrain, foldnet, nullseed | `modelfold`, `webtrainer` | the closed-form training rows |
| the serving stack | the decider, the lane, the session | `peregrine-ng` | the decision and SystemOne surfaces |

## 3. What directly uses apeiron

Measured on the working trees (the dependency line and the files that name it):

| repo | apeiron dep | files using `apeiron::` | pin |
|---|---|---|---|
| **webfold** | 7 entries | **43** | `85b404b8` |
| **modelfold** | 4 entries | **43** | `85b404b8` |
| **peregrine-ng** | 1 entry | **19** | `85b404b8` |
| **ai-gateway** | 3 entries | 8 | **`d0eda322`** |
| **wirefold** | 2 entries | 1 (it re-exports apeiron) | `85b404b8` |
| **iotadb** | 1 entry | 3 | `85b404b8` |
| sangdb, webtrainer, statfold, verdict, guardfold, transcode | 0 | 0 | - |

**Two findings, both actionable.** (1) The **ai-gateway pins a different apeiron rev** (`d0eda322`)
than every other crate in the house (`85b404b8`), so a build that has both in its graph carries
**two copies of apeiron** - and two copies of a crate whose types are passed across boundaries is
a silent incompatibility. (2) `webtrainer` does not use apeiron directly - its Gram is its own
`GramShard` - which is worth knowing before the two repos are merged: the merge must not import
apeiron into webtrainer's shard types by accident, or the pinned-rev question arrives with the
merge.
