//! Estado de UI da rede Wi-Fi (o backend vive em `rde-platform`).

use crate::system::network::WifiState;
use zeroize::Zeroizing;

pub struct NetworkUi {
    pub wifi: WifiState,
    pub selected: Option<String>,
    pub password: Zeroizing<String>,
}

impl NetworkUi {
    pub fn new(wifi: WifiState) -> Self {
        Self {
            wifi,
            selected: None,
            password: Zeroizing::new(String::new()),
        }
    }

    pub fn clear_selection(&mut self) {
        self.selected = None;
        self.password.clear();
    }
}

use super::*;

impl Shell {
    /// Inicia a conexão Wi-Fi em segundo plano; o resultado volta como
    /// `WifiConnectResult` (a UI mostra "Conectando…" enquanto isso).
    pub(super) fn start_wifi_connect(
        &mut self,
        ssid: String,
        password: Option<Zeroizing<String>>,
    ) -> Task<Message> {
        self.network.wifi.scanning = true;
        self.network.wifi.error = None;
        Task::perform(
            async move { system::network::connect(&ssid, password.as_deref().map(String::as_str)) },
            Message::WifiConnectResult,
        )
    }
}

impl Shell {
    /// Handler do grupo `network`: recebe apenas as mensagens roteadas por
    /// [`Message::group`](crate::ui::Message::group).
    pub(super) fn handle_network(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ToggleWifi => {
                let target = !self.network.wifi.enabled;
                self.network.wifi.enabled = target;
                self.network.wifi.scanning = true;
                self.network.wifi.error = None;
                if !target {
                    self.network.wifi.connected = None;
                    self.network.wifi.networks.clear();
                }
                return Task::perform(
                    async move { system::network::set_enabled(target) },
                    Message::WifiScanned,
                );
            }
            Message::WifiRefresh => {
                self.network.wifi.scanning = true;
                self.network.wifi.error = None;
                return Task::perform(
                    async { system::network::refresh(true) },
                    Message::WifiScanned,
                );
            }
            Message::WifiScanned(state) => {
                self.network.wifi = state;
                if !self.network.wifi.enabled {
                    self.network.selected = None;
                    self.network.password.clear();
                }
            }
            Message::WifiConnectResult(result) => match result {
                Ok(state) => {
                    self.network.wifi = state;
                    self.network.selected = None;
                    self.network.password.clear();
                }
                Err(error) => {
                    self.network.wifi.scanning = false;
                    self.network.wifi.error = Some(error);
                }
            },
            Message::WifiChoose { ssid, secured } => {
                if secured {
                    self.network.selected = Some(ssid);
                    self.network.password.clear();
                    self.network.wifi.error = None;
                    return iced::widget::operation::focus(ui::popups::WIFI_PASSWORD_ID);
                } else {
                    return self.start_wifi_connect(ssid, None);
                }
            }
            Message::WifiPasswordChanged(password) => {
                self.network.password = Zeroizing::new(password);
            }
            Message::WifiConnect => {
                if let Some(ssid) = self.network.selected.clone() {
                    let password = (!self.network.password.is_empty())
                        .then(|| Zeroizing::new(self.network.password.to_string()));
                    return self.start_wifi_connect(ssid, password);
                }
            }
            Message::WifiCancel => {
                self.network.selected = None;
                self.network.password.clear();
                self.network.wifi.error = None;
            }
            Message::WifiDisconnect => {
                if let Some(interface) = self.network.wifi.interface.clone() {
                    self.network.wifi.scanning = true;
                    self.network.wifi.error = None;
                    return Task::perform(
                        async move { system::network::disconnect(&interface) },
                        Message::WifiScanned,
                    );
                }
            }
            _ => {}
        }
        Task::none()
    }
}
