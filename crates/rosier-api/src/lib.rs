//! JSON wire types for the same-origin Rosier API. See docs/api/v1/openapi.json.
#![deny(missing_docs)]

use serde::{Deserialize, Serialize};

/// Wire major version, independent of the application and database versions.
pub const API_VERSION: u16 = 1;

/// Revision of the capability vocabulary returned with a session.
pub const CAPABILITY_VERSION: u16 = 1;

/// Credentials for a new device session. Never log the password.
#[derive(Deserialize, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Login {
    /// Owner password.
    pub password: String,
    /// A label the owner can recognize when revoking the session.
    pub device_name: String,
}

/// The current session and the capabilities granted to it.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Session {
    /// Major version of the wire protocol.
    pub api_version: u16,
    /// Additive capability revision within this major.
    pub capability_version: u16,
    /// Namespace for all source and item IDs.
    pub library_id: String,
    /// Public handle for revocation. Only the cookie authenticates requests.
    pub session_id: String,
    /// OpenAPI operation IDs. Ignore unfamiliar names.
    pub allowed_operations: Vec<String>,
    /// Largest accepted page size.
    #[cfg_attr(test, schemars(range(min = 1, max = 100)))]
    pub max_page_size: u16,
    /// Maximum search length in Unicode scalar values.
    #[cfg_attr(test, schemars(range(min = 1, max = 256)))]
    pub max_search_chars: u16,
    /// Available media representations.
    pub media: MediaSupport,
}

/// Media formats and limits for this session.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MediaSupport {
    /// Allowed thumbnail long edges in pixels.
    pub thumbnail_sizes: Vec<u16>,
    /// MIME types for stills and book pages.
    pub image_types: Vec<String>,
    /// MIME types for seekable video.
    pub video_types: Vec<String>,
    /// Whether the server supports single byte ranges on videos.
    pub byte_ranges: bool,
}

/// A source shared with this session.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Source {
    /// Opaque source ID.
    pub id: String,
    /// Display label chosen for sharing.
    pub name: String,
}

/// One page of visible sources.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct SourcePage {
    /// Sources in display order.
    #[cfg_attr(test, schemars(length(max = 100)))]
    pub sources: Vec<Source>,
    /// Omitted on the last page.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schemars(with = "String"))]
    pub next_cursor: Option<String>,
}

/// One page of library or search results.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ItemPage {
    /// Visible items in display order.
    #[cfg_attr(test, schemars(length(max = 100)))]
    pub items: Vec<Item>,
    /// Omitted on the last page.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schemars(with = "String"))]
    pub next_cursor: Option<String>,
}

/// The representation to request for an item.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A still image.
    Image,
    /// An ordered sequence of pages.
    Book,
    /// A seekable video.
    Video,
}

/// A visible item and the two tokens needed for conditional writes.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Item {
    /// Opaque item ID.
    pub id: String,
    /// Shared source containing this item.
    pub source_id: String,
    /// Display title safe to share.
    pub title: String,
    /// Media representation.
    pub kind: Kind,
    /// Content version, also used for media reads.
    pub item_version: String,
    /// Revision shared by all marks and the resume position on this item.
    pub revision: String,
    /// Whether the heart is set.
    pub favorite: bool,
    /// Rating, or zero if unrated.
    pub stars: Stars,
    /// Shared tags only.
    pub tags: Vec<String>,
    /// Resume point for a book or video. Absent on images.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schemars(with = "Position"))]
    pub position: Option<Position>,
    /// Video duration in milliseconds, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schemars(with = "u32", range(max = u32::MAX)))]
    pub duration_ms: Option<u32>,
}

/// A rating from zero (unrated) through five.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(try_from = "u8")]
pub struct Stars(#[cfg_attr(test, schemars(range(max = 5)))] u8);

impl TryFrom<u8> for Stars {
    type Error = &'static str;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        (value <= 5).then_some(Self(value)).ok_or("stars must be between 0 and 5")
    }
}

impl From<Stars> for u8 {
    fn from(stars: Stars) -> Self {
        stars.0
    }
}

/// A resume point in the original media. Zero resumes at the beginning.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "unit", rename_all = "snake_case")]
pub enum Position {
    /// Original book page, before any display splits.
    Page {
        /// Zero-based index in the manifest.
        #[cfg_attr(test, schemars(range(max = u32::MAX)))]
        index: u32,
        /// Resume in the second half of a wide page.
        second_half: bool,
    },
    /// Playback time from the start of a video.
    Milliseconds {
        /// Elapsed whole milliseconds.
        #[cfg_attr(test, schemars(range(max = u32::MAX)))]
        offset: u32,
    },
}

/// The complete address space of one version of a book.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct BookManifest {
    /// ID of the book.
    pub item_id: String,
    /// Pass this token on every page request.
    pub item_version: String,
    /// Original page indices run from zero up to this count, exclusive.
    #[cfg_attr(test, schemars(range(min = 1, max = u32::MAX)))]
    pub page_count: u32,
}

/// Replace one value only if both tokens still match the item.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Update<T> {
    /// Content version last read.
    pub item_version: String,
    /// Mark revision last read.
    pub revision: String,
    /// Desired favorite (bool), rating (Stars) or resume point (Position).
    pub value: T,
}

/// JSON body for every error, including failed media requests.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ApiError {
    /// Stable machine-readable reason.
    pub code: ErrorCode,
    /// Safe explanation for the user.
    pub message: String,
}

/// Error codes shared by the two clients and the server.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Invalid parameters or body.
    Invalid,
    /// Login failed or the session is absent, expired or revoked.
    Unauthenticated,
    /// Unknown, unshared, hidden or inaccessible resource.
    Unavailable,
    /// Expired cursor or changed item content.
    Stale,
    /// The mark revision changed.
    Conflict,
    /// The client exceeded its request budget.
    RateLimited,
    /// The server is temporarily unable to serve the request.
    Busy,
    /// Unsupported operation, media kind or unit.
    Unsupported,
    /// Requested byte range lies outside the video.
    RangeNotSatisfiable,
    /// This wire major is no longer served.
    UpgradeRequired,
}

#[cfg(test)]
mod contract;
