//! Estado e atualização do aplicativo de Configurações.
//!
//! A UI altera `RdeConfig` (e, ao trocar o modo do tema, os tokens em
//! `theme.ron`), além de comandar monitores (wlr-output-management), áudio
//! (pactl/PipeWire) e papel de parede (cópia do original + cache por
//! resolução). O shell observa `~/.config/rocket/rde` via `notify` e aplica
//! as mudanças na hora; as gravações rodam em `Task`, fora da thread da UI,
//! preservando os apps fixados que o shell tenha alterado nesse meio-tempo.

use crate::view;
use iced::widget::image;
use iced::{Size, Task, window};
use rde_core::{
    AppCatalog, GreeterConfig, MAX_SCREEN_TIMEOUT_SECS, RdeConfig, SYSTEM_GREETER_CONFIG_PATH,
    ThemeMode, ThemeTokens, WallpaperConfig, WallpaperFit, config_path, format_hhmm,
    greeter_config_path, parse_hhmm, temperature_from_intensity,
};
use rde_platform::{
    AccountState, AudioState, BluetoothState, DefaultRole, DefaultsState, MediaInfo, Monitor,
    MonitorSetting, NetworkOverview, PowerAction, PowerProfile, PowerState, SystemUser,
    account as account_platform, audio, avatar, bluetooth, defaults, monitors,
    network as network_platform, pila_blur, power, update as update_platform, wallpaper,
};
use rde_platform::update::{UpdateInfo, UpdateProgress, UpdateStage};
use rde_ui::RdeTheme;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(crate) const SEARCH_INPUT_ID: &str = "rde_settings_search";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Section {
    // Personalização do desktop e da sessão.
    Appearance,
    Apps,
    Wallpaper,
    Greeter,
    // Conectividade.
    Network,
    Bluetooth,
    // Dispositivos e hardware.
    Monitors,
    Audio,
    Power,
    // Sistema e conta.
    DefaultApps,
    Accessibility,
    Clipboard,
    Account,
    About,
}

impl Section {
    /// Grupos exibidos na barra lateral, na ordem em que aparecem.
    pub(crate) const GROUPS: [(&'static str, &'static [Self]); 4] = [
        ("Rede e conectividade", &[Self::Network, Self::Bluetooth]),
        (
            "Personalização",
            &[Self::Appearance, Self::Apps, Self::Wallpaper, Self::Greeter],
        ),
        ("Dispositivos", &[Self::Monitors, Self::Audio, Self::Power]),
        (
            "Sistema",
            &[
                Self::DefaultApps,
                Self::Accessibility,
                Self::Clipboard,
                Self::Account,
                Self::About,
            ],
        ),
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Aparência",
            Self::Apps => "Apps",
            Self::Wallpaper => "Papel de parede",
            Self::Monitors => "Monitores",
            Self::Audio => "Áudio",
            Self::Power => "Energia",
            Self::Network => "Rede e Wi-Fi",
            Self::Bluetooth => "Bluetooth",
            Self::DefaultApps => "Aplicativos padrão",
            Self::Accessibility => "Acessibilidade",
            Self::Clipboard => "Clipboard",
            Self::Account => "Conta e usuário",
            Self::Greeter => "Tela de login",
            Self::About => "Sobre",
        }
    }

    pub(crate) fn subtitle(self) -> &'static str {
        match self {
            Self::Appearance => "Tema, dock e barra superior",
            Self::Apps => "Aplicativos no Launchpad, ocultar e organizar pastas",
            Self::Wallpaper => "Imagens, GIFs, AVIF e vídeos no desktop",
            Self::Monitors => "Resolução, taxa de atualização e monitores",
            Self::Audio => "Saída, entrada, volume e dispositivos de som",
            Self::Power => "Bateria, brilho, perfil de energia e ações de sessão",
            Self::Network => "Cabo, Wi-Fi, conexões salvas e redes disponíveis",
            Self::Bluetooth => "Adaptador, dispositivos pareados e conexões",
            Self::DefaultApps => "Associações padrão para links e tipos de arquivo",
            Self::Accessibility => "Luz laranja, conforto visual e programação horária",
            Self::Clipboard => "Histórico em memória, ícone na barra e itens fixados",
            Self::Account => "Nome, senha, grupos e informações do usuário",
            Self::Greeter => "Imagem de fundo, relógio e estilo do login",
            Self::About => "Informações e arquivos de configuração",
        }
    }

    /// Busca na barra de título: cada termo digitado precisa aparecer no
    /// rótulo ou no subtítulo da seção, ignorando acentos, maiúsculas e
    /// pontuação (ex.: "wifi" encontra "Rede e Wi-Fi").
    pub(crate) fn matches_search(self, query: &str) -> bool {
        let query = normalize_search(query);
        if query.is_empty() {
            return true;
        }
        let haystack = normalize_search(&format!("{} {}", self.label(), self.subtitle()));
        query.split_whitespace().all(|term| haystack.contains(term))
    }
}

/// Normaliza texto para comparação de busca: minúsculas, sem acentos e com
/// separadores (`-`, `/`, pontuação) reduzidos a espaço.
fn normalize_search(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars().flat_map(char::to_lowercase) {
        let mapped = match ch {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            '-' | '_' => continue,
            other if other.is_alphanumeric() => other,
            _ => ' ',
        };
        out.push(mapped);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Abas internas da seção Aparência.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AppearanceTab {
    Theme,
    Dock,
    TopBar,
}

impl AppearanceTab {
    pub(crate) const ALL: [Self; 3] = [Self::Theme, Self::Dock, Self::TopBar];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Theme => "Tema",
            Self::Dock => "Dock",
            Self::TopBar => "Barra superior",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct MonitorDraft {
    pub enabled: bool,
    pub width: i32,
    pub height: i32,
    pub refresh_mhz: i32,
}

impl MonitorDraft {
    fn from_monitor(monitor: &Monitor) -> Self {
        let (width, height, refresh_mhz) = monitor
            .current_mode
            .or_else(|| {
                monitor
                    .modes
                    .iter()
                    .find(|mode| mode.preferred)
                    .map(|mode| (mode.width, mode.height, mode.refresh_mhz))
            })
            .or_else(|| {
                monitor
                    .modes
                    .first()
                    .map(|mode| (mode.width, mode.height, mode.refresh_mhz))
            })
            .unwrap_or((640, 480, 60_000));
        Self {
            enabled: monitor.enabled,
            width,
            height,
            refresh_mhz,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct WallpaperApplyResult {
    pub source: String,
    pub original_name: String,
    pub info: MediaInfo,
    pub sizes: Vec<(u32, u32)>,
}

/// Usuário do sistema com o avatar personalizado (se existir) e o handle já
/// decodificável pela UI. O `Handle` é recriado a partir dos bytes a cada
/// atualização para o cache do renderer não manter a imagem antiga quando o
/// mesmo caminho `/etc/rde/avatars/<usuario>.png` é sobrescrito.
#[derive(Debug, Clone)]
pub(crate) struct AvatarUserEntry {
    pub user: SystemUser,
    pub avatar_path: Option<PathBuf>,
    pub avatar_handle: Option<image::Handle>,
}

fn avatar_handle_from_path(path: &Path) -> Option<image::Handle> {
    let bytes = std::fs::read(path).ok()?;
    Some(image::Handle::from_bytes(bytes))
}

impl AvatarUserEntry {
    fn load(user: SystemUser) -> Self {
        let avatar_path = avatar::avatar_for_user(&user.username);
        let avatar_handle = avatar_path.as_deref().and_then(avatar_handle_from_path);
        Self {
            user,
            avatar_path,
            avatar_handle,
        }
    }
}

async fn load_avatar_users() -> Vec<AvatarUserEntry> {
    rde_platform::list_human_users()
        .into_iter()
        .map(AvatarUserEntry::load)
        .collect()
}

#[derive(Debug, Clone)]
pub(crate) enum BluetoothCommand {
    TogglePower(bool),
    SetDiscoverable(bool),
    SetPairable(bool),
    Scan,
    Pair(String),
    Connect(String),
    Disconnect(String),
    SetTrusted(String, bool),
    Remove(String),
}

impl BluetoothCommand {
    pub(crate) fn busy_label(&self) -> &'static str {
        match self {
            Self::TogglePower(_) => "Alterando o adaptador Bluetooth…",
            Self::SetDiscoverable(_) | Self::SetPairable(_) => "Atualizando o adaptador Bluetooth…",
            Self::Scan => "Procurando dispositivos Bluetooth próximos…",
            Self::Pair(_) => "Pareando dispositivo…",
            Self::Connect(_) => "Conectando dispositivo…",
            Self::Disconnect(_) => "Desconectando dispositivo…",
            Self::SetTrusted(..) => "Atualizando confiança do dispositivo…",
            Self::Remove(_) => "Removendo dispositivo…",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) enum Message {
    /// Ações da barra de título CSD (arrastar, minimizar, maximizar, fechar).
    HeaderBar(rde_ui::HeaderBarAction),
    /// `window::oldest()` resolveu o id da janela principal.
    WindowResolved(Option<window::Id>),
    /// Redimensionamento da janela: garante o id mesmo se `oldest()` tiver
    /// rodado antes de a janela existir.
    WindowResized(window::Id, Size),
    /// Foco da janela mudou (botões do Pila coloridos/cinza).
    WindowFocused(window::Id, bool),

    /// Campo de busca da barra de título.
    SearchChanged(String),
    SearchSubmit,
    SearchClear,

    SelectSection(Section),
    SelectAppearanceTab(AppearanceTab),
    SetThemeMode(ThemeMode),

    DockIconSize(u8),
    DockMargin(u8),
    BlurStrength(u8),
    BlurOpacity(u8),
    BlurNoise(u8),
    TopBarHeight(u8),
    ToggleDockMagnify,
    ToggleDockIndicators,
    ToggleShowClock,
    ToggleShowSeconds,
    ToggleShowBattery,
    ToggleShowVolume,
    ToggleShowNetwork,
    ToggleShowAutoClick,
    ToggleClipboardHistory,
    ToggleClipboardAllowPinned,

    WallpaperPathChanged(String),
    ApplyWallpaper,
    WallpaperApplied(Result<WallpaperApplyResult, String>),
    ClearWallpaper,
    SetWallpaperFit(WallpaperFit),
    WallpaperDaemon(Result<(), String>),

    RefreshMonitors,
    MonitorsLoaded(Result<Vec<Monitor>, String>),
    ToggleMonitorEnabled(usize),
    SetMonitorResolution {
        index: usize,
        width: i32,
        height: i32,
    },
    SetMonitorRefresh {
        index: usize,
        refresh_mhz: i32,
    },
    ApplyMonitors,
    MonitorsApplied(Result<(), String>),

    RefreshAudio,
    AudioLoaded(Result<AudioState, String>),
    SelectOutput(String),
    SelectInput(String),
    OutputVolumeSet(u8),
    OutputVolumeApply,
    ToggleOutputMute,
    InputVolumeSet(u8),
    InputVolumeApply,
    ToggleInputMute,
    AudioActionDone(Result<(), String>),

    RefreshPower,
    PowerLoaded(PowerState),
    PowerBrightnessSet(u8),
    PowerBrightnessApply,
    SetPowerProfile(PowerProfile),
    PowerActionRequested(PowerAction),
    ConfirmPowerAction,
    CancelPowerAction,
    PowerActionDone(Result<String, String>),
    /// Tempo sem entrada para escurecer a tela (0 = nunca).
    SetDimAfter(u32),
    /// Tempo sem entrada para bloquear a sessão (0 = nunca).
    SetLockAfter(u32),

    RefreshNetwork,
    NetworkLoaded(NetworkOverview),
    NetworkScan,
    NetworkToggleWifi(bool),
    SelectWifiNetwork(String),
    WifiPasswordChanged(String),
    CancelWifiSelection,
    ConnectWifi,
    DisconnectWifi,
    DisconnectNetworkDevice(String),
    ActivateConnection(String),
    DeactivateConnection(String),
    ForgetConnectionRequested(String),
    ConfirmForgetConnection,
    CancelForgetConnection,
    NetworkActionDone(Result<NetworkOverview, String>),

    RefreshBluetooth,
    BluetoothLoaded(BluetoothState),
    BluetoothRun(BluetoothCommand),
    BluetoothRemoveRequested(String),
    ConfirmBluetoothRemove,
    CancelBluetoothRemove,
    BluetoothActionDone(Result<BluetoothState, String>),

    RefreshDefaults,
    DefaultsLoaded(DefaultsState),
    SetDefaultApp(DefaultRole, String),
    ClearDefaultApp(DefaultRole),
    DefaultsActionDone(Result<DefaultsState, String>),

    RefreshAccount,
    AccountLoaded(AccountState),
    AccountNameChanged(String),
    SaveAccountName,
    AccountNewPasswordChanged(String),
    AccountConfirmPasswordChanged(String),
    SaveAccountPassword,
    AccountNameSaved(Result<AccountState, String>),
    AccountPasswordSaved(Result<(), String>),

    AvatarsLoaded(Vec<AvatarUserEntry>),
    SelectAvatarUser(String),
    AvatarPathChanged(String),
    ApplyUserAvatar,
    ClearUserAvatar,
    AvatarSaved {
        username: String,
        result: Result<Option<PathBuf>, String>,
    },

    AppsLoaded(AppCatalog),
    RefreshApps,
    AppsFilterChanged(String),
    ToggleLaunchpadHidden(String),
    ShowAllLaunchpadApps,

    GreeterBackgroundChanged(String),
    ClearGreeterBackground,
    GreeterBackgroundDim(u8),
    GreeterInputRadius(u8),
    ToggleGreeterClock,
    SetGreeterThemeMode(ThemeMode),
    PreviewGreeter,
    SyncGreeterToSystem,
    GreeterSynced(Result<String, String>),

    ToggleNightLight,
    ToggleNightLightSyncClock,
    NightLightIntensitySet(u8),
    NightLightStartChanged(String),
    NightLightEndChanged(String),
    ApplyNightLightSchedule,
    NightLightTick,

    CheckForUpdates,
    UpdateChecked(Result<UpdateInfo, String>),
    ToggleAutoUpdateCheck,
    InstallUpdate,
    DismissUpdate,
    UpdateProgressPolled,

    /// Soltou um slider: persiste o valor que vinha sendo ajustado.
    Commit,
    Saved(Result<(), String>),
}

pub(crate) struct SettingsApp {
    pub(crate) config: RdeConfig,
    /// Desfoque, opacidade e ruído globais do Pila (0–100%, 10–100% e 0–100%).
    pub(crate) blur_strength_percent: u8,
    pub(crate) blur_opacity_percent: u8,
    pub(crate) blur_noise_percent: u8,
    pila_blur_dirty: bool,
    pub(crate) greeter: GreeterConfig,
    pub(crate) greeter_bg_input: String,
    pub(crate) greeter_sync_status: Option<(bool, String)>,
    pub(crate) nightlight_start_input: String,
    pub(crate) nightlight_end_input: String,
    pub(crate) nightlight_status: Option<(bool, String)>,
    pub(crate) theme: RdeTheme,
    pub(crate) section: Section,
    pub(crate) appearance_tab: AppearanceTab,
    /// Id da janela principal, usado pela barra de título CSD.
    window: Option<window::Id>,
    /// Se a janela está focada (estilo dos botões do Pila).
    pub(crate) window_focused: bool,
    /// Texto da busca de seções exibida na barra de título.
    pub(crate) search: String,
    /// Revisão monotônica das gravações assíncronas (evita gravação antiga
    /// sobrescrever uma mais recente).
    revision: u64,
    /// Há um slider sendo arrastado com valor ainda não persistido.
    draft: bool,
    pub(crate) save_error: Option<String>,

    pub(crate) catalog: Option<AppCatalog>,
    pub(crate) apps_filter: String,

    pub(crate) wallpaper_input: String,
    pub(crate) wallpaper_info: Option<MediaInfo>,
    pub(crate) wallpaper_busy: bool,
    pub(crate) wallpaper_status: Option<(bool, String)>,

    pub(crate) monitors: Vec<Monitor>,
    pub(crate) monitor_drafts: Vec<MonitorDraft>,
    pub(crate) monitors_loaded: bool,
    pub(crate) monitors_busy: bool,
    pub(crate) monitors_status: Option<(bool, String)>,

    pub(crate) audio: Option<AudioState>,
    pub(crate) audio_output_volume: u8,
    pub(crate) audio_output_muted: bool,
    pub(crate) audio_input_volume: u8,
    pub(crate) audio_input_muted: bool,
    pub(crate) audio_status: Option<(bool, String)>,

    pub(crate) power: Option<PowerState>,
    pub(crate) power_brightness: u8,
    pub(crate) power_busy: bool,
    pub(crate) power_confirm: Option<PowerAction>,
    pub(crate) power_status: Option<(bool, String)>,

    pub(crate) network: Option<NetworkOverview>,
    pub(crate) network_busy: bool,
    pub(crate) network_status: Option<(bool, String)>,
    pub(crate) network_selected_ssid: Option<String>,
    pub(crate) network_password: String,
    pub(crate) network_confirm_forget: Option<String>,

    pub(crate) bluetooth: Option<BluetoothState>,
    pub(crate) bluetooth_busy: bool,
    pub(crate) bluetooth_status: Option<(bool, String)>,
    pub(crate) bluetooth_confirm_remove: Option<String>,

    pub(crate) defaults: Option<DefaultsState>,
    pub(crate) defaults_busy: bool,
    pub(crate) defaults_status: Option<(bool, String)>,

    pub(crate) account: Option<AccountState>,
    pub(crate) account_name_input: String,
    pub(crate) account_password: String,
    pub(crate) account_password_confirm: String,
    pub(crate) account_busy: bool,
    pub(crate) account_status: Option<(bool, String)>,

    pub(crate) avatar_users: Vec<AvatarUserEntry>,
    pub(crate) avatar_loaded: bool,
    pub(crate) avatar_selected: Option<String>,
    pub(crate) avatar_input: String,
    pub(crate) avatar_busy: bool,
    pub(crate) avatar_status: Option<(bool, String)>,

    pub(crate) update_checking: bool,
    pub(crate) update_checked: bool,
    pub(crate) update_available: Option<UpdateInfo>,
    pub(crate) update_installing: bool,
    pub(crate) update_progress: Option<UpdateProgress>,
    pub(crate) update_status: Option<(bool, String)>,
}

impl SettingsApp {
    pub(crate) fn boot() -> (Self, Task<Message>) {
        let config = RdeConfig::load();
        let blur_settings = pila_blur::load_global_blur().unwrap_or_else(|err| {
            tracing::warn!(%err, "não foi possível ler o desfoque global do Pila");
            pila_blur::GlobalBlurSettings::default()
        });
        let blur_strength_percent = blur_settings.strength_percent;
        let blur_opacity_percent = blur_settings.opacity_percent;
        let blur_noise_percent = blur_settings.noise_percent;
        let greeter = GreeterConfig::load_user();
        let greeter_bg_input = greeter.background_image.clone().unwrap_or_default();
        let nightlight_start_input = config.night_light.start_time.clone();
        let nightlight_end_input = config.night_light.end_time.clone();
        let theme = RdeTheme::from_tokens(ThemeTokens::load_for(config.theme_mode));
        let wallpaper_info = config
            .wallpaper
            .source
            .as_deref()
            .and_then(|source| wallpaper::probe(Path::new(source)).ok());
        let tasks = Task::batch([
            Task::perform(async { AppCatalog::load_cached() }, Message::AppsLoaded),
            Task::perform(async { monitors::list() }, Message::MonitorsLoaded),
            Task::perform(
                async {
                    audio::snapshot().ok_or_else(|| {
                        "pactl não encontrado (instale pipewire-pulse ou pulseaudio)".to_string()
                    })
                },
                Message::AudioLoaded,
            ),
            window::oldest().map(Message::WindowResolved),
        ]);
        (
            Self {
                config,
                blur_strength_percent,
                blur_opacity_percent,
                blur_noise_percent,
                pila_blur_dirty: false,
                greeter,
                greeter_bg_input,
                greeter_sync_status: None,
                nightlight_start_input,
                nightlight_end_input,
                nightlight_status: None,
                theme,
                section: Section::Appearance,
                appearance_tab: AppearanceTab::Theme,
                window: None,
                window_focused: true,
                search: String::new(),
                revision: 0,
                draft: false,
                save_error: None,
                catalog: None,
                apps_filter: String::new(),
                wallpaper_input: String::new(),
                wallpaper_info,
                wallpaper_busy: false,
                wallpaper_status: None,
                monitors: Vec::new(),
                monitor_drafts: Vec::new(),
                monitors_loaded: false,
                monitors_busy: false,
                monitors_status: None,
                audio: None,
                audio_output_volume: 100,
                audio_output_muted: false,
                audio_input_volume: 80,
                audio_input_muted: false,
                audio_status: None,
                power: None,
                power_brightness: 80,
                power_busy: false,
                power_confirm: None,
                power_status: None,
                network: None,
                network_busy: false,
                network_status: None,
                network_selected_ssid: None,
                network_password: String::new(),
                network_confirm_forget: None,
                bluetooth: None,
                bluetooth_busy: false,
                bluetooth_status: None,
                bluetooth_confirm_remove: None,
                defaults: None,
                defaults_busy: false,
                defaults_status: None,
                account: None,
                account_name_input: String::new(),
                account_password: String::new(),
                account_password_confirm: String::new(),
                account_busy: false,
                account_status: None,
                avatar_users: Vec::new(),
                avatar_loaded: false,
                avatar_selected: None,
                avatar_input: String::new(),
                avatar_busy: false,
                avatar_status: None,
                update_checking: false,
                update_checked: false,
                update_available: None,
                update_installing: false,
                update_progress: None,
                update_status: None,
            },
            tasks,
        )
    }

    fn ensure_avatar_selection(&mut self) {
        let selected_is_valid = self.avatar_selected.as_ref().is_some_and(|username| {
            self.avatar_users
                .iter()
                .any(|entry| &entry.user.username == username)
        });
        if selected_is_valid {
            return;
        }
        let current_username = self
            .account
            .as_ref()
            .map(|account| account.username.clone())
            .filter(|username| {
                self.avatar_users
                    .iter()
                    .any(|entry| &entry.user.username == username)
            });
        self.avatar_selected = current_username.or_else(|| {
            self.avatar_users
                .first()
                .map(|entry| entry.user.username.clone())
        });
    }

    pub(crate) fn current_output_name(&self) -> Option<String> {
        let state = self.audio.as_ref()?;
        state
            .default_output
            .clone()
            .or_else(|| state.outputs.first().map(|device| device.name.clone()))
    }

    pub(crate) fn current_input_name(&self) -> Option<String> {
        let state = self.audio.as_ref()?;
        state
            .default_input
            .clone()
            .or_else(|| state.inputs.first().map(|device| device.name.clone()))
    }

    pub(crate) fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::HeaderBar(action) => {
                let Some(window_id) = self.window else {
                    return Task::none();
                };
                return action.task(window_id);
            }
            Message::WindowResolved(id) => {
                if let Some(id) = id {
                    self.window = Some(id);
                    return window::size(id).map(move |size| Message::WindowResized(id, size));
                }
            }
            Message::WindowResized(id, size) => {
                self.window = Some(id);
                return rde_ui::apply_window_blur(id, size, true);
            }
            Message::WindowFocused(id, focused) => {
                self.window = Some(id);
                self.window_focused = focused;
            }
            Message::SearchChanged(query) => {
                self.search = query;
            }
            Message::SearchSubmit => {
                let section = Section::GROUPS
                    .iter()
                    .flat_map(|(_, sections)| *sections)
                    .copied()
                    .find(|section| section.matches_search(&self.search));
                if let Some(section) = section {
                    return self.update(Message::SelectSection(section));
                }
            }
            Message::SearchClear => {
                self.search.clear();
                return iced::widget::operation::focus(SEARCH_INPUT_ID);
            }
            Message::SelectSection(section) => {
                self.section = section;
                match section {
                    Section::Monitors if !self.monitors_loaded => {
                        return Task::perform(async { monitors::list() }, Message::MonitorsLoaded);
                    }
                    Section::Audio if self.audio.is_none() => {
                        return Task::perform(
                            async {
                                audio::snapshot().ok_or_else(|| {
                                    "pactl não encontrado (instale pipewire-pulse ou pulseaudio)"
                                        .to_string()
                                })
                            },
                            Message::AudioLoaded,
                        );
                    }
                    Section::Power if self.power.is_none() => {
                        return Task::perform(async { power::snapshot() }, Message::PowerLoaded);
                    }
                    Section::Network if self.network.is_none() => {
                        return Task::perform(
                            async { network_platform::overview() },
                            Message::NetworkLoaded,
                        );
                    }
                    Section::Bluetooth if self.bluetooth.is_none() => {
                        return Task::perform(
                            async { bluetooth::snapshot() },
                            Message::BluetoothLoaded,
                        );
                    }
                    Section::Apps if self.catalog.is_none() => {
                        return Task::perform(
                            async { AppCatalog::load_cached() },
                            Message::AppsLoaded,
                        );
                    }
                    Section::DefaultApps if self.defaults.is_none() => {
                        return Task::perform(
                            async { defaults::snapshot() },
                            Message::DefaultsLoaded,
                        );
                    }
                    Section::Account => {
                        let mut tasks: Vec<Task<Message>> = Vec::new();
                        if self.account.is_none() {
                            tasks.push(Task::perform(
                                async { account_platform::snapshot() },
                                Message::AccountLoaded,
                            ));
                        }
                        if !self.avatar_loaded && !self.avatar_busy {
                            self.avatar_busy = true;
                            tasks.push(Task::perform(load_avatar_users(), Message::AvatarsLoaded));
                        }
                        if !tasks.is_empty() {
                            return Task::batch(tasks);
                        }
                    }
                    Section::About
                        if self.config.update.auto_check
                            && !self.update_checked
                            && !self.update_checking
                            && !self.update_installing =>
                    {
                        self.update_checking = true;
                        self.update_status =
                            Some((true, "Verificando atualizações…".to_string()));
                        return Task::perform(
                            async { update_platform::check_for_update() },
                            Message::UpdateChecked,
                        );
                    }
                    _ => {}
                }
            }
            Message::SelectAppearanceTab(tab) => {
                self.appearance_tab = tab;
            }
            Message::SetThemeMode(mode) => {
                if self.config.theme_mode != mode {
                    self.config.theme_mode = mode;
                    // Mesma regra do shell: o arquivo `theme.ron` tem
                    // precedência quando foi personalizado; se ainda for o
                    // tema embutido do outro modo, ele acompanha `theme_mode`.
                    self.theme = RdeTheme::from_tokens(ThemeTokens::load_for(mode));
                    return self.persist();
                }
            }
            Message::DockIconSize(size) => {
                self.config.dock.icon_size = f32::from(size.clamp(36, 54));
                self.draft = true;
            }
            Message::DockMargin(margin) => {
                self.config.dock.margin = f32::from(margin.min(64));
                self.draft = true;
            }
            Message::BlurStrength(percent) => {
                self.blur_strength_percent = percent.clamp(
                    pila_blur::MIN_STRENGTH_PERCENT,
                    pila_blur::MAX_STRENGTH_PERCENT,
                );
                self.pila_blur_dirty = true;
                self.draft = true;
            }
            Message::BlurOpacity(percent) => {
                self.blur_opacity_percent = percent.clamp(
                    pila_blur::MIN_OPACITY_PERCENT,
                    pila_blur::MAX_OPACITY_PERCENT,
                );
                self.theme
                    .set_blur_opacity(f32::from(self.blur_opacity_percent) / 100.0);
                self.pila_blur_dirty = true;
                self.draft = true;
            }
            Message::BlurNoise(percent) => {
                self.blur_noise_percent =
                    percent.clamp(pila_blur::MIN_NOISE_PERCENT, pila_blur::MAX_NOISE_PERCENT);
                self.pila_blur_dirty = true;
                self.draft = true;
            }
            Message::TopBarHeight(height) => {
                self.config.top_bar.height = f32::from(height.clamp(24, 64));
                self.draft = true;
            }
            Message::ToggleDockMagnify => {
                self.config.dock.magnify = !self.config.dock.magnify;
                return self.persist();
            }
            Message::ToggleDockIndicators => {
                self.config.dock.show_running_indicators =
                    !self.config.dock.show_running_indicators;
                return self.persist();
            }
            Message::ToggleShowClock => {
                self.config.top_bar.show_clock = !self.config.top_bar.show_clock;
                return self.persist();
            }
            Message::ToggleShowSeconds => {
                self.config.top_bar.show_seconds = !self.config.top_bar.show_seconds;
                return self.persist();
            }
            Message::ToggleShowBattery => {
                self.config.top_bar.show_battery = !self.config.top_bar.show_battery;
                return self.persist();
            }
            Message::ToggleShowVolume => {
                self.config.top_bar.show_volume = !self.config.top_bar.show_volume;
                return self.persist();
            }
            Message::ToggleShowNetwork => {
                self.config.top_bar.show_network = !self.config.top_bar.show_network;
                return self.persist();
            }
            Message::ToggleShowAutoClick => {
                self.config.autoclick.show_button = !self.config.autoclick.show_button;
                return self.persist();
            }
            Message::ToggleClipboardHistory => {
                self.config.clipboard.show_history = !self.config.clipboard.show_history;
                if !self.config.clipboard.show_history {
                    self.config.clipboard.allow_pinned_storage = false;
                    if let Err(err) = rde_platform::clipboard_history::clear_pins() {
                        self.save_error = Some(err);
                    }
                }
                return self.persist();
            }
            Message::ToggleClipboardAllowPinned => {
                if !self.config.clipboard.show_history {
                    return Task::none();
                }
                self.config.clipboard.allow_pinned_storage =
                    !self.config.clipboard.allow_pinned_storage;
                if !self.config.clipboard.allow_pinned_storage
                    && let Err(err) = rde_platform::clipboard_history::clear_pins()
                {
                    self.save_error = Some(err);
                }
                return self.persist();
            }

            // -- Apps no Launchpad ------------------------------------------
            Message::AppsLoaded(catalog) => {
                self.catalog = Some(catalog);
            }
            Message::RefreshApps => {
                return Task::perform(async { AppCatalog::load_cached() }, Message::AppsLoaded);
            }
            Message::AppsFilterChanged(filter) => {
                self.apps_filter = filter;
            }
            Message::ToggleLaunchpadHidden(id) => {
                let hidden = !self.config.is_app_hidden(&id);
                self.config.set_app_hidden(&id, hidden);
                return self.persist();
            }
            Message::ShowAllLaunchpadApps => {
                if !self.config.hidden_apps.is_empty() {
                    self.config.hidden_apps.clear();
                    return self.persist();
                }
            }

            // -- Papel de parede -------------------------------------------
            Message::WallpaperPathChanged(path) => {
                self.wallpaper_input = path;
                self.wallpaper_status = None;
            }
            Message::ApplyWallpaper => {
                if self.wallpaper_busy {
                    return Task::none();
                }
                let input = self.wallpaper_input.trim().to_string();
                if input.is_empty() {
                    self.wallpaper_status =
                        Some((false, "Informe o caminho de uma imagem ou vídeo.".into()));
                    return Task::none();
                }
                let fit = self.config.wallpaper.fit;
                self.wallpaper_busy = true;
                self.wallpaper_status = Some((true, "Processando e ajustando à tela…".into()));
                return Task::perform(install_wallpaper(input, fit), Message::WallpaperApplied);
            }
            Message::WallpaperApplied(result) => {
                self.wallpaper_busy = false;
                match result {
                    Ok(result) => {
                        self.config.wallpaper.source = Some(result.source);
                        self.config.wallpaper.original_name = Some(result.original_name.clone());
                        self.wallpaper_info = Some(result.info.clone());
                        self.wallpaper_input.clear();
                        let sizes = if result.sizes.is_empty() {
                            "sem monitores detectados (será ajustado ao abrir a sessão)".to_string()
                        } else {
                            result
                                .sizes
                                .iter()
                                .map(|(w, h)| format!("{w}×{h}"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        };
                        self.wallpaper_status = Some((
                            true,
                            format!(
                                "{} aplicado e original guardado (versões: {sizes}).",
                                result.info.kind.label()
                            ),
                        ));
                        let save = self.persist();
                        let restart = Task::perform(
                            async { wallpaper::restart_daemon() },
                            Message::WallpaperDaemon,
                        );
                        return save.chain(restart);
                    }
                    Err(err) => {
                        self.wallpaper_status = Some((false, err));
                    }
                }
            }
            Message::ClearWallpaper => {
                self.config.wallpaper = WallpaperConfig::default();
                self.wallpaper_info = None;
                self.wallpaper_input.clear();
                self.wallpaper_busy = false;
                self.wallpaper_status = Some((
                    true,
                    "Papel de parede personalizado removido. O fundo padrão do Pila volta no próximo login."
                        .into(),
                ));
                let save = self.persist();
                let stop = Task::perform(
                    async {
                        wallpaper::stop_daemon();
                        Ok(())
                    },
                    Message::WallpaperDaemon,
                );
                return save.chain(stop);
            }
            Message::SetWallpaperFit(fit) => {
                if self.config.wallpaper.fit != fit {
                    self.config.wallpaper.fit = fit;
                    self.wallpaper_status = Some((true, "Ajuste atualizado.".into()));
                    let source = self.config.wallpaper.source.clone();
                    let save = self.persist();
                    let regenerate = Task::perform(
                        async move {
                            if let Some(source) = source {
                                wallpaper::prepare_for_screens(Path::new(&source), fit)?;
                            }
                            wallpaper::restart_daemon()
                        },
                        Message::WallpaperDaemon,
                    );
                    return save.chain(regenerate);
                }
            }
            Message::WallpaperDaemon(result) => {
                if let Err(err) = result {
                    self.wallpaper_status = Some((false, err));
                }
            }

            // -- Monitores --------------------------------------------------
            Message::RefreshMonitors => {
                if !self.monitors_busy {
                    return Task::perform(async { monitors::list() }, Message::MonitorsLoaded);
                }
            }
            Message::MonitorsLoaded(result) => {
                self.monitors_loaded = true;
                match result {
                    Ok(monitors) => {
                        self.monitor_drafts =
                            monitors.iter().map(MonitorDraft::from_monitor).collect();
                        self.monitors = monitors;
                        if self.monitors_status.as_ref().is_some_and(|(ok, _)| !ok) {
                            self.monitors_status = None;
                        }
                    }
                    Err(err) => self.monitors_status = Some((false, err)),
                }
            }
            Message::ToggleMonitorEnabled(index) => {
                if let Some(draft) = self.monitor_drafts.get_mut(index) {
                    draft.enabled = !draft.enabled;
                }
            }
            Message::SetMonitorResolution {
                index,
                width,
                height,
            } => {
                if let Some(draft) = self.monitor_drafts.get_mut(index) {
                    draft.width = width;
                    draft.height = height;
                    if let Some(monitor) = self.monitors.get(index) {
                        let refreshes = monitor.refreshes_for(width, height);
                        if !refreshes.contains(&draft.refresh_mhz)
                            && let Some(&refresh) = refreshes.first()
                        {
                            draft.refresh_mhz = refresh;
                        }
                    }
                }
            }
            Message::SetMonitorRefresh { index, refresh_mhz } => {
                if let Some(draft) = self.monitor_drafts.get_mut(index) {
                    draft.refresh_mhz = refresh_mhz;
                }
            }
            Message::ApplyMonitors => {
                if self.monitors_busy {
                    return Task::none();
                }
                if self.monitors.is_empty() {
                    self.monitors_status = Some((
                        false,
                        "Nenhum monitor encontrado (o compositor não oferece wlr-output-management?)."
                            .into(),
                    ));
                    return Task::none();
                }
                let settings: Vec<MonitorSetting> = self
                    .monitors
                    .iter()
                    .zip(&self.monitor_drafts)
                    .map(|(monitor, draft)| MonitorSetting {
                        name: monitor.name.clone(),
                        enabled: draft.enabled,
                        mode: Some((draft.width, draft.height, draft.refresh_mhz)),
                    })
                    .collect();
                self.monitors_busy = true;
                self.monitors_status = Some((true, "Aplicando configuração dos monitores…".into()));
                return Task::perform(
                    async move { monitors::apply(&settings) },
                    Message::MonitorsApplied,
                );
            }
            Message::MonitorsApplied(result) => {
                self.monitors_busy = false;
                match result {
                    Ok(()) => {
                        self.monitors_status =
                            Some((true, "Configuração dos monitores aplicada.".into()));
                        let refresh =
                            Task::perform(async { monitors::list() }, Message::MonitorsLoaded);
                        // Se há papel de parede personalizado, ele é redimensionado
                        // para a nova resolução do monitor a partir do original.
                        let wallpaper = Task::perform(
                            async {
                                if rde_core::RdeConfig::load().wallpaper.source.is_some() {
                                    wallpaper::restart_daemon()
                                } else {
                                    Ok(())
                                }
                            },
                            Message::WallpaperDaemon,
                        );
                        return Task::batch([refresh, wallpaper]);
                    }
                    Err(err) => self.monitors_status = Some((false, err)),
                }
            }

            // -- Áudio ------------------------------------------------------
            Message::RefreshAudio => {
                return Task::perform(
                    async {
                        audio::snapshot().ok_or_else(|| {
                            "pactl não encontrado (instale pipewire-pulse ou pulseaudio)"
                                .to_string()
                        })
                    },
                    Message::AudioLoaded,
                );
            }
            Message::AudioLoaded(result) => match result {
                Ok(state) => {
                    if let Some(device) = state.selected_output() {
                        self.audio_output_volume = device.volume;
                        self.audio_output_muted = device.muted;
                    }
                    if let Some(device) = state.selected_input() {
                        self.audio_input_volume = device.volume;
                        self.audio_input_muted = device.muted;
                    }
                    self.audio = Some(state);
                    self.audio_status = None;
                }
                Err(err) => {
                    self.audio = None;
                    self.audio_status = Some((false, err));
                }
            },
            Message::SelectOutput(name) => {
                if let Some(state) = self.audio.as_mut() {
                    state.default_output = Some(name.clone());
                    for device in &mut state.outputs {
                        device.is_default = device.name == name;
                        if device.is_default {
                            self.audio_output_volume = device.volume;
                            self.audio_output_muted = device.muted;
                        }
                    }
                }
                let device = name.clone();
                return Task::perform(
                    async move { audio::set_default_output(&device) },
                    Message::AudioActionDone,
                );
            }
            Message::SelectInput(name) => {
                if let Some(state) = self.audio.as_mut() {
                    state.default_input = Some(name.clone());
                    for device in &mut state.inputs {
                        device.is_default = device.name == name;
                        if device.is_default {
                            self.audio_input_volume = device.volume;
                            self.audio_input_muted = device.muted;
                        }
                    }
                }
                let device = name.clone();
                return Task::perform(
                    async move { audio::set_default_input(&device) },
                    Message::AudioActionDone,
                );
            }
            Message::OutputVolumeSet(volume) => {
                self.audio_output_volume = volume.min(150);
                if volume > 0 {
                    self.audio_output_muted = false;
                }
                if let Some(name) = self.current_output_name()
                    && let Some(state) = self.audio.as_mut()
                    && let Some(device) = state.outputs.iter_mut().find(|d| d.name == name)
                {
                    device.volume = self.audio_output_volume;
                    device.muted = self.audio_output_muted;
                }
            }
            Message::OutputVolumeApply => {
                if let Some(name) = self.current_output_name() {
                    let volume = self.audio_output_volume;
                    let muted = self.audio_output_muted;
                    return Task::perform(
                        async move {
                            audio::set_output_volume(&name, volume)?;
                            audio::set_output_mute(&name, muted)
                        },
                        Message::AudioActionDone,
                    );
                }
            }
            Message::ToggleOutputMute => {
                self.audio_output_muted = !self.audio_output_muted;
                if let Some(name) = self.current_output_name() {
                    let muted = self.audio_output_muted;
                    if let Some(state) = self.audio.as_mut()
                        && let Some(device) = state.outputs.iter_mut().find(|d| d.name == name)
                    {
                        device.muted = muted;
                    }
                    return Task::perform(
                        async move { audio::set_output_mute(&name, muted) },
                        Message::AudioActionDone,
                    );
                }
            }
            Message::InputVolumeSet(volume) => {
                self.audio_input_volume = volume.min(150);
                if volume > 0 {
                    self.audio_input_muted = false;
                }
                if let Some(name) = self.current_input_name()
                    && let Some(state) = self.audio.as_mut()
                    && let Some(device) = state.inputs.iter_mut().find(|d| d.name == name)
                {
                    device.volume = self.audio_input_volume;
                    device.muted = self.audio_input_muted;
                }
            }
            Message::InputVolumeApply => {
                if let Some(name) = self.current_input_name() {
                    let volume = self.audio_input_volume;
                    let muted = self.audio_input_muted;
                    return Task::perform(
                        async move {
                            audio::set_input_volume(&name, volume)?;
                            audio::set_input_mute(&name, muted)
                        },
                        Message::AudioActionDone,
                    );
                }
            }
            Message::ToggleInputMute => {
                self.audio_input_muted = !self.audio_input_muted;
                if let Some(name) = self.current_input_name() {
                    let muted = self.audio_input_muted;
                    if let Some(state) = self.audio.as_mut()
                        && let Some(device) = state.inputs.iter_mut().find(|d| d.name == name)
                    {
                        device.muted = muted;
                    }
                    return Task::perform(
                        async move { audio::set_input_mute(&name, muted) },
                        Message::AudioActionDone,
                    );
                }
            }
            Message::AudioActionDone(result) => match result {
                Ok(()) => self.audio_status = None,
                Err(err) => self.audio_status = Some((false, err)),
            },

            // -- Energia ----------------------------------------------------
            Message::RefreshPower => {
                if self.power_busy {
                    return Task::none();
                }
                self.power_busy = true;
                return Task::perform(async { power::snapshot() }, Message::PowerLoaded);
            }
            Message::PowerLoaded(state) => {
                self.power_brightness = state.brightness.unwrap_or(self.power_brightness);
                self.power = Some(state);
                self.power_busy = false;
                self.power_confirm = None;
            }
            Message::PowerBrightnessSet(percent) => {
                self.power_brightness = percent.min(100);
                if let Some(state) = self.power.as_mut() {
                    state.brightness = Some(self.power_brightness);
                }
            }
            Message::PowerBrightnessApply => {
                if self.power_busy {
                    return Task::none();
                }
                let percent = self.power_brightness;
                self.power_busy = true;
                self.power_status = Some((true, "Aplicando brilho…".into()));
                return Task::perform(
                    async move {
                        power::set_brightness(percent)?;
                        Ok(format!("Brilho ajustado para {percent}%."))
                    },
                    Message::PowerActionDone,
                );
            }
            Message::SetPowerProfile(profile) => {
                if self.power_busy {
                    return Task::none();
                }
                self.power_busy = true;
                self.power_status = Some((true, "Alterando perfil de energia…".into()));
                return Task::perform(
                    async move {
                        power::set_profile(profile)?;
                        Ok(format!(
                            "Perfil de energia alterado para {}.",
                            profile.label()
                        ))
                    },
                    Message::PowerActionDone,
                );
            }
            Message::SetDimAfter(secs) => {
                let secs = secs.min(MAX_SCREEN_TIMEOUT_SECS);
                if self.config.screen.dim_after_secs != secs {
                    self.config.screen.dim_after_secs = secs;
                    return self.persist();
                }
            }
            Message::SetLockAfter(secs) => {
                let secs = secs.min(MAX_SCREEN_TIMEOUT_SECS);
                if self.config.screen.lock_after_secs != secs {
                    self.config.screen.lock_after_secs = secs;
                    return self.persist();
                }
            }
            Message::PowerActionRequested(action) => {
                if self.power_busy {
                    return Task::none();
                }
                if action.requires_confirmation() {
                    self.power_confirm = Some(action);
                    self.power_status = None;
                    return Task::none();
                }
                self.power_busy = true;
                self.power_status = Some((true, format!("Executando: {}…", action.label())));
                return Task::perform(
                    async move { power::perform_action(action) },
                    Message::PowerActionDone,
                );
            }
            Message::ConfirmPowerAction => {
                let Some(action) = self.power_confirm.take() else {
                    return Task::none();
                };
                if self.power_busy {
                    return Task::none();
                }
                self.power_busy = true;
                self.power_status = Some((true, format!("Executando: {}…", action.label())));
                return Task::perform(
                    async move { power::perform_action(action) },
                    Message::PowerActionDone,
                );
            }
            Message::CancelPowerAction => {
                self.power_confirm = None;
            }
            Message::PowerActionDone(result) => {
                self.power_busy = false;
                match result {
                    Ok(message) => {
                        self.power_status = Some((true, message));
                        return Task::perform(async { power::snapshot() }, Message::PowerLoaded);
                    }
                    Err(err) => self.power_status = Some((false, err)),
                }
            }

            // -- Rede e Wi-Fi -----------------------------------------------
            Message::RefreshNetwork => {
                if self.network_busy {
                    return Task::none();
                }
                self.network_busy = true;
                self.network_status = None;
                return Task::perform(
                    async { network_platform::overview() },
                    Message::NetworkLoaded,
                );
            }
            Message::NetworkLoaded(state) => {
                self.network = Some(state);
                self.network_busy = false;
                self.network_confirm_forget = None;
            }
            Message::NetworkScan => {
                if self.network_busy {
                    return Task::none();
                }
                self.network_busy = true;
                self.network_status = Some((true, "Procurando redes Wi-Fi próximas…".into()));
                return Task::perform(
                    async { Ok(network_platform::scan_wifi()) },
                    Message::NetworkActionDone,
                );
            }
            Message::NetworkToggleWifi(enabled) => {
                if self.network_busy {
                    return Task::none();
                }
                self.network_busy = true;
                self.network_status = Some((
                    true,
                    if enabled {
                        "Ligando o rádio Wi-Fi…"
                    } else {
                        "Desligando o rádio Wi-Fi…"
                    }
                    .into(),
                ));
                return Task::perform(
                    async move { network_platform::set_wifi_enabled(enabled) },
                    Message::NetworkActionDone,
                );
            }
            Message::SelectWifiNetwork(ssid) => {
                self.network_selected_ssid = Some(ssid);
                self.network_password.clear();
                self.network_status = None;
            }
            Message::WifiPasswordChanged(password) => {
                self.network_password = password;
            }
            Message::CancelWifiSelection => {
                self.network_selected_ssid = None;
                self.network_password.clear();
            }
            Message::ConnectWifi => {
                if self.network_busy {
                    return Task::none();
                }
                let Some(ssid) = self.network_selected_ssid.clone() else {
                    self.network_status =
                        Some((false, "Selecione uma rede Wi-Fi primeiro.".into()));
                    return Task::none();
                };
                let password = if self.network_password.is_empty() {
                    None
                } else {
                    Some(self.network_password.clone())
                };
                self.network_password.clear();
                self.network_busy = true;
                self.network_status = Some((true, format!("Conectando a {ssid}…")));
                return Task::perform(
                    async move { network_platform::connect_wifi(&ssid, password.as_deref()) },
                    Message::NetworkActionDone,
                );
            }
            Message::DisconnectWifi => {
                if self.network_busy {
                    return Task::none();
                }
                self.network_busy = true;
                self.network_status = Some((true, "Desconectando o Wi-Fi…".into()));
                return Task::perform(
                    async { network_platform::disconnect_wifi() },
                    Message::NetworkActionDone,
                );
            }
            Message::DisconnectNetworkDevice(device) => {
                if self.network_busy {
                    return Task::none();
                }
                self.network_busy = true;
                self.network_status =
                    Some((true, format!("Desconectando o dispositivo {device}…")));
                return Task::perform(
                    async move { network_platform::disconnect_device(&device) },
                    Message::NetworkActionDone,
                );
            }
            Message::ActivateConnection(name) => {
                if self.network_busy {
                    return Task::none();
                }
                self.network_busy = true;
                self.network_status = Some((true, format!("Ativando a conexão {name}…")));
                return Task::perform(
                    async move { network_platform::activate_connection(&name) },
                    Message::NetworkActionDone,
                );
            }
            Message::DeactivateConnection(name) => {
                if self.network_busy {
                    return Task::none();
                }
                self.network_busy = true;
                self.network_status = Some((true, format!("Desativando a conexão {name}…")));
                return Task::perform(
                    async move { network_platform::deactivate_connection(&name) },
                    Message::NetworkActionDone,
                );
            }
            Message::ForgetConnectionRequested(name) => {
                self.network_confirm_forget = Some(name);
                self.network_status = None;
            }
            Message::ConfirmForgetConnection => {
                let Some(name) = self.network_confirm_forget.take() else {
                    return Task::none();
                };
                if self.network_busy {
                    return Task::none();
                }
                self.network_busy = true;
                self.network_status = Some((true, format!("Removendo a conexão salva {name}…")));
                return Task::perform(
                    async move { network_platform::delete_connection(&name) },
                    Message::NetworkActionDone,
                );
            }
            Message::CancelForgetConnection => {
                self.network_confirm_forget = None;
            }
            Message::NetworkActionDone(result) => {
                self.network_busy = false;
                match result {
                    Ok(state) => {
                        self.network = Some(state);
                        self.network_status = None;
                        self.network_confirm_forget = None;
                    }
                    Err(err) => self.network_status = Some((false, err)),
                }
            }

            // -- Bluetooth --------------------------------------------------
            Message::RefreshBluetooth => {
                if self.bluetooth_busy {
                    return Task::none();
                }
                self.bluetooth_busy = true;
                self.bluetooth_status = None;
                return Task::perform(async { bluetooth::snapshot() }, Message::BluetoothLoaded);
            }
            Message::BluetoothLoaded(state) => {
                self.bluetooth = Some(state);
                self.bluetooth_busy = false;
                self.bluetooth_confirm_remove = None;
            }
            Message::BluetoothRun(command) => {
                if self.bluetooth_busy {
                    return Task::none();
                }
                self.bluetooth_busy = true;
                self.bluetooth_status = Some((true, command.busy_label().into()));
                return Task::perform(run_bluetooth_command(command), Message::BluetoothActionDone);
            }
            Message::BluetoothRemoveRequested(address) => {
                self.bluetooth_confirm_remove = Some(address);
                self.bluetooth_status = None;
            }
            Message::ConfirmBluetoothRemove => {
                let Some(address) = self.bluetooth_confirm_remove.take() else {
                    return Task::none();
                };
                if self.bluetooth_busy {
                    return Task::none();
                }
                self.bluetooth_busy = true;
                self.bluetooth_status = Some((true, "Removendo dispositivo Bluetooth…".into()));
                return Task::perform(
                    run_bluetooth_command(BluetoothCommand::Remove(address)),
                    Message::BluetoothActionDone,
                );
            }
            Message::CancelBluetoothRemove => {
                self.bluetooth_confirm_remove = None;
            }
            Message::BluetoothActionDone(result) => {
                self.bluetooth_busy = false;
                match result {
                    Ok(state) => {
                        self.bluetooth = Some(state);
                        self.bluetooth_status = None;
                        self.bluetooth_confirm_remove = None;
                    }
                    Err(err) => self.bluetooth_status = Some((false, err)),
                }
            }

            // -- Aplicativos padrão -----------------------------------------
            Message::RefreshDefaults => {
                if self.defaults_busy {
                    return Task::none();
                }
                self.defaults_busy = true;
                self.defaults_status = None;
                return Task::perform(async { defaults::snapshot() }, Message::DefaultsLoaded);
            }
            Message::DefaultsLoaded(state) => {
                self.defaults = Some(state);
                self.defaults_busy = false;
            }
            Message::SetDefaultApp(role, app_id) => {
                if self.defaults_busy {
                    return Task::none();
                }
                self.defaults_busy = true;
                self.defaults_status = Some((true, format!("Definindo {}…", role.label())));
                return Task::perform(
                    async move { defaults::set_default(role, &app_id) },
                    Message::DefaultsActionDone,
                );
            }
            Message::ClearDefaultApp(role) => {
                if self.defaults_busy {
                    return Task::none();
                }
                self.defaults_busy = true;
                self.defaults_status = Some((
                    true,
                    format!("Removendo associação personalizada de {}…", role.label()),
                ));
                return Task::perform(
                    async move { defaults::clear_default(role) },
                    Message::DefaultsActionDone,
                );
            }
            Message::DefaultsActionDone(result) => {
                self.defaults_busy = false;
                match result {
                    Ok(state) => {
                        self.defaults = Some(state);
                        self.defaults_status = Some((true, "Aplicativo padrão atualizado.".into()));
                    }
                    Err(err) => self.defaults_status = Some((false, err)),
                }
            }

            // -- Conta e usuário --------------------------------------------
            Message::RefreshAccount => {
                let mut tasks: Vec<Task<Message>> = Vec::new();
                if !self.account_busy {
                    self.account_busy = true;
                    self.account_status = None;
                    tasks.push(Task::perform(
                        async { account_platform::snapshot() },
                        Message::AccountLoaded,
                    ));
                }
                if !self.avatar_busy {
                    self.avatar_busy = true;
                    self.avatar_status = None;
                    tasks.push(Task::perform(load_avatar_users(), Message::AvatarsLoaded));
                }
                if tasks.is_empty() {
                    return Task::none();
                }
                return Task::batch(tasks);
            }
            Message::AccountLoaded(state) => {
                self.account_name_input = state.full_name.clone();
                self.account = Some(state);
                self.account_busy = false;
                self.ensure_avatar_selection();
            }
            Message::AccountNameChanged(name) => {
                self.account_name_input = name;
            }
            Message::SaveAccountName => {
                if self.account_busy {
                    return Task::none();
                }
                let name = self.account_name_input.trim().to_string();
                self.account_busy = true;
                self.account_status = Some((true, "Salvando nome completo…".into()));
                return Task::perform(
                    async move { account_platform::set_full_name(&name) },
                    Message::AccountNameSaved,
                );
            }
            Message::AccountNameSaved(result) => {
                self.account_busy = false;
                match result {
                    Ok(state) => {
                        self.account_name_input = state.full_name.clone();
                        self.account = Some(state);
                        self.account_status = Some((true, "Nome completo atualizado.".into()));
                    }
                    Err(err) => self.account_status = Some((false, err)),
                }
            }
            Message::AccountNewPasswordChanged(password) => {
                self.account_password = password;
            }
            Message::AccountConfirmPasswordChanged(password) => {
                self.account_password_confirm = password;
            }
            Message::SaveAccountPassword => {
                if self.account_busy {
                    return Task::none();
                }
                let password = std::mem::take(&mut self.account_password);
                let confirm = std::mem::take(&mut self.account_password_confirm);
                if password != confirm {
                    self.account_status =
                        Some((false, "A nova senha e a confirmação não coincidem.".into()));
                    return Task::none();
                }
                if password.is_empty() {
                    self.account_status = Some((false, "Informe a nova senha.".into()));
                    return Task::none();
                }
                self.account_busy = true;
                self.account_status = Some((true, "Alterando senha…".into()));
                return Task::perform(
                    async move { account_platform::change_password(&password) },
                    Message::AccountPasswordSaved,
                );
            }
            Message::AccountPasswordSaved(result) => {
                self.account_busy = false;
                match result {
                    Ok(()) => {
                        self.account_status = Some((true, "Senha alterada com sucesso.".into()))
                    }
                    Err(err) => self.account_status = Some((false, err)),
                }
            }

            // -- Ícones de perfil dos usuários ------------------------------
            Message::AvatarsLoaded(entries) => {
                self.avatar_users = entries;
                self.avatar_loaded = true;
                self.avatar_busy = false;
                self.ensure_avatar_selection();
            }
            Message::SelectAvatarUser(username) => {
                if self.avatar_selected.as_deref() != Some(username.as_str()) {
                    self.avatar_selected = Some(username);
                    self.avatar_input.clear();
                    self.avatar_status = None;
                }
            }
            Message::AvatarPathChanged(path) => {
                self.avatar_input = path;
                self.avatar_status = None;
            }
            Message::ApplyUserAvatar => {
                if self.avatar_busy {
                    return Task::none();
                }
                let Some(username) = self.avatar_selected.clone() else {
                    self.avatar_status = Some((false, "Selecione um usuário do sistema.".into()));
                    return Task::none();
                };
                let input = self.avatar_input.trim().to_string();
                if input.is_empty() {
                    self.avatar_status = Some((
                        false,
                        "Informe o caminho de uma imagem para o ícone de perfil.".into(),
                    ));
                    return Task::none();
                }
                self.avatar_busy = true;
                self.avatar_status =
                    Some((true, "Preparando e aplicando o ícone de perfil…".into()));
                let source = PathBuf::from(input);
                let username_for_task = username.clone();
                return Task::perform(
                    async move { avatar::set_user_avatar(&username_for_task, &source).map(Some) },
                    move |result| Message::AvatarSaved { username, result },
                );
            }
            Message::ClearUserAvatar => {
                if self.avatar_busy {
                    return Task::none();
                }
                let Some(username) = self.avatar_selected.clone() else {
                    self.avatar_status = Some((false, "Selecione um usuário do sistema.".into()));
                    return Task::none();
                };
                self.avatar_busy = true;
                self.avatar_status = Some((true, "Removendo o ícone de perfil…".into()));
                let username_for_task = username.clone();
                return Task::perform(
                    async move {
                        avatar::clear_user_avatar(&username_for_task)?;
                        Ok(None)
                    },
                    move |result| Message::AvatarSaved { username, result },
                );
            }
            Message::AvatarSaved { username, result } => {
                self.avatar_busy = false;
                match result {
                    Ok(path) => {
                        if let Some(entry) = self
                            .avatar_users
                            .iter_mut()
                            .find(|entry| entry.user.username == username)
                        {
                            entry.avatar_handle = path.as_deref().and_then(avatar_handle_from_path);
                            entry.avatar_path = path.clone();
                        }
                        self.avatar_input.clear();
                        self.avatar_status = Some((
                            true,
                            if path.is_some() {
                                "Ícone de perfil atualizado e salvo em /etc/rde/avatars/.".into()
                            } else {
                                "Ícone personalizado removido; a inicial do nome volta a ser exibida."
                                    .into()
                            },
                        ));
                    }
                    Err(err) => self.avatar_status = Some((false, err)),
                }
            }

            // -- Tela de login ---------------------------------------------
            Message::GreeterBackgroundChanged(path) => {
                self.greeter_bg_input = path.clone();
                let trimmed = path.trim();
                self.greeter.background_image = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                };
                self.greeter_sync_status = None;
                return self.persist_greeter();
            }
            Message::ClearGreeterBackground => {
                self.greeter_bg_input.clear();
                self.greeter.background_image = None;
                self.greeter_sync_status = None;
                return self.persist_greeter();
            }
            Message::GreeterBackgroundDim(percent) => {
                self.greeter.background_dim = f32::from(percent.min(85)) / 100.0;
                self.draft = true;
            }
            Message::GreeterInputRadius(radius) => {
                self.greeter.input_radius = f32::from(radius.clamp(6, 28));
                self.draft = true;
            }
            Message::ToggleGreeterClock => {
                self.greeter.show_clock = !self.greeter.show_clock;
                self.greeter_sync_status = None;
                return self.persist_greeter();
            }
            Message::SetGreeterThemeMode(mode) => {
                if self.greeter.theme_mode != mode {
                    self.greeter.theme_mode = mode;
                    self.greeter_sync_status = None;
                    return self.persist_greeter();
                }
            }
            Message::PreviewGreeter => {
                let cmd = preview_greeter_command();
                match rde_core::spawn_detached(cmd) {
                    Ok(()) => {
                        self.greeter_sync_status = Some((
                            true,
                            "Pré-visualização aberta. Pressione Esc na tela de login para fechar."
                                .into(),
                        ));
                    }
                    Err(err) => {
                        self.greeter_sync_status =
                            Some((false, format!("Não foi possível abrir o preview: {err}")));
                    }
                }
            }
            Message::SyncGreeterToSystem => {
                let greeter = self.greeter.clone();
                self.greeter_sync_status =
                    Some((true, "Aplicando configuração do sistema…".into()));
                return Task::perform(sync_greeter_system(greeter), Message::GreeterSynced);
            }
            Message::GreeterSynced(result) => match result {
                Ok(msg) => self.greeter_sync_status = Some((true, msg)),
                Err(err) => self.greeter_sync_status = Some((false, err)),
            },

            // -- Acessibilidade: modo luz laranja ---------------------------
            Message::ToggleNightLight => {
                self.config.night_light.enabled = !self.config.night_light.enabled;
                self.nightlight_status = None;
                return self.persist();
            }
            Message::ToggleNightLightSyncClock => {
                self.config.night_light.sync_clock = !self.config.night_light.sync_clock;
                self.nightlight_status = None;
                return self.persist();
            }
            Message::NightLightIntensitySet(intensity) => {
                self.config.night_light.temperature_k = temperature_from_intensity(intensity);
                self.draft = true;
            }
            Message::NightLightStartChanged(value) => {
                self.nightlight_start_input = value;
                self.nightlight_status = None;
            }
            Message::NightLightEndChanged(value) => {
                self.nightlight_end_input = value;
                self.nightlight_status = None;
            }
            Message::ApplyNightLightSchedule => {
                match validate_night_light_schedule(
                    &self.nightlight_start_input,
                    &self.nightlight_end_input,
                ) {
                    Ok((start, end, feedback)) => {
                        self.config.night_light.start_time = start.clone();
                        self.config.night_light.end_time = end.clone();
                        self.nightlight_start_input = start;
                        self.nightlight_end_input = end;
                        self.nightlight_status = Some((true, feedback));
                        return self.persist();
                    }
                    Err(err) => {
                        self.nightlight_status = Some((false, err));
                    }
                }
            }
            Message::NightLightTick => {}

            // -- Atualizações do sistema -----------------------------------
            Message::CheckForUpdates => {
                if self.update_checking || self.update_installing {
                    return Task::none();
                }
                self.update_checking = true;
                self.update_status = Some((true, "Verificando atualizações…".to_string()));
                return Task::perform(
                    async { update_platform::check_for_update() },
                    Message::UpdateChecked,
                );
            }
            Message::UpdateChecked(result) => {
                self.update_checking = false;
                self.update_checked = true;
                match result {
                    Ok(info) if info.available => {
                        self.update_available = Some(info);
                        self.update_status = None;
                    }
                    Ok(info) => {
                        self.update_available = None;
                        let rpila = info
                            .rpila_current_short()
                            .map(|commit| format!(" e rpila ({commit})"))
                            .unwrap_or_default();
                        self.update_status = Some((
                            true,
                            format!(
                                "Você está usando as versões mais recentes (RocketDesktop {}{rpila}).",
                                info.current_short()
                            ),
                        ));
                    }
                    Err(err) => {
                        self.update_available = None;
                        self.update_status = Some((
                            false,
                            format!("Não foi possível verificar atualizações: {err}"),
                        ));
                    }
                }
            }
            Message::ToggleAutoUpdateCheck => {
                self.config.update.auto_check = !self.config.update.auto_check;
                self.update_status = None;
                return self.persist();
            }
            Message::InstallUpdate => {
                if self.update_installing {
                    return Task::none();
                }
                let Some(info) = self.update_available.clone() else {
                    self.update_status = Some((
                        false,
                        "Nenhuma atualização disponível para instalar.".to_string(),
                    ));
                    return Task::none();
                };
                rde_core::append_log("settings", "usuário solicitou instalação da atualização");
                match update_platform::start_update_install(info, false) {
                    Ok(()) => {
                        self.update_installing = true;
                        self.update_available = None;
                        self.update_progress = update_platform::read_progress();
                        self.update_status =
                            Some((true, "Iniciando atualização…".to_string()));
                    }
                    Err(err) => {
                        rde_core::append_log(
                            "settings",
                            &format!("não foi possível iniciar a atualização: {err}"),
                        );
                        self.update_status = Some((false, err));
                    }
                }
            }
            Message::DismissUpdate => {
                self.update_available = None;
                self.update_status = Some((true, "Atualização adiada.".to_string()));
            }
            Message::UpdateProgressPolled => {
                let Some(progress) =
                    update_platform::recover_stale_update().or_else(update_platform::read_progress)
                else {
                    return Task::none();
                };
                self.update_progress = Some(progress.clone());
                if progress.stage.is_finished() {
                    self.update_installing = false;
                    self.update_checked = true;
                    match progress.stage {
                        UpdateStage::Done => {
                            self.update_status = Some((true, progress.message.clone()));
                        }
                        UpdateStage::Failed => {
                            let message = progress
                                .error
                                .clone()
                                .filter(|value| !value.trim().is_empty())
                                .unwrap_or_else(|| progress.message.clone());
                            self.update_status = Some((false, message));
                        }
                        _ => {}
                    }
                } else {
                    self.update_status = Some((true, progress.message.clone()));
                }
            }

            Message::Commit => {
                if self.draft {
                    self.draft = false;
                    return Task::batch([self.persist(), self.persist_greeter()]);
                }
            }
            Message::Saved(result) => match result {
                Ok(()) => self.save_error = None,
                Err(err) => {
                    tracing::warn!(%err, "não foi possível salvar as configurações");
                    self.save_error = Some(err);
                }
            },
        }
        Task::none()
    }

    fn persist(&mut self) -> Task<Message> {
        self.revision += 1;
        let revision = self.revision;
        let config = self.config.clone();
        let mut tasks = vec![Task::perform(save_config(config, revision), Message::Saved)];
        if self.pila_blur_dirty {
            self.pila_blur_dirty = false;
            let settings = pila_blur::GlobalBlurSettings {
                strength_percent: self.blur_strength_percent,
                opacity_percent: self.blur_opacity_percent,
                noise_percent: self.blur_noise_percent,
            };
            tasks.push(Task::perform(
                async move { pila_blur::save_global_blur_revision(settings, revision) },
                Message::Saved,
            ));
        }
        Task::batch(tasks)
    }

    fn persist_greeter(&self) -> Task<Message> {
        let greeter = self.greeter.clone();
        Task::perform(save_greeter_config(greeter), Message::Saved)
    }

    fn subscription(&self) -> iced::Subscription<Message> {
        let opened = window::open_events().map(|id| Message::WindowResolved(Some(id)));
        let resize = window::resize_events().map(|(id, size)| Message::WindowResized(id, size));
        let focus = iced::event::listen_with(|event, _status, id| match event {
            iced::Event::Window(window::Event::Focused) => Some(Message::WindowFocused(id, true)),
            iced::Event::Window(window::Event::Unfocused) => {
                Some(Message::WindowFocused(id, false))
            }
            _ => None,
        });
        let mut subscriptions = vec![opened, resize, focus];
        if matches!(self.section, Section::Accessibility) {
            subscriptions.push(iced::Subscription::run(watch_night_light_clock));
        }
        if self.update_installing {
            subscriptions.push(
                iced::time::every(Duration::from_millis(400))
                    .map(|_| Message::UpdateProgressPolled),
            );
        }
        iced::Subscription::batch(subscriptions)
    }
}

fn watch_night_light_clock() -> impl iced::futures::Stream<Item = Message> {
    use iced::futures::StreamExt;
    rde_platform::clock::clock_watch(false).map(|()| Message::NightLightTick)
}

/// Valida os horários digitados, normaliza para `HH:MM` e devolve também o
/// texto de confirmação (incluindo virada de meia-noite e janela de 24 h).
fn validate_night_light_schedule(
    start_input: &str,
    end_input: &str,
) -> Result<(String, String, String), String> {
    let start = parse_hhmm(start_input);
    let end = parse_hhmm(end_input);
    let (Some(start), Some(end)) = (start, end) else {
        let mut invalid = Vec::new();
        if start.is_none() {
            invalid.push("início");
        }
        if end.is_none() {
            invalid.push("término");
        }
        return Err(format!(
            "Horário inválido ({}). Use HH:MM, por exemplo 19:00 (horas de 00 a 23 e minutos de 00 a 59).",
            invalid.join(" e ")
        ));
    };
    let start_text = format_hhmm(start);
    let end_text = format_hhmm(end);
    let feedback = if start == end {
        format!(
            "Horários salvos: luz laranja ativa o dia todo (início e fim iguais, {start_text})."
        )
    } else if start < end {
        format!("Horários salvos: luz laranja ativa das {start_text} às {end_text}.")
    } else {
        format!(
            "Horários salvos: luz laranja ativa das {start_text} às {end_text} (atravessa a meia-noite)."
        )
    };
    Ok((start_text, end_text, feedback))
}

async fn run_bluetooth_command(command: BluetoothCommand) -> Result<BluetoothState, String> {
    match command {
        BluetoothCommand::TogglePower(powered) => bluetooth::set_powered(powered),
        BluetoothCommand::SetDiscoverable(enabled) => bluetooth::set_discoverable(enabled),
        BluetoothCommand::SetPairable(enabled) => bluetooth::set_pairable(enabled),
        BluetoothCommand::Scan => bluetooth::scan(),
        BluetoothCommand::Pair(address) => bluetooth::pair(&address),
        BluetoothCommand::Connect(address) => bluetooth::connect(&address),
        BluetoothCommand::Disconnect(address) => bluetooth::disconnect(&address),
        BluetoothCommand::SetTrusted(address, trusted) => bluetooth::set_trusted(&address, trusted),
        BluetoothCommand::Remove(address) => bluetooth::remove(&address),
    }
}

async fn install_wallpaper(
    input: String,
    fit: WallpaperFit,
) -> Result<WallpaperApplyResult, String> {
    let installed = wallpaper::install(Path::new(&input))?;
    let derived = wallpaper::prepare_for_screens(&installed.source, fit)?;
    Ok(WallpaperApplyResult {
        source: installed.source.to_string_lossy().to_string(),
        original_name: installed.original_name,
        info: installed.info,
        sizes: derived
            .iter()
            .map(|item| (item.width, item.height))
            .collect(),
    })
}

async fn save_greeter_config(greeter: GreeterConfig) -> Result<(), String> {
    greeter.save_user().map_err(|err| err.to_string())
}

fn find_greeter_bin() -> std::path::PathBuf {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join("rde-greeter");
        if sibling.is_file() {
            return sibling;
        }
    }
    std::path::PathBuf::from("rde-greeter")
}

/// Prepara o preview aberto pelo Settings. Nunca é uma sessão do greetd:
/// força o modo de visualização (sem autenticação) e impede herdar um
/// `GREETD_SOCK` eventualmente presente no ambiente.
fn preview_greeter_command() -> std::process::Command {
    let mut cmd = std::process::Command::new(find_greeter_bin());
    if let Some(path) = greeter_config_path() {
        cmd.env("RDE_GREETER_CONFIG", path);
    }
    cmd.env("RDE_GREETER_PREVIEW", "1");
    cmd.env_remove("GREETD_SOCK");
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    cmd
}

/// Grava a configuração do greeter em `/etc/rde/greeter.ron` (e copia a imagem
/// de fundo para `/etc/rde/` com leitura pública) para que o usuário `greeter`
/// do `greetd` possa lê-la durante o boot.
async fn sync_greeter_system(mut greeter: GreeterConfig) -> Result<String, String> {
    greeter.normalize();
    greeter.save_user().map_err(|err| err.to_string())?;

    let mut copy_bg: Option<(std::path::PathBuf, String)> = None;
    if let Some(ref bg_path) = greeter.background_image {
        let src = Path::new(bg_path);
        if !src.is_file() {
            return Err(format!("Imagem não encontrada: {bg_path}"));
        }
        let ext = src
            .extension()
            .and_then(|e| e.to_str())
            .filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric()))
            .unwrap_or("png");
        let dest = format!("/etc/rde/greeter-bg.{ext}");
        copy_bg = Some((src.to_path_buf(), dest.clone()));
        greeter.background_image = Some(dest);
    }

    let ron_text = greeter.to_ron_pretty().map_err(|err| err.to_string())?;
    let tmp_ron = tempfile::NamedTempFile::new().map_err(|err| err.to_string())?;
    std::fs::write(tmp_ron.path(), ron_text.as_bytes()).map_err(|err| err.to_string())?;

    let mut script = String::from("set -e\ninstall -d -m 755 /etc/rde\n");
    script.push_str(&format!(
        "install -m 644 {} {}\n",
        shlex::try_quote(&tmp_ron.path().to_string_lossy()).map_err(|e| e.to_string())?,
        SYSTEM_GREETER_CONFIG_PATH
    ));
    if let Some((src, dest)) = &copy_bg {
        script.push_str(&format!(
            "install -m 644 {} {}\n",
            shlex::try_quote(&src.to_string_lossy()).map_err(|e| e.to_string())?,
            shlex::try_quote(dest).map_err(|e| e.to_string())?,
        ));
    }

    let output = std::process::Command::new("pkexec")
        .args(["sh", "-c", &script])
        .output()
        .map_err(|err| format!("Falha ao executar pkexec: {err}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "Autorização cancelada ou falhou ao gravar em /etc/rde.".to_string()
        } else {
            stderr
        });
    }

    Ok("Configuração aplicada em /etc/rde/greeter.ron.".to_string())
}

/// Grava somente as seções editadas pelo Settings, relendo `config.ron` antes
/// para não sobrescrever `pinned_apps` alterados pelo shell enquanto o app
/// estava aberto.
async fn save_config(config: RdeConfig, revision: u64) -> Result<(), String> {
    let path = config_path()
        .ok_or_else(|| "não foi possível localizar o diretório de configuração".to_string())?;

    let mut merged = RdeConfig::load_from(&path).unwrap_or_else(|_| config.clone());
    merged.theme_mode = config.theme_mode;
    merged.dock = config.dock;
    merged.top_bar = config.top_bar;
    // O shell é dono do modo, das preferências e do script do AutoClick; o
    // Settings só alterna a presença do botão na headerbar. Preservar o resto
    // do disco evita sobrescrever um script editado no popup.
    merged.autoclick.show_button = config.autoclick.show_button;
    merged.clipboard = config.clipboard;
    merged.wallpaper = config.wallpaper;
    // O Settings é o dono de `hidden_apps`; `launchpad_folders` e
    // `pinned_apps` continuam vindo do disco (o shell pode tê-los alterado).
    merged.hidden_apps = config.hidden_apps;
    merged.night_light = config.night_light;
    merged.screen = config.screen;
    merged.update = config.update;

    merged
        .save_to_revision(&path, revision)
        .map_err(|err| err.to_string())
}

pub fn run() -> iced::Result {
    let mut application = iced::application(SettingsApp::boot, SettingsApp::update, view::view)
        .title("Configurações — RocketDesktop")
        .theme(|_: &SettingsApp| iced::Theme::Dark)
        .style(|state, _| iced::theme::Style {
            background_color: iced::Color::TRANSPARENT,
            text_color: state.theme.text_primary(),
        })
        .subscription(SettingsApp::subscription)
        .window(window::Settings {
            size: Size::new(980.0, 640.0),
            min_size: Some(Size::new(760.0, 520.0)),
            position: window::Position::Centered,
            // CSD: a barra de título é desenhada pelo app (header_bar.rs).
            // No Pila/Wayland isso faz o winit pedir decoração client-side.
            decorations: false,
            transparent: true,
            platform_specific: window::settings::PlatformSpecific {
                application_id: "rde-settings".to_string(),
                ..Default::default()
            },
            ..window::Settings::default()
        });

    for font in rde_ui::fonts::BUNDLED_FONTS {
        application = application.font(font);
    }

    application.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_validation_handles_overnight_equal_and_invalid_times() {
        let (start, end, feedback) = validate_night_light_schedule("7:5", "19:00").unwrap();
        assert_eq!(start, "07:05");
        assert_eq!(end, "19:00");
        assert!(feedback.contains("das 07:05 às 19:00"));

        let (_, _, feedback) = validate_night_light_schedule("19:00", "07:00").unwrap();
        assert!(feedback.contains("meia-noite"));

        let (_, _, feedback) = validate_night_light_schedule("19:00", "19:00").unwrap();
        assert!(feedback.contains("dia todo"));

        let err = validate_night_light_schedule("25:00", "07:00").unwrap_err();
        assert!(err.contains("início") && !err.contains("término"));
        let err = validate_night_light_schedule("19:00", "99:99").unwrap_err();
        assert!(err.contains("término") && !err.contains("início"));
        let err = validate_night_light_schedule("xx", "yy").unwrap_err();
        assert!(err.contains("início") && err.contains("término"));
    }

    #[test]
    fn preview_command_forces_preview_and_removes_greetd_sock() {
        let cmd = preview_greeter_command();
        let envs: std::collections::HashMap<_, _> = cmd.get_envs().collect();
        assert_eq!(
            envs.get(std::ffi::OsStr::new("RDE_GREETER_PREVIEW"))
                .and_then(|value| *value),
            Some(std::ffi::OsStr::new("1"))
        );
        // `env_remove` aparece como chave presente com valor None.
        assert!(envs.contains_key(std::ffi::OsStr::new("GREETD_SOCK")));
        assert_eq!(
            envs.get(std::ffi::OsStr::new("GREETD_SOCK"))
                .copied()
                .flatten(),
            None
        );
    }
}
