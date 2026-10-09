# Operately task

ID: exad-spike-scaffold-exad-DcgfH3cOS6viIN8rNOOxjN
Name: exad-spike-scaffold-webfold-exad

## Description

EXISTING-HOME: none for the derived-state engine itself (webfold-fleet owns scheduling; iotaDB owns storage). From spike cocoindex-exa-d-engine-spike, Part 1 §0 and Part 4 §12. Decision: build the engine as a new crate webfold-exad under the webfold workspace. The webfold-exad/AGENTS.md records the standing-rule policy from Part 3b §10.2 (serde_json ban inside our own adapter code, reqwest ban in favor of Ptyktos/transport).

### Definition of Done (gate + baseline + negative control):
- GATE: new crate webfold-exad added to webfold/Cargo.toml workspace; cargo check clean; cargo clippy --all-targets -- -D warnings clean; webfold-exad/AGENTS.md records the standing-rule policy
- BASELINE: zero crates (this is the first new crate under webfold/exad/)
- NEGATIVE CONTROL: clippy fails if a `use serde_json` is added under crates/webfold-exad/src/; clippy fails if a `use reqwest` is added under crates/webfold-exad/src/

Cross-refs: doc 2dhVOk1HusP89HY76KKQ4 (Part 1), doc FthO6Vpe7uoNKb7X8n07ec (Part 2), doc DQNFcB79B2aZhu45ODmUJ (Part 3b), doc EfAXUp4ix4RLLKlGe4puq8 (Part 4)
