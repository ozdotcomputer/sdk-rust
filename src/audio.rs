use std::fmt::Write as _;
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::Method;
use reqwest::multipart::{Form, Part};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::client::Client;
use crate::error::Error;

/// When recording began. The runtime places every turn at this instant plus
/// its offset, so it never guesses timing from receipt time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CaptureStart {
    /// `at` is RFC 3339 with an offset or `Z`.
    Instant {
        at: String,
        /// An IANA zone such as `"America/Sao_Paulo"`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        time_zone: Option<String>,
    },
    /// `at` is a bare wall time read in `time_zone`.
    Local { at: String, time_zone: String },
}

impl CaptureStart {
    /// An instant start. `at` is RFC 3339 with an offset or `Z`.
    pub fn instant(at: impl Into<String>, time_zone: Option<&str>) -> Self {
        CaptureStart::Instant {
            at: at.into(),
            time_zone: time_zone.map(str::to_owned),
        }
    }

    /// An instant start at `t`, written in UTC with millisecond precision.
    pub fn instant_at(t: SystemTime, time_zone: Option<&str>) -> Self {
        Self::instant(rfc3339_utc(t), time_zone)
    }

    /// A local wall time such as `"2026-12-08T09:15:00"`, read in the IANA
    /// zone `time_zone`.
    pub fn local(at: impl Into<String>, time_zone: impl Into<String>) -> Self {
        CaptureStart::Local {
            at: at.into(),
            time_zone: time_zone.into(),
        }
    }

    /// The `at` value, whichever kind this is.
    pub fn at(&self) -> &str {
        match self {
            CaptureStart::Instant { at, .. } | CaptureStart::Local { at, .. } => at,
        }
    }
}

/// The `meta` part of `POST /v1/audio`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioMeta {
    /// Hex SHA-256 of the audio. [`Client::upload_audio`] fills it.
    pub content_sha256: String,
    pub capture_start: CaptureStart,
    pub duration_ms: i64,
    /// False when the device clock was not synced when capture began.
    pub clock_synced: bool,
    /// A derived stream label. `None` means the primary stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<String>,
    /// The device's own name for the chunk, for support only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_ref: Option<String>,
}

impl AudioMeta {
    /// Meta with the required fields. `content_sha256` is filled on upload.
    pub fn new(capture_start: CaptureStart, duration_ms: i64, clock_synced: bool) -> Self {
        AudioMeta {
            content_sha256: String::new(),
            capture_start,
            duration_ms,
            clock_synced,
            stream: None,
            device_ref: None,
        }
    }
}

/// The runtime's ack. The runtime mints the chunk id and transcribes later.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioUploaded {
    pub chunk_id: String,
    pub duplicate: bool,
}

/// One recorded chunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Audio {
    /// Sent in the multipart header. Default `"audio.opus"`.
    pub filename: Option<String>,
    /// Default `"audio/opus"`.
    pub content_type: Option<String>,
    pub data: Vec<u8>,
}

impl Audio {
    /// An Opus chunk with the default filename and content type.
    pub fn opus(data: Vec<u8>) -> Self {
        Audio {
            filename: None,
            content_type: None,
            data,
        }
    }
}

impl Client {
    /// Sends one chunk to `POST /v1/audio`. Sets `meta.content_sha256` from
    /// the data. A repeat of the same chunk returns `duplicate: true`, so a
    /// failed upload is safe to retry.
    pub async fn upload_audio(
        &self,
        audio: Audio,
        mut meta: AudioMeta,
    ) -> Result<AudioUploaded, Error> {
        const PATH: &str = "/v1/audio";
        if audio.data.is_empty() {
            return Err(Error::Invalid("empty audio".into()));
        }
        meta.content_sha256 = hex(&Sha256::digest(&audio.data));
        let meta_json = serde_json::to_vec(&meta).map_err(|e| Error::Invalid(e.to_string()))?;

        let audio_part = Part::bytes(audio.data)
            .file_name(audio.filename.unwrap_or_else(|| "audio.opus".into()))
            .mime_str(audio.content_type.as_deref().unwrap_or("audio/opus"))?;
        // application/json makes the runtime read meta as a field, not a file.
        let meta_part = Part::bytes(meta_json).mime_str("application/json")?;
        let form = Form::new()
            .part("audio", audio_part)
            .part("meta", meta_part);

        let req = self.request(Method::POST, PATH).multipart(form);
        let ack: AudioUploaded = self.send(Method::POST, PATH, req).await?;
        if ack.chunk_id.is_empty() {
            return Err(Error::Invalid(format!("POST {PATH}: ack has no chunk_id")));
        }
        Ok(ack)
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// `t` as RFC 3339 in UTC with milliseconds. Times before 1970 clamp to the
/// epoch; a capture start is never that old.
fn rfc3339_utc(t: SystemTime) -> String {
    let d = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = d.as_secs() as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, day) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60,
        d.subsec_millis()
    )
}

/// Days since 1970-01-01 to a proleptic Gregorian date (Howard Hinnant's
/// `civil_from_days`).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn formats_utc_instants() {
        let at = |s: u64, ms: u64| {
            rfc3339_utc(UNIX_EPOCH + Duration::from_secs(s) + Duration::from_millis(ms))
        };
        assert_eq!(at(0, 0), "1970-01-01T00:00:00.000Z");
        // 2026-12-08T12:15:00.250Z
        assert_eq!(at(1_796_732_100, 250), "2026-12-08T12:15:00.250Z");
        // Leap day.
        assert_eq!(at(1_709_208_000, 0), "2024-02-29T12:00:00.000Z");
    }

    #[test]
    fn hex_is_lowercase() {
        assert_eq!(hex(&[0x00, 0xab, 0x0f]), "00ab0f");
    }
}
