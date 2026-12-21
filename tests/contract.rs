//! The fixtures are runtime bodies encoded through the HttpApi contract (see
//! testdata/contract/SOURCE). Each one decodes into this crate's types and
//! re-encodes to the same JSON, so a field the types drop or rename fails the
//! round trip. Every fixture must be listed, so a new one cannot be skipped by
//! accident.

use std::fs;
use std::path::Path;

use oz_sdk::{
    ApiError, AudioMeta, AudioUploaded, Problem, ProblemCode, Transcripts, TranscriptsAccepted,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

const FIXTURES: [&str; 6] = [
    "audio-meta",
    "audio-uploaded",
    "transcripts-request",
    "transcripts-accepted",
    "transcripts-duplicate",
    "transcripts-conflict",
];

fn read_fixture(name: &str) -> Vec<u8> {
    fs::read(Path::new("testdata/contract").join(format!("{name}.json"))).unwrap()
}

fn round_trip<T: DeserializeOwned + Serialize>(name: &str) {
    let raw = read_fixture(name);
    let decoded: T = serde_json::from_slice(&raw)
        .unwrap_or_else(|e| panic!("{name}: decode into {}: {e}", std::any::type_name::<T>()));
    let want: Value = serde_json::from_slice(&raw).unwrap();
    let got = serde_json::to_value(&decoded).unwrap();
    assert_eq!(got, want, "{name}: round trip drifted");
}

fn check(name: &str) {
    match name {
        "audio-meta" => round_trip::<AudioMeta>(name),
        "audio-uploaded" => round_trip::<AudioUploaded>(name),
        "transcripts-request" => round_trip::<Transcripts>(name),
        "transcripts-accepted" | "transcripts-duplicate" => round_trip::<TranscriptsAccepted>(name),
        "transcripts-conflict" => round_trip::<Problem>(name),
        other => panic!("fixture {other} has no type"),
    }
}

#[test]
fn every_fixture_is_listed() {
    let mut found = 0;
    for entry in fs::read_dir("testdata/contract").unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "json") {
            found += 1;
            let name = path.file_stem().unwrap().to_str().unwrap();
            assert!(
                FIXTURES.contains(&name),
                "fixture {name} is not in FIXTURES"
            );
        }
    }
    assert_eq!(found, FIXTURES.len(), "a listed fixture is missing on disk");
}

#[test]
fn fixtures_decode_and_round_trip() {
    for name in FIXTURES {
        check(name);
    }
}

#[test]
fn duplicate_fixture_says_duplicate() {
    let v: TranscriptsAccepted =
        serde_json::from_slice(&read_fixture("transcripts-duplicate")).unwrap();
    assert!(v.duplicate);
    assert_eq!(v.appended, 0);
}

#[test]
fn conflict_fixture_is_an_error() {
    let raw = read_fixture("transcripts-conflict");
    let p: Problem = serde_json::from_slice(&raw).unwrap();
    assert_eq!(p.code, Some(ProblemCode::Conflict));
    assert_eq!(
        p.type_.as_deref(),
        Some("https://oz.computer/problems/conflict")
    );
    let detail = p.detail.clone().unwrap();
    let err = ApiError::from_problem("POST", "/v1/transcripts", 409, p);
    let shown = err.to_string();
    assert_eq!(shown, "oz: POST /v1/transcripts: HTTP 409 conflict");
    assert!(!shown.contains(&detail));
}
