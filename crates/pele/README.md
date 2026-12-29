# nsh-pele-core

Render Mermaid diagrams as SVG in Rust without a browser or Native Shell. This crate ports [Pele](https://github.com/obsidianmd/pele) 1.13.0. For a Native Shell canvas component, use `nsh-pele`.

```rust
use nsh_pele_core::{RenderOptions, render};

let source = "flowchart LR\n  A[Draft] --> B[Publish]";
let diagram = render(source, &RenderOptions::default()).expect("valid flowchart");
assert!(diagram.svg.contains("<svg"));
```

The default build supports every diagram type. To build only the types you need, select their Cargo features:

```toml
[dependencies]
nsh-pele-core = { version = "1.13.0", features = ["flowchart", "sequence"] }
```

Pass the Mermaid source to `supports` to check whether your build includes its diagram type. On failure, `render` returns a `PeleError` with the message and source location when available.

## License

The `LICENSE` file includes the MIT notice for Pele, copyright kepano, and the ISC notice for the Lucide icon.
