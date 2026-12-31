# Contributing

Thanks for helping improve RYNT. Keep changes small, include a reproducible
example, and document any differences in the execution or revision
contracts. A behavior change should include a regression test in
`core/tests/` or the nearest existing unit tests.

Run both profiles before opening a pull request:

```sh
cargo test --manifest-path core/Cargo.toml --locked --offline
cargo test --manifest-path core/Cargo.toml --locked --offline --all-features
```

Use a synthetic project or a minimal definition when reporting a problem.
Do not include credentials, private project data, or unrelated archives.
Keep the public ABI, serialized state, diagnostics and deterministic
behavior compatible unless the scope of the change explicitly warrants
a version transition.

Contributions to the first-party code are under the MIT License.
