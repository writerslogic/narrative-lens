# Architecture

Narrative Lens turns analyzer signals into manuscript level interpretation. Its Rust library has three analyzer families—`craft`, `structure`, and `continuity`—that share text and confidence primitives in `substrate`. The optional manuscript facade coordinates available passes into findings with source evidence, coverage, controls, chronology, and revision comparison. Rust and Node consumers can call standalone analyzers or the facade; the optional CLI adapts files to the same library.

| WritersLogic tool | Role |
| --- | --- |
| Narrative Graph | Extracts entities, coreference, and dialogue signals. |
| BluePencil | Measures prose characteristics. |
| WARM | Retrieves candidate passages for StoryLogic. |
| Narrative Lens | Tests relationships among passage evidence, state changes, author premises and reader disclosures. |
| StoryLogic | Owns persistence, retrieval orchestration and manuscript revisions. |

Capabilities surfaced from Narrative Graph or BluePencil dependencies remain dependency provided. In the current pinned releases, Narrative Graph supplies the shared English lexicon and, under its `model` feature (enabled by this crate's `onnx` feature), the narrative multi-task model for mentions, coreference and quotation speakers, which runs natively on `tract`. BluePencil supplies syllable counting and MATTR, not the manuscript-level measurements and interpretation in this crate. The remaining local extraction adapters and model interfaces cover what those dependencies do not provide. Narrative Lens does not claim ownership of dependency implementations.

The manuscript facade and progressive session share the same evidence reasoning. Independent components can reuse conclusions after an edit. A dependency records its premise, witnesses, opposing passages and support status. Revision comparisons follow lost support to downstream decisions and outcomes. Reader signals use the information disclosed by the requested scene.

## Boundaries

- Analysis is local and deterministic by default. The library does not persist projects or access the network; storage and revision history belong to the caller.
- Heuristics are evidence signals, not editorial verdicts. Unknown and unavailable states are preserved instead of filled by unsupported inference.
- Author supplied setup/payoff and knowledge ledgers are separate from inferred signals. A supplied fact is not silently upgraded into model evidence.
- Semantic novelty is not plot uncertainty. Reader mental model and some thematic analyses remain unavailable where evidence is insufficient.
- Optional ONNX adapters require explicit caller supplied files. They verify declared profiles and hashes, but verification does not establish model accuracy. See [Integration](INTEGRATION.md#local-models).

The crate originated from analysis code extracted from Emathy. Emathy's project storage, branching, and session scoped meaning graph remain outside this library.
