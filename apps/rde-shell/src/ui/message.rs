//! Mensagens (intenções) enviadas pelas views ao controlador do shell.

use super::model::{DragSource, InfoPage, MenuAction, MenuBar, PowerAction};
use crate::system::network::WifiState;
use crate::system::session::CompositorState;
use crate::system::windows::WindowInfo;
use iced::Point;
use iced::window;
use rde_core::AppCatalog;
use rde_ui::icons::AppIcon;
use std::collections::HashMap;

#[iced_layershell::to_layer_message(multi)]
#[derive(Debug, Clone)]
pub enum Message {
    /// Relógio (1 s ou 1 min, alinhado ao limite).
    Tick,
    /// Bateria/rede (30 s).
    HardwareTick,
    /// `config.ron`/`theme.ron` mudou no disco.
    ConfigChanged,
    /// Id da janela principal (barra superior) resolvido pelo iced.
    MainWindowResolved(Option<window::Id>),
    /// Um `.desktop` foi criado, removido ou editado.
    AppsChanged,
    /// Catálogo recarregado fora da thread da UI.
    CatalogLoaded(AppCatalog),
    /// Ícones resolvidos fora da thread da UI; `revision` descarta resultados
    /// de um catálogo que já foi substituído.
    IconsLoaded {
        revision: u64,
        icons: HashMap<String, AppIcon>,
    },

    /// Abre uma nova janela do app, mesmo que ele já esteja em execução (usado
    /// pelo "Nova janela" do menu da HeaderBar).
    LaunchNewWindow(String),
    /// Executa uma ação declarada no `.desktop` do app focado.
    LaunchAppAction {
        app: String,
        action: String,
    },
    TogglePin(String),
    LaunchSettings,
    OpenLauncher,
    ToggleLauncher,
    ToggleControlCenter,
    /// Abre/fecha o menu de contexto do app focado, ancorado no nome da
    /// headerbar.
    ToggleAppMenu,
    /// Minimiza/fecha a janela que está em foco no compositor.
    MinimizeFocused,
    CloseFocused,
    /// Abre/fecha o menu de energia ancorado na marca da headerbar.
    TogglePowerMenu,
    /// Abre/fecha o calendário ancorado no relógio da headerbar.
    ToggleCalendar,
    /// Abre um dos menus tradicionais da barra (Arquivo/Editar/Exibir/Ajuda)
    /// na superfície de overlay.
    MenuBarOpen(MenuBar),
    /// O ponteiro passou por outro rótulo com um menu aberto: troca de menu.
    MenuBarEnter(MenuBar),
    /// O ponteiro entrou na barra/popup: cancela o fechamento agendado.
    MenuBarHover,
    /// O ponteiro saiu da barra/popup: agenda o fechamento.
    MenuBarLeave,
    /// Prazo do fechamento agendado do menu da barra.
    MenuCloseTick,
    /// Ação de um menu tradicional da barra.
    MenuAction(MenuAction),
    /// Abre o menu de contexto de um app da dock.
    DockMenuOpen {
        id: String,
        index: usize,
    },
    /// Fecha todas as janelas de um app da dock.
    CloseApp(String),
    /// Mês anterior/seguinte no calendário (offset relativo ao mês atual).
    CalendarPrev,
    CalendarNext,
    /// Volta o calendário para o mês atual.
    CalendarToday,
    CloseOverlays,
    /// No-op usado para forçar um redraw (fechamento de popovers internos).
    Redraw,

    LauncherQueryChanged(String),
    LauncherClearQuery,
    LauncherSubmit,
    LauncherPage(usize),
    Noop,

    DockHover(Option<usize>),
    /// Posição de inserção (0..=n) sob o ponteiro durante um arrasto.
    DockDrop(usize),
    /// O ponteiro saiu da pílula da dock: cancela o alvo do arrasto.
    DockDropEnd,
    /// Posição do ponteiro no Launchpad durante um arrasto (para o "fantasma"
    /// do app acompanhar o cursor).
    DragPointer(Point),
    /// O ponteiro entrou/saiu da superfície da dock (revela/esconde).
    DockEnter,
    DockLeave,
    /// Prazo do atraso de esconder a dock (evita piscar na borda).
    DockHideTick,
    /// Inicia um arrasto a partir da dock ou da grade do Launchpad.
    DragStart {
        id: String,
        source: DragSource,
    },
    /// Solta o item arrastado (a posição vem do último `DockHover`).
    DragEnd,
    /// Passo de animação da dock (hover + bounce de lançamento).
    DockTick,
    /// Passo das transições de abertura das superfícies.
    AnimTick,
    /// Snapshot das janelas do compositor, consultado fora da thread da UI.
    WindowsSnapshot(Option<Vec<WindowInfo>>),
    /// Consulta periódica (a cada 1 s) para reconciliar apps em execução/foco.
    WindowsTick,
    /// Snapshot periódico para reconciliar apps em execução/foco.
    WindowsReconciled(Option<CompositorState>),
    /// Uma janela layer-shell foi fechada.
    WindowClosed(window::Id),

    ToggleMute,
    /// Atualiza o valor mostrado (slider arrastando); não chama o sistema.
    VolumeSet(u8),
    /// Aplica o valor atual no sistema ao soltar o slider.
    VolumeApply,
    /// Define e aplica um valor de uma vez (atalhos 25/50/75/100%).
    VolumeQuick(u8),
    ToggleMicMute,
    MicVolumeSet(u8),
    MicVolumeStep(i16),
    MicVolumeApply,
    BrightnessSet(u8),
    BrightnessApply,

    ToggleWifi,
    WifiRefresh,
    WifiScanned(WifiState),
    WifiConnectResult(Result<WifiState, String>),
    WifiChoose {
        ssid: String,
        secured: bool,
    },
    WifiPasswordChanged(String),
    WifiConnect,
    WifiCancel,
    WifiDisconnect,

    ShowInfo(InfoPage),

    Power(PowerAction),
    ConfirmPower,
    CancelPower,
}

/// Grupo de responsabilidade de uma mensagem, usado pelo roteador do shell
/// para delegar cada mensagem ao controlador do componente correspondente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageGroup {
    Runtime,
    Apps,
    Launcher,
    Overlays,
    Dock,
    Windows,
    Hardware,
    Network,
}

impl Message {
    pub fn group(&self) -> MessageGroup {
        use Message::*;
        match self {
            Tick
            | HardwareTick
            | ConfigChanged
            | MainWindowResolved(_)
            | AppsChanged
            | CatalogLoaded(_)
            | IconsLoaded { .. }
            | Noop
            | Redraw
            | AnimTick => MessageGroup::Runtime,

            LaunchNewWindow(_)
            | LaunchAppAction { .. }
            | TogglePin(_)
            | LaunchSettings
            | MinimizeFocused
            | CloseFocused
            | CloseApp(_) => MessageGroup::Apps,

            OpenLauncher
            | ToggleLauncher
            | LauncherQueryChanged(_)
            | LauncherClearQuery
            | LauncherSubmit
            | LauncherPage(_) => MessageGroup::Launcher,

            ToggleControlCenter
            | ToggleAppMenu
            | TogglePowerMenu
            | ToggleCalendar
            | MenuBarOpen(_)
            | MenuBarEnter(_)
            | MenuBarHover
            | MenuBarLeave
            | MenuCloseTick
            | MenuAction(_)
            | DockMenuOpen { .. }
            | CalendarPrev
            | CalendarNext
            | CalendarToday
            | CloseOverlays
            | ShowInfo(_)
            | Power(_)
            | ConfirmPower
            | CancelPower => MessageGroup::Overlays,

            DockEnter
            | DockLeave
            | DockHideTick
            | DockHover(_)
            | DockDrop(_)
            | DockDropEnd
            | DragPointer(_)
            | DragStart { .. }
            | DragEnd
            | DockTick => MessageGroup::Dock,

            WindowClosed(_) | WindowsTick | WindowsSnapshot(_) | WindowsReconciled(_) => {
                MessageGroup::Windows
            }

            ToggleMute | VolumeSet(_) | VolumeApply | VolumeQuick(_) | ToggleMicMute
            | MicVolumeSet(_) | MicVolumeStep(_) | MicVolumeApply | BrightnessSet(_)
            | BrightnessApply => MessageGroup::Hardware,

            ToggleWifi
            | WifiRefresh
            | WifiScanned(_)
            | WifiConnectResult(_)
            | WifiChoose { .. }
            | WifiPasswordChanged(_)
            | WifiConnect
            | WifiCancel
            | WifiDisconnect => MessageGroup::Network,

            // Mensagens internas geradas pelo `#[to_layer_message]` do
            // iced-layershell (região de input, âncoras etc.).
            _ => MessageGroup::Runtime,
        }
    }
}
