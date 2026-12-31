//! Everything VlyGet does. Nothing in here prints or shows anything: what happens is reported to an
//! [`Observer`], and what went wrong is an [`Error`].

// A second lock on the same door as build.rs, for profiles that aren't called "release".
#[cfg(all(feature = "test-hooks", not(debug_assertions)))]
compile_error!("a release can't have the test-hooks feature, because that only works in a folder for tests");

pub mod app;
pub mod association;
pub mod catalog;
pub mod doctor;
pub mod envelope;
pub mod error;
pub mod events;
pub mod github;
pub mod header;
pub mod install;
pub mod names;
pub mod online;
pub mod package;
pub mod places;
pub mod record;
pub mod setup;
#[cfg(feature = "test-hooks")]
pub mod testkit;
pub mod time;
pub mod transaction;
pub mod version;
pub mod windows;

pub use app::VlyGet;
pub use error::{Error, Kind, Result};
pub use events::{Event, Observer, Silent};
pub use header::Header;
pub use package::Package;
pub use places::Places;
pub use version::Version;
