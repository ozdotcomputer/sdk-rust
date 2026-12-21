use reqwest::Method;
use serde::{Deserialize, Serialize};

use crate::audio::CaptureStart;
use crate::client::Client;
use crate::error::Error;

wire_enum! {
    /// What a turn is.
    pub enum TurnKind {
        /// A person talking. The default when `kind` is absent.
        Speech = "speech",
        /// A TV, radio or podcast. Stored and marked as heard through media.
        Media = "media",
        /// Not speech. The runtime drops it.
        Noise = "noise",
    }
}

/// One word, with offsets in ms from the chunk's capture start.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TranscriptWord {
    pub text: String,
    pub start_ms: u32,
    pub end_ms: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
}

/// One transcribed turn. `start_ms` and `end_ms` are offsets from the chunk's
/// capture start and are required: the runtime never guesses timing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TranscriptTurn {
    /// What was said. Must not be blank; at most 10,000 characters.
    pub text: String,
    pub start_ms: u32,
    pub end_ms: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
    /// A BCP 47 tag such as `"en"` or `"pt-BR"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<Vec<TranscriptWord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<TurnKind>,
    /// A chunk-scoped voice label such as `"A"`. It only says whether two
    /// turns in this chunk are the same voice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker_label: Option<String>,
    /// A hint matched against the group's roster. The runtime decides
    /// identity; with no match the turn stays uncertain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker_confidence: Option<f64>,
}

impl TranscriptTurn {
    /// A speech turn with only the required fields set.
    pub fn new(text: impl Into<String>, start_ms: u32, end_ms: u32) -> Self {
        TranscriptTurn {
            text: text.into(),
            start_ms,
            end_ms,
            ..TranscriptTurn::default()
        }
    }
}

/// The engine that produced the turns. Stored for debugging and cost, never
/// used for logic.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transcriber {
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// One chunk of turns transcribed by the sender: the body of
/// `POST /v1/transcripts`.
///
/// A repeat is the same device, capture start instant and stream. With an
/// identical body it is a duplicate; with any other body the runtime answers
/// 409 `conflict`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transcripts {
    pub capture_start: CaptureStart,
    /// Length of the recording the turns came from.
    pub duration_ms: i64,
    pub clock_synced: bool,
    /// A derived stream label, as on `/v1/audio`. `None` means the primary
    /// stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_ref: Option<String>,
    /// 1 to [`MAX_TURNS`] turns.
    pub turns: Vec<TranscriptTurn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcriber: Option<Transcriber>,
}

/// What the runtime did with the chunk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptsAccepted {
    /// The runtime chunk id, the same for every repeat of the chunk.
    pub chunk_id: String,
    /// True when the chunk was already stored with this body.
    pub duplicate: bool,
    /// How many turns this request newly wrote.
    pub appended: u32,
    /// True when no turn was left to store (all were noise).
    pub discarded: bool,
    /// How many turns are stored for the chunk.
    pub turns_count: u32,
}

/// The most turns one [`Transcripts`] request may carry.
pub const MAX_TURNS: usize = 500;

impl Transcripts {
    /// A body with the required fields set.
    pub fn new(
        capture_start: CaptureStart,
        duration_ms: i64,
        clock_synced: bool,
        turns: Vec<TranscriptTurn>,
    ) -> Self {
        Transcripts {
            capture_start,
            duration_ms,
            clock_synced,
            stream: None,
            device_ref: None,
            turns,
            transcriber: None,
        }
    }

    /// Checks what the client can check before sending. The runtime checks
    /// the rest and answers `invalid_request`.
    pub fn validate(&self) -> Result<(), Error> {
        let bad = |msg: String| Err(Error::Invalid(msg));
        let at_blank = self.capture_start.at().trim().is_empty();
        let zone_blank = matches!(&self.capture_start, CaptureStart::Local { time_zone, .. } if time_zone.trim().is_empty());
        if at_blank {
            return bad("capture_start at is required".into());
        }
        if zone_blank {
            return bad("a local capture_start needs time_zone".into());
        }
        if self.duration_ms < 1 {
            return bad("duration_ms must be at least 1".into());
        }
        if self.turns.is_empty() || self.turns.len() > MAX_TURNS {
            return bad(format!(
                "turns must hold 1 to {MAX_TURNS} turns, got {}",
                self.turns.len()
            ));
        }
        for (i, turn) in self.turns.iter().enumerate() {
            if turn.text.trim().is_empty() {
                return bad(format!("turns[{i}]: text is blank"));
            }
            if turn.end_ms < turn.start_ms {
                return bad(format!("turns[{i}]: need start_ms <= end_ms"));
            }
        }
        Ok(())
    }
}

impl Client {
    /// Sends one chunk of turns to `POST /v1/transcripts`. A repeat with the
    /// same body returns `duplicate: true`, so a failed send is safe to retry.
    pub async fn send_transcripts(&self, body: &Transcripts) -> Result<TranscriptsAccepted, Error> {
        body.validate()?;
        self.json(Method::POST, "/v1/transcripts", Some(body)).await
    }
}
