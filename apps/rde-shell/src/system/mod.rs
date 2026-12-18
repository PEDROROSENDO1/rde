//! Integração de sistema consumida pelo shell.
//!
//! As implementações puras vivem em `rde-platform`; os módulos `clock` e
//! `watch` abaixo são apenas adaptadores para as subscriptions do iced.

pub mod clock;
pub mod watch;

pub use rde_platform::{BatteryHistory, HardwareStatus};
pub use rde_platform::{battery, network, outputs, process, session, status, windows};
