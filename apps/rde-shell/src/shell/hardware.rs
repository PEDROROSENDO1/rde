//! Estado de hardware e histórico da bateria.

use super::*;
use crate::system;
use crate::system::battery::{BatteryHistory, BatterySample};

pub struct HardwareState {
    pub status: system::HardwareStatus,
    pub battery_history: BatteryHistory,
    /// Pontos do gráfico reduzidos uma vez por mudança do histórico.
    pub battery_graph: Vec<BatterySample>,
    pub battery_graph_revision: u64,
}

impl HardwareState {
    pub fn new(status: system::HardwareStatus, battery_history: BatteryHistory) -> Self {
        let battery_graph_revision = battery_history.revision();
        let battery_graph = battery_history.graph(56);
        Self {
            status,
            battery_history,
            battery_graph,
            battery_graph_revision,
        }
    }
}

impl Shell {
    /// Handler do grupo `hardware`: recebe apenas as mensagens roteadas por
    /// [`Message::group`](crate::ui::Message::group).
    pub(super) fn handle_hardware(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ToggleMute => {
                self.hardware.status.muted = !self.hardware.status.muted;
                system::status::apply_mute(self.hardware.status.muted);
            }
            Message::VolumeSet(value) => {
                self.hardware.status.volume = value.min(150);
                if value > 0 {
                    self.hardware.status.muted = false;
                }
            }
            Message::VolumeApply => {
                system::status::apply_volume(self.hardware.status.volume);
                system::status::apply_mute(self.hardware.status.muted);
            }
            Message::VolumeQuick(value) => {
                self.hardware.status.volume = value.min(150);
                self.hardware.status.muted = false;
                system::status::apply_volume(self.hardware.status.volume);
                system::status::apply_mute(false);
            }
            Message::ToggleMicMute => {
                self.hardware.status.mic_muted = !self.hardware.status.mic_muted;
                system::status::apply_mic_mute(self.hardware.status.mic_muted);
            }
            Message::MicVolumeSet(value) => {
                self.hardware.status.mic_volume = value.min(150);
                if value > 0 {
                    self.hardware.status.mic_muted = false;
                }
            }
            Message::MicVolumeStep(delta) => {
                let next = (i16::from(self.hardware.status.mic_volume) + delta).clamp(0, 150);
                self.hardware.status.mic_volume = next as u8;
                if next > 0 && self.hardware.status.mic_muted {
                    self.hardware.status.mic_muted = false;
                    system::status::apply_mic_mute(false);
                }
                system::status::apply_mic_volume(self.hardware.status.mic_volume);
            }
            Message::MicVolumeApply => {
                system::status::apply_mic_volume(self.hardware.status.mic_volume);
                system::status::apply_mic_mute(self.hardware.status.mic_muted);
            }
            Message::BrightnessSet(value) => self.hardware.status.brightness = value.min(100),
            Message::BrightnessApply => {
                system::status::apply_brightness(self.hardware.status.brightness);
            }
            _ => {}
        }
        Task::none()
    }
}
