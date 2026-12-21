//! The client against a local mock server: what goes on the wire, and how
//! responses map to results and errors.

use std::collections::HashMap;

use oz_sdk::{
    Audio, AudioMeta, Client, Error, Heartbeat, LedMode, ProblemCode, Transcripts, USER_AGENT,
    VERSION,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const TEST_TOKEN: &str = "THISISAVERYLONGANDVERYOBVIOUSTESTTOKEN";

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("testdata/contract/{name}.json")).unwrap()
}

async fn serve(
    http_method: &str,
    route: &str,
    status: u16,
    content_type: &str,
    body: Vec<u8>,
) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method(http_method))
        .and(path(route))
        .respond_with(
            ResponseTemplate::new(status)
                .insert_header("content-type", content_type)
                .set_body_bytes(body),
        )
        .expect(1)
        .mount(&server)
        .await;
    server
}

fn client(server: &MockServer) -> Client {
    Client::new(&server.uri(), TEST_TOKEN).unwrap()
}

async fn only_request(server: &MockServer) -> Request {
    let mut reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 1, "want one request");
    reqs.remove(0)
}

fn header<'a>(req: &'a Request, name: &str) -> Option<&'a str> {
    req.headers.get(name).map(|v| v.to_str().unwrap())
}

/// Only auth, the User-Agent and content negotiation go on the wire. No
/// runtime id, hostname or other device detail rides in headers on /v1.
fn assert_headers(req: &Request) {
    assert_eq!(
        header(req, "authorization"),
        Some(&*format!("Bearer {TEST_TOKEN}"))
    );
    assert_eq!(header(req, "user-agent"), Some(USER_AGENT));
    for k in [
        "x-runtime-id",
        "x-device-hostname",
        "x-device-secret",
        "idempotency-key",
    ] {
        assert!(header(req, k).is_none(), "unexpected header {k}");
    }
}

struct FormPart {
    content_type: Option<String>,
    filename: Option<String>,
    body: Vec<u8>,
}

/// A small multipart/form-data reader, enough for the two parts we send.
fn parse_multipart(req: &Request) -> HashMap<String, FormPart> {
    let ct = header(req, "content-type").unwrap();
    let boundary = ct
        .strip_prefix("multipart/form-data; boundary=")
        .unwrap_or_else(|| panic!("content-type {ct}"));
    let delim = format!("--{boundary}");
    let body = &req.body;
    let mut parts = HashMap::new();
    let mut starts = vec![];
    let mut i = 0;
    while let Some(pos) = find(&body[i..], delim.as_bytes()) {
        starts.push(i + pos);
        i += pos + delim.len();
    }
    for w in starts.windows(2) {
        let chunk = &body[w[0] + delim.len() + 2..w[1] - 2];
        let split = find(chunk, b"\r\n\r\n").unwrap();
        let head = std::str::from_utf8(&chunk[..split]).unwrap();
        let mut name = None;
        let mut filename = None;
        let mut content_type = None;
        for line in head.split("\r\n") {
            let lower = line.to_ascii_lowercase();
            if lower.starts_with("content-disposition:") {
                name = attr(line, "name");
                filename = attr(line, "filename");
            } else if let Some(v) = lower.strip_prefix("content-type:") {
                content_type = Some(v.trim().to_owned());
            }
        }
        parts.insert(
            name.unwrap(),
            FormPart {
                content_type,
                filename,
                body: chunk[split + 4..].to_vec(),
            },
        );
    }
    parts
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn attr(line: &str, key: &str) -> Option<String> {
    line.split(';').find_map(|p| {
        p.trim()
            .strip_prefix(&format!("{key}=\""))
            .map(|v| v.trim_end_matches('"').to_owned())
    })
}

#[test]
fn user_agent_is_content_free() {
    assert_eq!(USER_AGENT, format!("sdk-rust/{VERSION}"));
    let v: Vec<&str> = VERSION.split('.').collect();
    assert!(
        v.len() == 3 && v.iter().all(|p| p.parse::<u32>().is_ok()),
        "{VERSION}"
    );
}

#[test]
fn new_refuses_plain_http_and_blank_tokens() {
    assert!(matches!(
        Client::new("http://runtime.example.test", TEST_TOKEN),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        Client::new("https://runtime.example.test", "  "),
        Err(Error::Invalid(_))
    ));
    let c = Client::new("https://runtime.example.test/", TEST_TOKEN).unwrap();
    assert_eq!(c.base_url(), "https://runtime.example.test");
    assert!(
        !format!("{c:?}").contains(TEST_TOKEN),
        "Debug shows the token"
    );
}

#[tokio::test]
async fn upload_audio_sends_audio_and_meta() {
    let server = serve(
        "POST",
        "/v1/audio",
        200,
        "application/json",
        fixture("audio-uploaded"),
    )
    .await;
    let meta: AudioMeta = serde_json::from_slice(&fixture("audio-meta")).unwrap();
    let data = b"THISISAVERYLONGANDVERYOBVIOUSTESTAUDIOBODY".to_vec();
    let ack = client(&server)
        .upload_audio(
            Audio {
                filename: Some("chunk.opus".into()),
                ..Audio::opus(data.clone())
            },
            meta.clone(),
        )
        .await
        .unwrap();
    assert_eq!(ack.chunk_id, "00000000-0000-7000-8000-0000000000c0");
    assert!(!ack.duplicate);

    let req = only_request(&server).await;
    assert_headers(&req);
    let form = parse_multipart(&req);
    assert_eq!(form.len(), 2, "want exactly audio and meta parts");
    let audio = &form["audio"];
    assert_eq!(audio.body, data);
    assert_eq!(audio.content_type.as_deref(), Some("audio/opus"));
    assert_eq!(audio.filename.as_deref(), Some("chunk.opus"));
    let meta_part = &form["meta"];
    assert_eq!(meta_part.content_type.as_deref(), Some("application/json"));
    assert_eq!(meta_part.filename, None, "meta must be a field, not a file");
    let sent: AudioMeta = serde_json::from_slice(&meta_part.body).unwrap();
    let want = AudioMeta {
        content_sha256: Sha256::digest(&data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
        ..meta
    };
    assert_eq!(sent, want);
}

#[tokio::test]
async fn upload_audio_refuses_empty() {
    let c = Client::new("http://127.0.0.1:1", TEST_TOKEN).unwrap();
    let meta: AudioMeta = serde_json::from_slice(&fixture("audio-meta")).unwrap();
    assert!(matches!(
        c.upload_audio(Audio::opus(vec![]), meta).await,
        Err(Error::Invalid(_))
    ));
}

#[tokio::test]
async fn send_transcripts_sends_the_contract_body() {
    let server = serve(
        "POST",
        "/v1/transcripts",
        200,
        "application/json",
        fixture("transcripts-accepted"),
    )
    .await;
    let want = fixture("transcripts-request");
    let body: Transcripts = serde_json::from_slice(&want).unwrap();
    let res = client(&server).send_transcripts(&body).await.unwrap();
    assert_eq!(
        (res.appended, res.turns_count, res.duplicate),
        (2, 2, false)
    );

    let req = only_request(&server).await;
    assert_headers(&req);
    assert_eq!(header(&req, "content-type"), Some("application/json"));
    let sent: Value = serde_json::from_slice(&req.body).unwrap();
    assert_eq!(sent, serde_json::from_slice::<Value>(&want).unwrap());
}

#[tokio::test]
async fn send_transcripts_maps_conflict() {
    let server = serve(
        "POST",
        "/v1/transcripts",
        409,
        "application/problem+json",
        fixture("transcripts-conflict"),
    )
    .await;
    let body: Transcripts = serde_json::from_slice(&fixture("transcripts-request")).unwrap();
    let err = client(&server).send_transcripts(&body).await.unwrap_err();
    let api = err.api().expect("an API error");
    assert_eq!(api.status, 409);
    assert_eq!(api.code, Some(ProblemCode::Conflict));
    assert_eq!(
        err.to_string(),
        "oz: POST /v1/transcripts: HTTP 409 conflict"
    );
}

#[test]
fn transcripts_validate() {
    let ok: Transcripts = serde_json::from_slice(&fixture("transcripts-request")).unwrap();
    ok.validate().unwrap();
    type Mutate = fn(&mut Transcripts);
    let cases: Vec<(&str, Mutate)> = vec![
        ("no turns", |b| b.turns.clear()),
        ("too many turns", |b| {
            b.turns = vec![b.turns[0].clone(); oz_sdk::MAX_TURNS + 1]
        }),
        ("zero duration", |b| b.duration_ms = 0),
        ("blank at", |b| {
            b.capture_start = oz_sdk::CaptureStart::instant(" ", None)
        }),
        ("local no zone", |b| {
            b.capture_start = oz_sdk::CaptureStart::local("2026-12-08T09:15:00", "")
        }),
        ("blank text", |b| b.turns[0].text = "  ".into()),
        ("end before start", |b| {
            b.turns[0].start_ms = 10;
            b.turns[0].end_ms = 5;
        }),
    ];
    for (name, mutate) in cases {
        let mut b = ok.clone();
        mutate(&mut b);
        assert!(b.validate().is_err(), "{name}: accepted");
    }
}

#[tokio::test]
async fn send_heartbeat_sends_only_set_fields() {
    let server = serve(
        "PUT",
        "/v1/device/heartbeat",
        200,
        "application/json",
        br#"{"device_id":"device-1","hostname":"example-host","last_seen_at":"2026-11-30T12:00:00.000Z","new_field":1}"#.to_vec(),
    )
    .await;
    let res = client(&server)
        .send_heartbeat(&Heartbeat {
            muted: Some(false),
            disk_used_pct: Some(41.0),
            ..Heartbeat::default()
        })
        .await
        .unwrap();
    assert_eq!(res.device_id, "device-1");
    let req = only_request(&server).await;
    assert_headers(&req);
    let sent: Value = serde_json::from_slice(&req.body).unwrap();
    assert_eq!(
        sent,
        serde_json::json!({"muted": false, "disk_used_pct": 41.0})
    );
}

#[tokio::test]
async fn device_config_decodes() {
    let body = br#"{"device_id":"device-1","hostname":"example-host","led_mode":"doa","capture_window":"speech_cut",
	"min_window_sec":60,"max_window_sec":300,"chunk_seconds":90,"version":"a1b2c3",
	"profile":{"name":"Example","time_zone":"America/Sao_Paulo",
	"members":[{"id":"m1","name":"Example","nickname":null,"pronouns":"they/them","role":"adult"}],
	"member_relations":[],"visitors":[],"outsiders":[],"mixup_pairs":[{"a":"m1","b":"m2"}]}}"#;
    let server = serve(
        "GET",
        "/v1/device/config",
        200,
        "application/json",
        body.to_vec(),
    )
    .await;
    let cfg = client(&server).device_config().await.unwrap();
    assert_eq!(cfg.led_mode, LedMode::Doa);
    assert_eq!(cfg.chunk_seconds, 90);
    let m = &cfg.profile.members[0];
    assert_eq!(m.nickname, None);
    assert_eq!(m.pronouns.as_deref(), Some("they/them"));

    let req = only_request(&server).await;
    assert_headers(&req);
    assert!(req.body.is_empty());
}

#[tokio::test]
async fn unknown_enum_values_are_kept() {
    let body = br#"{"device_id":"d","hostname":"h","led_mode":"pulse","capture_window":"fixed",
	"min_window_sec":1,"max_window_sec":2,"chunk_seconds":3,"version":"v",
	"profile":{"name":"n","time_zone":"UTC","members":[],"member_relations":[],"visitors":[],"outsiders":[],"mixup_pairs":[]}}"#;
    let server = serve(
        "GET",
        "/v1/device/config",
        200,
        "application/json",
        body.to_vec(),
    )
    .await;
    let cfg = client(&server).device_config().await.unwrap();
    assert_eq!(cfg.led_mode, LedMode::Other("pulse".into()));
    assert_eq!(serde_json::to_value(&cfg.led_mode).unwrap(), "pulse");
}

#[tokio::test]
async fn upgrade_required_is_typed() {
    let body = br#"{"type":"https://oz.computer/problems/upgrade_required","code":"upgrade_required","status":426,"title":"This client version is no longer accepted.","minimum_version":"9.9.9"}"#;
    let server = serve(
        "PUT",
        "/v1/device/heartbeat",
        426,
        "application/problem+json",
        body.to_vec(),
    )
    .await;
    let err = client(&server)
        .send_heartbeat(&Heartbeat::default())
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(&ProblemCode::UpgradeRequired));
    let api = err.api().unwrap();
    assert!(api.is_upgrade_required());
    assert_eq!(api.minimum_version.as_deref(), Some("9.9.9"));
    assert_eq!(
        err.to_string(),
        "oz: PUT /v1/device/heartbeat: HTTP 426 upgrade_required"
    );
}

#[tokio::test]
async fn every_problem_code_maps() {
    for (status, code) in [
        (400, ProblemCode::InvalidRequest),
        (401, ProblemCode::Unauthorized),
        (403, ProblemCode::Forbidden),
        (404, ProblemCode::NotFound),
        (409, ProblemCode::Conflict),
        (413, ProblemCode::PayloadTooLarge),
        (415, ProblemCode::UnsupportedMediaType),
        (426, ProblemCode::UpgradeRequired),
        (429, ProblemCode::RateLimited),
        (500, ProblemCode::Internal),
        (502, ProblemCode::BadGateway),
        (503, ProblemCode::Unavailable),
    ] {
        let body = serde_json::json!({
            "type": format!("https://oz.computer/problems/{code}"),
            "code": code.as_str(),
            "status": status,
            "detail": "THISISAVERYLONGANDVERYOBVIOUSTESTDETAIL",
        });
        let server = serve(
            "GET",
            "/v1/device/config",
            status,
            "application/problem+json",
            body.to_string().into_bytes(),
        )
        .await;
        let err = client(&server).device_config().await.unwrap_err();
        let api = err.api().unwrap_or_else(|| panic!("{status}: {err:?}"));
        assert_eq!((api.status, api.code.as_ref()), (status, Some(&code)));
        assert_eq!(
            api.detail.as_deref(),
            Some("THISISAVERYLONGANDVERYOBVIOUSTESTDETAIL")
        );
        assert!(
            !err.to_string().contains("OBVIOUS"),
            "Display quotes the detail"
        );
    }
}

/// A non-problem error body is never quoted: runtime bodies can carry group
/// content, and errors end up in logs.
#[tokio::test]
async fn error_never_quotes_body() {
    let server = serve(
        "GET",
        "/v1/device/config",
        502,
        "text/html",
        b"<html>THISISAVERYLONGANDVERYOBVIOUSTESTVALUE</html>".to_vec(),
    )
    .await;
    let err = client(&server).device_config().await.unwrap_err();
    assert_eq!(err.code(), None);
    assert_eq!(err.to_string(), "oz: GET /v1/device/config: HTTP 502");
}

#[tokio::test]
async fn bad_success_body_is_a_decode_error() {
    let server = serve(
        "GET",
        "/v1/device/config",
        200,
        "application/json",
        b"{}".to_vec(),
    )
    .await;
    let err = client(&server).device_config().await.unwrap_err();
    assert!(matches!(err, Error::Decode { .. }), "{err:?}");
}
