<img src="./assets/narrative-lens-logo.svg" alt="Narrative Lens logo" width="100" align="left" />

### Narrative Lens
Evidence grounded interpretation of literary structure, continuity, and manuscript craft.

<br clear="left"/>

<div align="center">

[![CI](https://img.shields.io/github/actions/workflow/status/writerslogic/narrative-lens/ci.yml?branch=main&label=CI)](https://github.com/writerslogic/narrative-lens/actions/workflows/ci.yml)
[![CodeQL](https://github.com/writerslogic/narrative-lens/actions/workflows/codeql.yml/badge.svg?branch=main)](https://github.com/writerslogic/narrative-lens/actions/workflows/codeql.yml)
[![OpenSSF Scorecard](https://img.shields.io/ossf-scorecard/github.com/writerslogic/narrative-lens)](https://securityscorecards.dev/viewer/?uri=github.com/writerslogic/narrative-lens)
[![crates.io](https://img.shields.io/crates/v/narrative-lens.svg)](https://crates.io/crates/narrative-lens)
[![npm](https://img.shields.io/npm/v/narrative-lens.svg)](https://www.npmjs.com/package/narrative-lens)
[![License](https://img.shields.io/badge/license-AGPL--3.0--only-blue)](https://github.com/writerslogic/narrative-lens/blob/main/LICENSE)

[Install](#install) • [Use](#use) • [Scope and limits](#scope-and-limits) • [Documentation](#documentation)

</div>

---

Narrative Lens helps writers and editorial tools reason across scenes: how a manuscript's structure develops, what characters know, whether continuity holds, and where prose patterns merit review. Findings point back to source text and preserve uncertainty; they are prompts for editorial judgment, not claims of objective literary quality.

The WritersLogic tools have distinct roles: **Narrative Graph extracts** entities and dialogue; **BluePencil measures** prose; **Narrative Lens interprets** structure and continuity using those signals. Extraction and measurement capabilities surfaced through dependencies are dependency provided capabilities, not models developed here.

## Install

```toml
[dependencies]
narrative-lens = "0.8.0"
```

```sh
npm install narrative-lens
```

Rust core and default Node package use deterministic local heuristics without model downloads, API keys, or network access. Optional `onnx` support requires caller supplied, compatible model and tokenizer files; see [Integration](docs/INTEGRATION.md#local-models). Minimum versions and target support are in [Integration](docs/INTEGRATION.md#requirements).

## Use

Rust manuscript analysis:

```rust
use narrative_lens::manuscript::{analyze_manuscript, Configuration, Manuscript, Scene};

fn main() -> narrative_lens::Result<()> {
    let manuscript = Manuscript {
        document_id: "story".into(),
        scenes: vec![Scene::new("opening", "The rain stopped.")],
        known_characters: vec![],
        configuration: Configuration::default(),
    };
    let report = analyze_manuscript(&manuscript)?;
    println!("{} findings", report.findings.len());
    Ok(())
}
```

Node asynchronous manuscript analysis:

```js
import { analyzeManuscriptAsync } from 'narrative-lens';
const report = await analyzeManuscriptAsync({
  documentId: 'story', scenes: [{ id: 'opening', text: 'The rain stopped.' }],
});
```

See [Rust and Node integration](docs/INTEGRATION.md) and runnable [Rust](examples/manuscript.rs) and [Node](examples/manuscript.mjs) examples.

## Scope and limits

The crate includes structure analysis, author supplied narrative ledgers, continuity reasoning, and a manuscript facade that connects supported analyzers with quoted evidence, coverage, and revision comparison. Some analyzers use heuristics; model based analysis is optional and bounded by the selected model's profile. Unavailable or uncertain states remain explicit. Evaluation uses synthetic author written cases and selected external references; it does not establish editorial accuracy on novels. See [Architecture](docs/ARCHITECTURE.md) and [Evaluation](docs/EVALUATION.md).

## Documentation

- [Architecture and capability ownership](docs/ARCHITECTURE.md)
- [Integration, requirements, models, and CLI](docs/INTEGRATION.md)
- [Evaluation methods and limitations](docs/EVALUATION.md)
- [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

[AGPL-3.0-only](LICENSE) · Separate commercial licenses are available by request at [licensing@writerslogic.com](mailto:licensing@writerslogic.com).
Copyright © 2026 WritersLogic, Inc.

## Contributing

[See the contribution guidelines.](CONTRIBUTING.md)

## Security

[Report vulnerabilities through the security policy.](SECURITY.md)

## License

[See the license for terms of use.](LICENSE)
