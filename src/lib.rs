//! Client for the Oz `/v1` device wire: audio upload, transcript upload,
//! heartbeat and device config.
//!
//! One [`Client`] talks to one runtime as one device. The device token comes
//! from the runtime: a group admin adds the device and sees its token once.
//! The client sends only what you pass it, plus a `User-Agent` naming this
//! crate and its version.
//!
//! ```no_run
//! # async fn run() -> Result<(), oz_sdk::Error> {
//! use oz_sdk::{CaptureStart, Client, TranscriptTurn, Transcripts};
//!
//! let client = Client::new("https://runtime.example.test", "device-token")?;
//! let res = client
//!     .send_transcripts(&Transcripts::new(
//!         CaptureStart::instant("2026-12-08T09:15:00-03:00", Some("America/Sao_Paulo")),
//!         8400,
//!         true,
//!         vec![TranscriptTurn::new("Example line one.", 0, 2900)],
//!     ))
//!     .await?;
//! println!("chunk {}: {} new turns", res.chunk_id, res.appended);
//! # Ok(())
//! # }
//! ```

/// An enum over a wire string that can gain values inside v1. Unknown values
/// decode to `Other` and encode back unchanged.
macro_rules! wire_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $($(#[$vmeta:meta])* $variant:ident = $value:literal,)+
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        pub enum $name {
            $($(#[$vmeta])* $variant,)+
            /// A value this crate does not know yet.
            Other(String),
        }

        impl $name {
            /// The wire value.
            pub fn as_str(&self) -> &str {
                match self {
                    $(Self::$variant => $value,)+
                    Self::Other(s) => s,
                }
            }
        }

        impl From<&str> for $name {
            fn from(s: &str) -> Self {
                match s {
                    $($value => Self::$variant,)+
                    other => Self::Other(other.to_owned()),
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(self.as_str())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let s = <std::borrow::Cow<'de, str>>::deserialize(d)?;
                Ok(Self::from(s.as_ref()))
            }
        }
    };
}

// Compiles the README example as a doctest.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

mod audio;
mod client;
mod device;
mod error;
mod transcripts;

pub use audio::{Audio, AudioMeta, AudioUploaded, CaptureStart};
pub use client::{Client, ClientBuilder, USER_AGENT, VERSION};
pub use device::{
    CaptureWindow, DeviceConfig, GroupMember, GroupProfile, GroupVisitor, Heartbeat,
    HeartbeatAccepted, HeartbeatAudioRetention, HeartbeatRunning, HeartbeatWatchdog, LedMode,
    MixupPair, Outsider,
};
pub use error::{ApiError, Error, FieldError, PathSegment, Problem, ProblemCode};
pub use transcripts::{
    MAX_TURNS, Transcriber, TranscriptTurn, TranscriptWord, Transcripts, TranscriptsAccepted,
    TurnKind,
};
