//! Superfícies do shell: headerbar, dock, launcher e control center.
//!
//! As views recebem DTOs prontos (em `model`) e devolvem `Message`; estado,
//! efeitos e reconciliação vivem no módulo `shell`.

pub mod animation;
pub mod autoclick;
pub mod calendar;
pub mod capture_dialog;
pub mod clipboard_popup;
pub mod control_center;
pub mod dialogs;
pub mod dock;
pub mod dock_menu;
pub mod launcher;
pub mod menu_bar;
pub mod message;
pub mod model;
pub mod popups;
pub mod text;
pub mod top_bar;

pub use animation::{Surface, UiAnimations};
pub use message::{Message, MessageGroup};
pub use model::*;
pub use text::{date_text, greeting, time_text};
