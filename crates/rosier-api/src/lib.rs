//! JSON wire types for the same-origin Rosier API. See docs/api/v1/openapi.json.
#![deny(missing_docs)]

use serde::{Deserialize, Serialize};

/// Wire major version, independent of the application and database versions.
pub const API_VERSION: u16 = 1;

/// Revision of the capability vocabulary returned with a session.
pub const CAPABILITY_VERSION: u16 = 2;

#[cfg(test)]
const TOKEN: &str = "^[A-Za-z0-9_-]+$";
#[cfg(test)]
const DISPLAY_TEXT: &str = r"^[^\x00-\x1f\x7f]+$";

/// Credentials for a new device session. Never log the password.
#[derive(Deserialize, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Login {
    /// Owner password.
    #[cfg_attr(test, schemars(length(min = 1, max = 1024), extend("format" = "password")))]
    pub password: String,
    /// Authenticator digits or a one-time recovery code.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schemars(with = "String", length(min = 1, max = 64), extend("format" = "password")))]
    pub factor: Option<String>,
    /// A label the owner can recognize when revoking the session.
    #[cfg_attr(test, schemars(length(max = 128), regex(pattern = DISPLAY_TEXT)))]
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
    #[cfg_attr(test, schemars(length(max = 128), regex(pattern = TOKEN)))]
    pub library_id: String,
    /// Public handle for revocation. This handle does not authenticate requests.
    #[cfg_attr(test, schemars(length(max = 128), regex(pattern = TOKEN), extend("not" = {"const": "current"})))]
    pub session_id: String,
    /// Lifetime of the native access token in seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schemars(with = "u16", range(min = 1, max = 300)))]
    pub expires_in: Option<u16>,
    /// Single-use native renewal credential.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schemars(with = "String", length(max = 128), regex(pattern = TOKEN)))]
    pub renewal_token: Option<String>,
    /// Short-lived native bearer credential.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schemars(with = "String", length(max = 128), regex(pattern = TOKEN)))]
    pub access_token: Option<String>,
    /// Send as X-CSRF-Token on browser writes.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schemars(with = "String", length(max = 128), regex(pattern = TOKEN)))]
    pub csrf_token: Option<String>,
    /// OpenAPI operation IDs. Ignore unfamiliar names.
    #[cfg_attr(test, schemars(length(max = 256), inner(length(max = 128), regex(pattern = TOKEN))))]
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
    #[cfg_attr(test, schemars(length(max = 16)))]
    pub thumbnail_sizes: Vec<u16>,
    /// MIME types for stills and book pages.
    #[cfg_attr(
        test,
        schemars(length(max = 32), inner(length(max = 128), regex(pattern = r"^image/[A-Za-z0-9.+-]+$")))
    )]
    pub image_types: Vec<String>,
    /// MIME types for seekable video.
    #[cfg_attr(
        test,
        schemars(length(max = 32), inner(length(max = 128), regex(pattern = r"^video/[A-Za-z0-9.+-]+$")))
    )]
    pub video_types: Vec<String>,
    /// Whether the server supports single byte ranges on videos.
    pub byte_ranges: bool,
}

/// A source shared with this session.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Source {
    /// Opaque source ID.
    #[cfg_attr(test, schemars(length(max = 128), regex(pattern = TOKEN)))]
    pub id: String,
    /// Display label chosen for sharing.
    #[cfg_attr(test, schemars(length(max = 256), regex(pattern = DISPLAY_TEXT)))]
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
    #[cfg_attr(test, schemars(with = "String", length(max = 1024), regex(pattern = TOKEN)))]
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
    #[cfg_attr(test, schemars(with = "String", length(max = 1024), regex(pattern = TOKEN)))]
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

/// A visible item with a validator for conditional writes.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Item {
    /// Opaque item ID.
    #[cfg_attr(test, schemars(length(max = 128), regex(pattern = TOKEN)))]
    pub id: String,
    /// Shared source containing this item.
    #[cfg_attr(test, schemars(length(max = 128), regex(pattern = TOKEN)))]
    pub source_id: String,
    /// Display title safe to share.
    #[cfg_attr(test, schemars(length(max = 1024), regex(pattern = DISPLAY_TEXT)))]
    pub title: String,
    /// Media representation.
    pub kind: Kind,
    /// Content version for media URLs. Mark changes leave it unchanged.
    #[cfg_attr(test, schemars(length(max = 128), regex(pattern = TOKEN)))]
    pub item_version: String,
    /// Strong entity tag for this item. Copy it including quotes into If-Match.
    #[cfg_attr(test, schemars(length(max = 130), regex(pattern = r#"^"[A-Za-z0-9_-]{1,128}"$"#)))]
    pub etag: String,
    /// Whether the heart is set.
    pub favorite: bool,
    /// Rating, or zero if unrated.
    pub stars: Stars,
    /// Shared tags only.
    #[cfg_attr(test, schemars(length(max = 256), inner(length(max = 60), regex(pattern = DISPLAY_TEXT))))]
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
    #[cfg_attr(test, schemars(length(max = 128), regex(pattern = TOKEN)))]
    pub item_id: String,
    /// Pass this token on every page request.
    #[cfg_attr(test, schemars(length(max = 128), regex(pattern = TOKEN)))]
    pub item_version: String,
    /// Original page indices run from zero up to this count, exclusive.
    #[cfg_attr(test, schemars(range(min = 1, max = u32::MAX)))]
    pub page_count: u32,
}

/// Replace one value subject to the If-Match request header.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Update<T> {
    /// Desired favorite (bool), rating (Stars) or resume point (Position).
    pub value: T,
}

/// RFC 9457 Problem Details for every error, including failed media requests.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ApiError {
    /// Same-origin problem type URI reference ending in the stable code.
    #[serde(rename = "type")]
    #[cfg_attr(test, schemars(length(max = 128), regex(pattern = "^/api/v1/problems/[a-z_]+$"), extend("format" = "uri-reference")))]
    pub problem_type: String,
    /// Short, user-safe summary shared by all problems of this type.
    #[cfg_attr(test, schemars(length(max = 128), regex(pattern = DISPLAY_TEXT)))]
    pub title: String,
    /// HTTP status code of this response.
    #[cfg_attr(test, schemars(range(min = 400, max = 599)))]
    pub status: u16,
    /// User-safe explanation of this occurrence. Never expose internal details.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schemars(with = "String", length(max = 1024), regex(pattern = DISPLAY_TEXT)))]
    pub detail: Option<String>,
    /// Stable machine-readable reason.
    pub code: ErrorCode,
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
    /// The item changed without a change of content.
    Conflict,
    /// A conditional write omitted If-Match.
    PreconditionRequired,
    /// The client exceeded its request budget.
    RateLimited,
    /// The server is temporarily unable to serve the request.
    Busy,
    /// An unexpected server error prevented the request.
    Internal,
    /// Unsupported operation, media kind or unit.
    Unsupported,
    /// Requested byte range lies outside the video.
    RangeNotSatisfiable,
    /// This wire major is no longer served.
    UpgradeRequired,
}

#[cfg(test)]
mod contract;
