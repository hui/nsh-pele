# Check a crates.io release

Run `sh scripts/check-release.sh` from the repository root with Native Shell 0.11.1 and a Rust toolchain that supports `cargo publish --workspace`. The check needs registry access. It never uploads a crate.

1. Set the version of each changed package in its `Cargo.toml`. If the renderer changes, update the exact `nsh-pele-core` version in the wrapper and bump `nsh-pele` too. The same goes for `nsh-pele-text` and `nsh-pele-core`.
2. Run `cargo check --workspace` to refresh `Cargo.lock`. Run `nsh compat record` to refresh the native API record. If the wrapper version changed, run `nsh update nsh-pele` in `example/` and check `nsh.lock`.
3. Run `sh scripts/check-release.sh`. Cargo stages the crates locally, so each can resolve the others before they are on crates.io. Expect an aborted upload for each crate in the dry run.
4. Review `cargo package --workspace --allow-dirty --list` and the Git diff. Check that the wrapper includes `nsh.json`, `nsh-api/`, and the TSX files. Check that the renderer includes its text tables and license notices, and that the macros include their license. Commit the versions, lockfiles, and API record together before release.

Publication makes the packaged source public. Get approval before uploading. `cargo publish --workspace --locked` uploads `nsh-pele-text`, `nsh-pele-core` and `nsh-pele` in that order and waits for each to be indexed. For a wrapper-only release, run `cargo publish -p nsh-pele --locked`.

After release, run `nsh add nsh-pele@0.2.0` in a clean app, substituting the released version. Check that `nsh.lock` records a crates.io checksum and that a `Mermaid` component renders a flowchart before removing a consumer's local copy.
