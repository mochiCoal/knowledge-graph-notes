pub mod clock;
pub mod config;
pub mod crypto;
pub mod errors;
pub mod remote;
pub mod restore;
pub mod scheduler;
pub mod service;
pub mod snapshot;

#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
pub(crate) mod service_tests;
#[cfg(test)]
pub(crate) mod scheduler_tests;
#[cfg(test)]
pub(crate) mod restore_tests;

#[cfg(test)]
pub(crate) static TEST_FLIGHT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
