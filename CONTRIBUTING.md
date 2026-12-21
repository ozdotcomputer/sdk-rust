# Contributing

Thanks for helping. PRs are welcome.

## Contract changes start with an issue

This crate is a client for the public `/v1` wire. The wire itself is defined
in [sdk-effect](https://github.com/ozdotcomputer/sdk-effect). A change to an
endpoint, schema, error or header starts there, as an issue, before any code
here changes. PRs that change the wire shape in this repo without an agreed
contract change are closed with a pointer back to sdk-effect.

Inside `v1` only additive changes are accepted: new endpoints, optional fields
and new enum values.

Docs fixes, tests, tooling and client ergonomics (options, errors, retries) do
not need a contract issue.

## Spec and fixtures

`openapi/` and `testdata/contract/` are copied from the release this client
targets. Do not edit them by hand. `testdata/contract/SOURCE` names where they
came from. The tests check the Rust types against both.

## Sign your commits (DCO)

Every commit needs a `Signed-off-by` line certifying the
[Developer Certificate of Origin](https://developercertificate.org/):

```sh
git commit -s
```

The DCO check blocks merges without it. There is no CLA.

## Local checks

Stable Rust:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo publish --dry-run
```

CI runs the same four commands as the `check` job.

## Questions

Ask in the Discord for preview builders: https://discord.gg/BMjMadg2V2. GitHub issues are
for bugs and feature requests.

## Conduct

This project follows the [Contributor Covenant](CODE_OF_CONDUCT.md).
