// SPDX-License-Identifier: GPL-3.0-or-later
//! Glintova core: a thin, focused playback engine built on libmpv.
//!
//! * [`ffi`] – raw libmpv bindings, loaded dynamically at runtime.
//! * [`source`] – `glintova://` custom stream backed by a share-delete file handle.
//! * [`player`] – player lifecycle, options, events.
//! * [`probe`] – container-header duration probe for playlist rows.
//! * [`subs`] – sidecar subtitle discovery (mpv `sub-auto` cannot see our stream URL).

pub mod ffi;
pub mod player;
pub mod probe;
pub mod source;
pub mod subs;

pub use ffi::MpvApi;
pub use player::{
    describe_end_reason, AudioTrack, EventPump, PlaybackState, Player, PlayerEvent, PlayerOptions,
    TrackList,
};
pub use probe::probe_duration;
pub use source::SharedFile;
pub use subs::{is_subtitle_path, sidecar_subtitles, SUBTITLE_EXTS};
