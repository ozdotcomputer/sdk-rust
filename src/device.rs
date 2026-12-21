use std::collections::BTreeMap;

use reqwest::Method;
use serde::{Deserialize, Serialize};

use crate::client::Client;
use crate::error::Error;

/// The body of `PUT /v1/device/heartbeat`. Every field is optional: leave one
/// `None` and the runtime keeps its prior value.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Heartbeat {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_used_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_free_gb: Option<f64>,
    /// Whole seconds since capture last stored a chunk. An age, not a
    /// timestamp, because a device clock can be wrong before it syncs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_chunk_age_s: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mic_present: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock_synced: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock_offset_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock_sync_age_s: Option<i64>,
    /// The device's IANA zone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tz: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<HeartbeatRunning>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watchdog: Option<HeartbeatWatchdog>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_retention: Option<HeartbeatAudioRetention>,
}

/// A snapshot of what the device runs, by file and binary hash. Values are at
/// most 128 characters.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatRunning {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binaries: Option<BTreeMap<String, String>>,
}

/// A device watchdog's last state and recovery action.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatWatchdog {
    pub stage: i64,
    pub updated_age_s: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_action: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_action_ok: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_action_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_action_age_s: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reboot_age_s: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_recovered_age_s: Option<i64>,
}

/// The device's last local audio prune and its unsent queue.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatAudioRetention {
    pub keep_hours: i64,
    pub last_deleted_bytes: i64,
    pub last_deleted_chunks: i64,
    pub unsent_chunks: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_deleted_age_s: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oldest_unsent_age_s: Option<i64>,
}

/// The runtime's heartbeat ack.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatAccepted {
    pub device_id: String,
    pub hostname: String,
    pub last_seen_at: String,
}

wire_enum! {
    /// How the mic ring shows activity.
    pub enum LedMode {
        Doa = "doa",
        Off = "off",
        Beams = "beams",
    }
}

wire_enum! {
    /// How capture cuts chunks.
    pub enum CaptureWindow {
        Fixed = "fixed",
        SpeechCut = "speech_cut",
    }
}

/// This device's settings and the group profile, from
/// `GET /v1/device/config`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceConfig {
    pub device_id: String,
    pub hostname: String,
    pub led_mode: LedMode,
    pub capture_window: CaptureWindow,
    pub min_window_sec: i64,
    pub max_window_sec: i64,
    pub chunk_seconds: i64,
    /// Changes whenever any setting changes.
    pub version: String,
    pub profile: GroupProfile,
}

/// The group roster a device can use when it transcribes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupProfile {
    pub name: String,
    pub time_zone: String,
    pub members: Vec<GroupMember>,
    pub member_relations: Vec<String>,
    pub visitors: Vec<GroupVisitor>,
    pub outsiders: Vec<Outsider>,
    /// Pairs of member ids whose voices get confused.
    pub mixup_pairs: Vec<MixupPair>,
}

/// One person in the group. `None` means not set; it is sent as `null`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupMember {
    pub id: String,
    pub name: String,
    pub nickname: Option<String>,
    pub pronouns: Option<String>,
    pub role: String,
}

/// A regular visitor.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupVisitor {
    pub id: String,
    pub name: String,
    pub relationship: Option<String>,
}

/// A person the group names in conversation. Never a speaker.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outsider {
    pub id: String,
    pub name: String,
    pub aliases: Vec<String>,
    pub ties: Vec<String>,
}

/// Two member ids, `a` and `b`, whose voices get confused.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MixupPair {
    pub a: String,
    pub b: String,
}

impl Client {
    /// Sends `PUT /v1/device/heartbeat`.
    pub async fn send_heartbeat(&self, heartbeat: &Heartbeat) -> Result<HeartbeatAccepted, Error> {
        self.json(Method::PUT, "/v1/device/heartbeat", Some(heartbeat))
            .await
    }

    /// Fetches `GET /v1/device/config`.
    pub async fn device_config(&self) -> Result<DeviceConfig, Error> {
        self.json::<(), _>(Method::GET, "/v1/device/config", None)
            .await
    }
}
