# sdk-rust

Rust client for the Oz `/v1` device wire. The client lands in the first PR.

## What we collect

- What this code sends: only what you pass it, to the runtime URL you give it,
  plus a `User-Agent` of `sdk-rust/<version>`. No device, OS or host details go
  in that header.
- What it never sends: no telemetry, no analytics, nothing to third parties,
  nothing to Oz except through the runtime you point it at.

Full text: <https://oz.computer/what-we-collect>.

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md). Contract changes start with an issue
in sdk-effect. Commits need a DCO sign-off. Security reports go through
[SECURITY.md](SECURITY.md), not public issues.

## License

Apache 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
