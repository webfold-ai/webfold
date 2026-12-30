# Documentation outcomes

Run webfold-seo knowledge-audit < receipts.json. Input is a trusted job's JSON object with url, audit_id (UUID), revision (Git SHA) and receipts. Each unique id needs a private evidence_ref and a typed observation. See src/knowledge.rs for all variants and the webfold-audit server's measure-webfold-docs.js for public collection. Example receipt:

    {"id":"install","evidence_ref":"fixture:1","observation":{"kind":"example","executed_successfully":true}}

Freeze the intended cohort and retain the original evidence privately. Run one revision, task definition and tokenization per batch. The reducer trusts the upstream grader and cannot infer missing cases. Report coverage alongside these observed-only statistics. Null means no denominator. Never fold them into structural SEO or AFDocs scores.

- Grade discrete fact claims against a pinned authority. A route match is narrower than runtime correctness.
- Include every documentation-required shipped release, UTC seconds. Omit verified_s for open drift. Mean verification lag excludes open changes and floors pre-release availability at zero.
- Count all requests, including failures. Excess and failed may overlap. Charge tokens of incorrect attempts to the correct-answer cohort.
- Require instructions by the designated step, successful execution in isolation, and externally verified task outcomes.
- Include every eligible handoff, including failed delivery. Verify corrections on a subsequent run. Consent and helpfulness are prerequisites for a fixed-window adoption cohort.
- Count restricted marker hits per tested surface. Use private canaries in controlled fixtures. Never emit marker values.
