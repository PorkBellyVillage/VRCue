//! Headless cache service used by the desktop shell and loopback integration tests.
//! Consumers should use Core commands and the read-only projections in views.
pub mod i18n;
pub mod logs;
pub mod model;
mod network;
pub mod paths;
mod playlist;
mod schema;
mod secrets;
mod sources;
mod store;
pub mod web_session;
mod youtube_login;

mod engine;
mod observer;
#[cfg(test)]
mod probes;
pub use engine::{Core, views, views::LibraryQuery};
pub use network::route as proxy_route;
