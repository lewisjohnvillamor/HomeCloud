//! Image derivatives.
//!
//! Everything here treats its input as hostile: a photo library is full
//! of files other people produced, and an image decoder is one of the
//! easiest places to spend all of a server's memory. Decoding therefore
//! happens under explicit limits, by content rather than by file name,
//! and never on an async executor.

// Application crates have no need for `unsafe`; an exception requires an ADR.
#![forbid(unsafe_code)]

pub mod exif;
pub mod thumbnail;
pub mod video;

pub use exif::{read as read_photo_metadata, PhotoMetadata};
pub use thumbnail::{
    decode_for_analysis, generate_thumbnail, picture_size, MediaError, ThumbnailSize,
    MAX_SOURCE_BYTES, MAX_SOURCE_PIXELS,
};
pub use video::{is_video, poster_frame, VideoError};
