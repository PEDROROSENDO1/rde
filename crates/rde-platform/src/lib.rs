//! Integração com o sistema e o compositor.
//!
//! Este crate não depende de `iced` nem de estado de UI: só lê `/sys`, conversa
//! com o `nmcli`/`pila` e expõe streams de eventos. O shell consome esses
//! eventos e os converte em mensagens da interface.

pub mod account;
pub mod appimage;
pub mod archive;
pub mod audio;
pub mod autoclick;
pub mod avatar;
pub mod battery;
pub mod bluetooth;
pub mod capture;
pub mod capture_config;
pub mod clipboard;
pub mod clipboard_history;
pub mod clock;
pub mod cmd;
pub mod defaults;
pub mod hotkeys;
pub mod idle;
pub mod ipc;
pub mod lock;
pub mod monitors;
pub mod network;
pub mod nightlight;
pub mod outputs;
pub mod pila_blur;
pub mod power;
pub mod process;
pub mod recording;
pub mod session;
pub mod status;
pub mod storage;
pub mod thumbnail;
pub mod update;
pub mod users;
pub mod vdisk;
pub mod wallpaper;
pub mod watch;
pub mod window_blur;
pub mod windows;
pub mod workspaces;

pub use account::AccountState;
pub use audio::{AudioDevice, AudioState};
pub use avatar::{AVATAR_SIZE, SYSTEM_AVATAR_DIR};
pub use battery::BatteryHistory;
pub use bluetooth::{BluetoothDevice, BluetoothState};
pub use defaults::{DefaultCandidate, DefaultRole, DefaultsState};
pub use monitors::{Monitor, MonitorMode, MonitorSetting};
pub use network::{NetworkConnection, NetworkDevice, NetworkOverview};
pub use outputs::Output;
pub use power::{PowerAction, PowerProfile, PowerState};
pub use session::CompositorState;
pub use status::{HardwareStatus, PowerCapabilities};
pub use users::{SystemUser, list_human_users, parse_passwd_users};
pub use wallpaper::{DerivedWallpaper, InstalledWallpaper, MediaInfo, WallpaperKind};
pub use workspaces::Workspace;
