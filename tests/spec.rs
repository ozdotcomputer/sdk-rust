//! Each wire type is checked against its schema in openapi/v1.json. Rust has
//! no reflection, so each type is encoded twice: once with every optional
//! field set (it must carry exactly the schema's properties) and once with
//! every optional field empty (it must carry exactly the required ones). The
//! walk goes into nested objects and arrays, and string enums in the schema
//! must hold the values the types send. This covers the bodies that have no
//! fixture, such as DeviceConfig.

use std::collections::BTreeMap;

use oz_sdk::{
    AudioMeta, AudioUploaded, CaptureStart, CaptureWindow, DeviceConfig, GroupMember, GroupProfile,
    GroupVisitor, Heartbeat, HeartbeatAccepted, HeartbeatAudioRetention, HeartbeatRunning,
    HeartbeatWatchdog, LedMode, MixupPair, Outsider, Problem, ProblemCode, Transcriber,
    TranscriptTurn, TranscriptWord, Transcripts, TranscriptsAccepted, TurnKind,
};
use serde::Serialize;
use serde_json::{Map, Value};

fn load_spec() -> Value {
    serde_json::from_slice(&std::fs::read("openapi/v1.json").unwrap()).unwrap()
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Every optional field set: keys must equal the schema's properties.
    Full,
    /// Every optional field empty: keys must equal the schema's required.
    Minimal,
}

struct Walker<'a> {
    spec: &'a Value,
    errors: Vec<String>,
}

impl<'a> Walker<'a> {
    fn resolve(&self, mut sc: &'a Value) -> &'a Value {
        while let Some(r) = sc.get("$ref").and_then(Value::as_str) {
            let name = r.trim_start_matches("#/components/schemas/");
            sc = &self.spec["components"]["schemas"][name];
            assert!(!sc.is_null(), "unresolved {r}");
        }
        if let Some(inner) = sc.get("contentSchema") {
            return self.resolve(inner);
        }
        sc
    }

    /// The variants of a schema: its anyOf, or the schema itself.
    fn variants(&self, sc: &'a Value) -> Vec<&'a Value> {
        let sc = self.resolve(sc);
        match sc.get("anyOf").and_then(Value::as_array) {
            Some(vs) => vs.iter().flat_map(|v| self.variants(v)).collect(),
            None => vec![sc],
        }
    }

    fn type_matches(sc: &Value, v: &Value) -> bool {
        match sc.get("type").and_then(Value::as_str) {
            Some("object") => v.is_object(),
            Some("array") => v.is_array(),
            Some("string") => v.is_string(),
            Some("integer") => v.is_i64() || v.is_u64(),
            Some("number") => v.is_number(),
            Some("boolean") => v.is_boolean(),
            Some("null") => v.is_null(),
            // An untyped schema ({}) accepts anything.
            _ => true,
        }
    }

    fn check(&mut self, at: &str, v: &Value, sc: &'a Value, mode: Mode) {
        let variants = self.variants(sc);
        let candidates: Vec<&Value> = variants
            .iter()
            .copied()
            .filter(|s| Self::type_matches(s, v))
            .collect();
        // A union of objects (CaptureStart) is told apart by its kind enum.
        let pick = candidates
            .iter()
            .copied()
            .find(|s| {
                let kind = &s["properties"]["kind"]["enum"];
                kind.as_array().is_some_and(|e| e.contains(&v["kind"]))
            })
            .or_else(|| candidates.first().copied());
        let Some(sc) = pick else {
            self.errors
                .push(format!("{at}: {v} matches no schema type"));
            return;
        };
        if let Some(e) = sc.get("enum").and_then(Value::as_array)
            && !e.contains(v)
        {
            self.errors
                .push(format!("{at}: {v} is not in the schema enum {e:?}"));
        }
        match v {
            Value::Object(obj) => self.check_object(at, obj, sc, mode),
            Value::Array(items) => match sc.get("items") {
                Some(it) => {
                    for (i, item) in items.iter().enumerate() {
                        self.check(&format!("{at}[{i}]"), item, it, mode);
                    }
                }
                None => self.errors.push(format!("{at}: schema has no items")),
            },
            _ => {}
        }
    }

    fn check_object(&mut self, at: &str, obj: &Map<String, Value>, sc: &'a Value, mode: Mode) {
        let Some(props) = sc.get("properties").and_then(Value::as_object) else {
            // A map such as running.files: check its values only.
            if let Some(ap) = sc.get("additionalProperties").filter(|a| a.is_object()) {
                for (k, val) in obj {
                    self.check(&format!("{at}.{k}"), val, ap, mode);
                }
            } else {
                self.errors.push(format!("{at}: schema is not an object"));
            }
            return;
        };
        let required: Vec<&str> = sc
            .get("required")
            .and_then(Value::as_array)
            .map(|r| r.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        for (k, val) in obj {
            match props.get(k) {
                None => self
                    .errors
                    .push(format!("{at}: schema has no property {k:?}")),
                Some(ps) => {
                    if mode == Mode::Minimal && !required.contains(&k.as_str()) {
                        self.errors
                            .push(format!("{at}.{k}: optional but sent when empty"));
                    }
                    self.check(&format!("{at}.{k}"), val, ps, mode);
                }
            }
        }
        let expected: Vec<&str> = match mode {
            Mode::Full => props.keys().map(String::as_str).collect(),
            Mode::Minimal => required,
        };
        for k in expected {
            if !obj.contains_key(k) {
                let what = if mode == Mode::Full {
                    "the Rust type has no field for"
                } else {
                    "required but not sent:"
                };
                self.errors.push(format!("{at}: {what} {k:?}"));
            }
        }
    }
}

fn check_type<T: Serialize>(spec: &Value, schema: &str, full: &T, minimal: &T) -> Vec<String> {
    let sc = &spec["components"]["schemas"][schema];
    assert!(!sc.is_null(), "spec has no schema {schema}");
    let mut w = Walker {
        spec,
        errors: vec![],
    };
    w.check(schema, &serde_json::to_value(full).unwrap(), sc, Mode::Full);
    w.check(
        &format!("{schema}(minimal)"),
        &serde_json::to_value(minimal).unwrap(),
        sc,
        Mode::Minimal,
    );
    w.errors
}

fn s(v: &str) -> Option<String> {
    Some(v.to_owned())
}

fn full_turn() -> TranscriptTurn {
    TranscriptTurn {
        text: "Example line one.".into(),
        start_ms: 0,
        end_ms: 2900,
        confidence: Some(0.9),
        language: s("en"),
        words: Some(vec![TranscriptWord {
            text: "Example".into(),
            start_ms: 0,
            end_ms: 600,
            confidence: Some(0.95),
        }]),
        kind: Some(TurnKind::Speech),
        speaker_label: s("A"),
        speaker_name: s("Example"),
        speaker_confidence: Some(0.7),
    }
}

fn full_heartbeat() -> Heartbeat {
    let map = BTreeMap::from([("example.bin".to_owned(), "abc123".to_owned())]);
    Heartbeat {
        muted: Some(false),
        disk_used_pct: Some(41.5),
        disk_free_gb: Some(12.5),
        last_chunk_age_s: Some(30),
        mic_present: Some(true),
        clock_synced: Some(true),
        clock_offset_ms: Some(-4),
        clock_sync_age_s: Some(60),
        tz: s("America/Sao_Paulo"),
        running: Some(HeartbeatRunning {
            reported_at: s("2026-12-08T12:00:00.000Z"),
            files: Some(map.clone()),
            binaries: Some(map),
        }),
        watchdog: Some(HeartbeatWatchdog {
            stage: 1,
            updated_age_s: 5,
            reason: s("example"),
            last_action: s("example"),
            last_action_ok: Some(true),
            last_action_reason: s("example"),
            last_action_age_s: Some(10),
            last_reboot_age_s: Some(20),
            last_recovered_age_s: Some(30),
        }),
        audio_retention: Some(HeartbeatAudioRetention {
            keep_hours: 24,
            last_deleted_bytes: 1024,
            last_deleted_chunks: 2,
            unsent_chunks: 3,
            last_deleted_age_s: Some(40),
            oldest_unsent_age_s: Some(50),
        }),
    }
}

/// The nested objects of a heartbeat with only their required fields.
fn minimal_nested_heartbeat() -> Heartbeat {
    Heartbeat {
        running: Some(HeartbeatRunning::default()),
        watchdog: Some(HeartbeatWatchdog::default()),
        audio_retention: Some(HeartbeatAudioRetention::default()),
        ..Heartbeat::default()
    }
}

fn device_config(nullable: Option<String>) -> DeviceConfig {
    DeviceConfig {
        device_id: "device-1".into(),
        hostname: "example-host".into(),
        led_mode: LedMode::Doa,
        capture_window: CaptureWindow::SpeechCut,
        min_window_sec: 60,
        max_window_sec: 300,
        chunk_seconds: 90,
        version: "a1b2c3".into(),
        profile: GroupProfile {
            name: "Example".into(),
            time_zone: "America/Sao_Paulo".into(),
            members: vec![GroupMember {
                id: "m1".into(),
                name: "Example".into(),
                nickname: nullable.clone(),
                pronouns: nullable.clone(),
                role: "adult".into(),
            }],
            member_relations: vec!["example".into()],
            visitors: vec![GroupVisitor {
                id: "v1".into(),
                name: "Example".into(),
                relationship: nullable,
            }],
            outsiders: vec![Outsider {
                id: "o1".into(),
                name: "Example".into(),
                aliases: vec!["Ex".into()],
                ties: vec!["m1".into()],
            }],
            mixup_pairs: vec![MixupPair {
                a: "m1".into(),
                b: "m2".into(),
            }],
        },
    }
}

#[test]
fn types_match_spec() {
    let spec = load_spec();
    let instant = CaptureStart::instant("2026-12-08T09:15:00-03:00", Some("America/Sao_Paulo"));
    let local = CaptureStart::local("2026-12-08T09:15:00", "America/Sao_Paulo");
    let bare = CaptureStart::instant("2026-12-08T12:15:00Z", None);

    let mut errors = vec![];
    for cs in [&instant, &local] {
        let full = AudioMeta {
            content_sha256: "0".repeat(64),
            capture_start: cs.clone(),
            duration_ms: 1000,
            clock_synced: true,
            stream: s("focused_a"),
            device_ref: s("example-ref"),
        };
        let minimal = AudioMeta::new(bare.clone(), 1000, true);
        errors.extend(check_type(&spec, "AudioMeta", &full, &minimal));
        // The multipart meta part is read through its contentSchema.
        errors.extend(check_type(&spec, "AudioMetaEncoded", &full, &minimal));
    }
    let ack = AudioUploaded {
        chunk_id: "c1".into(),
        duplicate: false,
    };
    errors.extend(check_type(&spec, "AudioUploaded", &ack, &ack));

    let full_tx = Transcripts {
        capture_start: instant.clone(),
        duration_ms: 8400,
        clock_synced: true,
        stream: s("focused_a"),
        device_ref: s("example-ref"),
        turns: vec![full_turn()],
        transcriber: Some(Transcriber {
            provider: "example-stt".into(),
            model: s("example-model"),
        }),
    };
    let min_turn = TranscriptTurn::new("Example", 0, 1);
    let min_tx = Transcripts::new(bare.clone(), 1, false, vec![min_turn.clone()]);
    errors.extend(check_type(&spec, "TranscriptsPayload", &full_tx, &min_tx));
    // An optional nested object is absent in the minimal body, so each one
    // gets its own minimal pass.
    errors.extend(check_type(&spec, "TranscriptTurn", &full_turn(), &min_turn));
    errors.extend(check_type(
        &spec,
        "TranscriptWord",
        &full_turn().words.unwrap()[0],
        &TranscriptWord {
            text: "Example".into(),
            ..TranscriptWord::default()
        },
    ));
    errors.extend(check_type(
        &spec,
        "Transcriber",
        full_tx.transcriber.as_ref().unwrap(),
        &Transcriber {
            provider: "example-stt".into(),
            model: None,
        },
    ));
    let accepted = TranscriptsAccepted {
        chunk_id: "c1".into(),
        duplicate: false,
        appended: 1,
        discarded: false,
        turns_count: 1,
    };
    errors.extend(check_type(
        &spec,
        "TranscriptsAccepted",
        &accepted,
        &accepted,
    ));

    errors.extend(check_type(
        &spec,
        "HeartbeatPayload",
        &full_heartbeat(),
        &Heartbeat::default(),
    ));
    let nested = minimal_nested_heartbeat();
    let full = full_heartbeat();
    let hb = &spec["components"]["schemas"]["HeartbeatPayload"]["properties"];
    let mut w = Walker {
        spec: &spec,
        errors: vec![],
    };
    w.check(
        "running(minimal)",
        &serde_json::to_value(&nested.running).unwrap(),
        &hb["running"],
        Mode::Minimal,
    );
    w.check(
        "watchdog(minimal)",
        &serde_json::to_value(&nested.watchdog).unwrap(),
        &hb["watchdog"],
        Mode::Minimal,
    );
    w.check(
        "audio_retention(minimal)",
        &serde_json::to_value(&nested.audio_retention).unwrap(),
        &hb["audio_retention"],
        Mode::Minimal,
    );
    w.check(
        "running",
        &serde_json::to_value(&full.running).unwrap(),
        &hb["running"],
        Mode::Full,
    );
    errors.extend(w.errors);

    let hb_ack = HeartbeatAccepted {
        device_id: "device-1".into(),
        hostname: "example-host".into(),
        last_seen_at: "2026-12-08T12:00:00.000Z".into(),
    };
    errors.extend(check_type(&spec, "HeartbeatAccepted", &hb_ack, &hb_ack));
    errors.extend(check_type(
        &spec,
        "DeviceConfig",
        &device_config(s("example")),
        &device_config(None),
    ));

    assert!(
        errors.is_empty(),
        "types drifted from the spec:\n{}",
        errors.join("\n")
    );
}

/// Every value a spec enum allows decodes to a named variant, not `Other`.
#[test]
fn enums_cover_spec_values() {
    let spec = load_spec();
    let sc = &spec["components"]["schemas"];
    let values = |v: &Value| -> Vec<String> {
        v["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e.as_str().unwrap().to_owned())
            .collect()
    };
    for v in values(&sc["DeviceConfig"]["properties"]["led_mode"]) {
        assert!(
            !matches!(LedMode::from(v.as_str()), LedMode::Other(_)),
            "led_mode {v}"
        );
    }
    for v in values(&sc["DeviceConfig"]["properties"]["capture_window"]) {
        assert!(
            !matches!(CaptureWindow::from(v.as_str()), CaptureWindow::Other(_)),
            "capture_window {v}"
        );
    }
    for v in values(&sc["TranscriptTurn"]["properties"]["kind"]) {
        assert!(
            !matches!(TurnKind::from(v.as_str()), TurnKind::Other(_)),
            "kind {v}"
        );
    }
}

/// The client calls these routes, and the spec has no others.
#[test]
fn routes_match_spec() {
    let spec = load_spec();
    let ours = [
        ("post", "/v1/audio"),
        ("post", "/v1/transcripts"),
        ("put", "/v1/device/heartbeat"),
        ("get", "/v1/device/config"),
    ];
    let mut theirs = vec![];
    for (path, ops) in spec["paths"].as_object().unwrap() {
        for method in ops.as_object().unwrap().keys() {
            if ["get", "put", "post", "patch", "delete"].contains(&method.as_str()) {
                theirs.push((method.clone(), path.clone()));
            }
        }
    }
    let mut ours: Vec<(String, String)> = ours
        .iter()
        .map(|(m, p)| (m.to_string(), p.to_string()))
        .collect();
    ours.sort();
    theirs.sort();
    assert_eq!(ours, theirs, "routes drifted");
}

#[test]
fn every_route_is_bearer_auth() {
    let spec = load_spec();
    assert_eq!(
        spec["components"]["securitySchemes"]["bearer"]["scheme"],
        "Bearer"
    );
    for (path, ops) in spec["paths"].as_object().unwrap() {
        for (method, op) in ops.as_object().unwrap() {
            let sec = op.get("security").or(spec.get("security"));
            let has_bearer = sec
                .and_then(Value::as_array)
                .is_some_and(|s| s.iter().any(|r| r.get("bearer").is_some()));
            assert!(has_bearer, "{method} {path} is not bearer auth");
        }
    }
}

#[test]
fn problem_codes_match_spec() {
    let spec = load_spec();
    let mut ours: Vec<&str> = ProblemCode::ALL.iter().map(ProblemCode::as_str).collect();
    let mut theirs = vec![];
    // Every field Problem has, decoded and encoded again so a field the type
    // drops is missing below.
    let all: Problem = serde_json::from_value(serde_json::json!({
        "type": "https://oz.computer/problems/internal",
        "code": "internal",
        "status": 500,
        "title": "t",
        "detail": "d",
        "instance": "i",
        "minimum_version": "0.1.0",
        "retry_after": 5,
        "errors": [{"path": ["turns", 0, "text"]}],
    }))
    .unwrap();
    let problem_fields = serde_json::to_value(&all).unwrap();
    let mut w = Walker {
        spec: &spec,
        errors: vec![],
    };
    for (name, sc) in spec["components"]["schemas"].as_object().unwrap() {
        if !name.ends_with("ProblemEncoded") {
            continue;
        }
        let code = sc["properties"]["code"]["enum"].as_array().unwrap();
        assert_eq!(code.len(), 1, "{name}: want one code enum value");
        theirs.push(code[0].as_str().unwrap());
        for (prop, ps) in sc["properties"].as_object().unwrap() {
            match problem_fields.get(prop) {
                None => w
                    .errors
                    .push(format!("{name}: Problem has no field for {prop:?}")),
                // code, type, status and title are single-value enums per
                // schema; the sample only proves the shape.
                Some(v) if ps.get("enum").is_some() => {
                    if !Walker::type_matches(ps, v) {
                        w.errors.push(format!("{name}.{prop}: wrong type"));
                    }
                }
                Some(v) => w.check(&format!("{name}.{prop}"), v, ps, Mode::Full),
            }
        }
    }
    assert!(w.errors.is_empty(), "{}", w.errors.join("\n"));
    ours.sort();
    theirs.sort();
    assert_eq!(ours, theirs, "problem codes drifted");
}

/// Every route can answer every problem status, 426 included.
#[test]
fn every_route_lists_upgrade_required() {
    let spec = load_spec();
    for (path, ops) in spec["paths"].as_object().unwrap() {
        for (method, op) in ops.as_object().unwrap() {
            assert!(
                op["responses"].get("426").is_some(),
                "{method} {path} has no 426"
            );
        }
    }
}
