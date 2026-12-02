//! Platform-independent core of Ditto-RS, a cross-platform re-creation of the
//! [Ditto](https://github.com/sabrogden/Ditto) clipboard manager.
//!
//! * [`model`]: a captured clip ([`ClipContent`]) and the summaries shown in the UI.
//! * [`store`]: the SQLite history (ordering, sticky clips, groups, retention).
//! * [`search`]: Ditto's search syntax (`AND`/`OR`/`NOT`, quotes, `*`, regex, `/q` and `/f`).
//! * [`transform`]: the "Special Paste" text transforms.
//! * [`imaging`]: thumbnails and combining several images into one.
//! * [`settings`]: user options with Ditto's defaults.
//! * [`i18n`]: the translations of the interface, carried over from Ditto's language files.
//! * [`ditto_import`]: import of an existing Windows `Ditto.db`.
//! * [`clip_file`]: export and import of single clips, in Ditto's `.dto` files.
//! * [`diff`] and [`compare`]: comparing the text of two clips, here or in an external diff program.
//! * [`net`]: sending clips to other computers and receiving theirs, in Ditto's network protocol.
//! * [`custom_formats`]: clipboard formats the user adds to those that are saved.
//! * [`copy_paste`]: what copies are kept out of the history and which keystrokes paste.
//! * [`clip_tools`]: dragging clips out of the window, files kept in the history, "Delete Clip Data".
//! * [`window_look`] and [`theme_file`]: how the quick-paste window looks and where it opens.

pub mod advanced;
pub mod clip_tools;
pub mod copy_buffer;
pub mod copy_paste;
pub mod compare;
pub mod custom_formats;
pub mod diff;
pub mod error;
pub mod hash;
pub mod hotkey_extras;
pub mod i18n;
pub mod imaging;
pub mod last_ten;
pub mod model;
pub mod multi_paste;
pub mod picture_file;
pub mod qr;
pub mod quick_paste_keyboard;
pub mod net;
pub mod rich;
mod rich_rtf;
pub mod script;
pub mod search;
pub mod send_keys;
pub mod settings;
pub mod shell;
pub mod slugify;
pub mod text;
pub mod theme_file;
pub mod transform;
pub mod viewer;
pub mod window_look;

#[cfg(feature = "store")]
pub mod clip_file;
#[cfg(feature = "store")]
pub mod clip_order;
#[cfg(feature = "store")]
pub mod clip_formats;
#[cfg(feature = "store")]
pub mod database;
#[cfg(feature = "store")]
pub mod ditto_import;
#[cfg(feature = "store")]
pub mod external_edit;
#[cfg(feature = "store")]
pub mod statistics;
#[cfg(feature = "store")]
pub mod store;

pub use error::{Error, Result};
pub use model::{ClipContent, ClipFormat, ClipKind, ClipSummary, Group, formats};
pub use search::{CompiledSearch, SearchMode, SearchScopes, SearchSpec};
pub use settings::Settings;
pub use transform::TextTransform;

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
