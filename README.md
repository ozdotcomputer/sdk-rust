# sdk-rust

Rust client for the Oz `/v1` device wire: audio upload, transcript upload,
heartbeat and device config. One `Client` talks to one runtime as one device,
authenticated with the device token the runtime issued for it.

The crate is `oz-sdk` (imported as `oz_sdk`). It targets the
[sdk-effect v1.0.0](https://github.com/ozdotcomputer/sdk-effect/releases/tag/v1.0.0)
contract; `openapi/v1.json` and `testdata/contract/` are copied from that
release, and the tests check the Rust types against both.

## Install

Not on crates.io yet. Until the first release, depend on the repo:

```toml
[dependencies]
oz-sdk = { git = "https://github.com/ozdotcomputer/sdk-rust" }
```

The client is async on `reqwest` with rustls (no OpenSSL). Call it from a
Tokio runtime.

## Example

```rust,no_run
use std::time::{Duration, SystemTime};

use oz_sdk::{
    Audio, AudioMeta, CaptureStart, Client, Error, Heartbeat, ProblemCode, TranscriptTurn,
    Transcripts,
};

async fn run(opus: Vec<u8>) -> Result<(), Error> {
    let client = Client::new("https://runtime.example.test", "device-token")?;

    // Settings and the group roster for this device.
    let config = client.device_config().await?;
    println!("chunks of {} s", config.chunk_seconds);

    // Upload a recorded chunk. The runtime transcribes it.
    let start = SystemTime::now() - Duration::from_secs(90);
    let meta = AudioMeta::new(CaptureStart::instant_at(start, None), 90_000, true);
    let ack = client.upload_audio(Audio::opus(opus), meta).await?;
    println!("stored as {}", ack.chunk_id);

    // Or send turns the device transcribed itself.
    let body = Transcripts::new(
        CaptureStart::instant("2026-12-08T09:15:00-03:00", Some("America/Sao_Paulo")),
        8400,
        true,
        vec![TranscriptTurn::new("Example line one.", 0, 2900)],
    );
    match client.send_transcripts(&body).await {
        Ok(res) => println!("{} new turns, duplicate {}", res.appended, res.duplicate),
        // Same capture start and stream as an earlier chunk, different body.
        // The runtime keeps the earlier one.
        Err(e) if e.code() == Some(&ProblemCode::Conflict) => eprintln!("{e}"),
        // This client version is too old for the runtime.
        Err(e) if e.api().is_some_and(|a| a.is_upgrade_required()) => return Err(e),
        // Network failure or 5xx: safe to retry the same body.
        Err(e) => return Err(e),
    }

    client
        .send_heartbeat(&Heartbeat {
            muted: Some(false),
            ..Heartbeat::default()
        })
        .await?;
    Ok(())
}
```

Errors are `oz_sdk::Error`. A non-2xx answer is `Error::Api`, which carries
the status and the problem `code` from the RFC 9457 body. Branch on the code,
never on the title or detail. `Display` names the route, status and code and
never quotes the response body, so errors are safe to log.

## Not covered yet

Sessions, member pairing and `/v1/audio/stream` are not in the published
contract yet. They land here after they ship in an sdk-effect release.

## What we collect

- What this code sends: only what you pass it, to the runtime URL you give it,
  plus a `User-Agent` of `sdk-rust/<version>`. No device, OS or host details go
  in that header.
- What it never sends: no telemetry, no analytics, nothing to third parties,
  nothing to Oz except through the runtime you point it at.

Full text: <https://oz.computer/what-we-collect>.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md). Contract changes start with an issue
in sdk-effect. Commits need a DCO sign-off. Security reports go through
[SECURITY.md](SECURITY.md), not public issues.

## License

Apache 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
