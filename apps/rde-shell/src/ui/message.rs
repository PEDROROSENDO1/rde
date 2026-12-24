//! Mensagens (intenções) enviadas pelas views ao controlador do shell.

use super::model::{
    CaptureDialogMode, CaptureKind, DragSource, InfoPage, LauncherDropTarget, MenuAction, MenuBar,
    PowerAction,
};
use crate::system::network::WifiState;
use crate::system::session::CompositorState;
use crate::system::windows::WindowInfo;
use iced::Point;
use iced::widget::text_editor;
use iced::window;
use rde_core::{AppCatalog, AutoClickButton, AutoClickMode};
use rde_platform::capture_config::RecordingSource;
use rde_platform::clipboard::ClipboardEvent;
use rde_platform::power::{PowerProfile, PowerState};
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
    /// pelo "Abrir nova instância" do menu da dock).
    LaunchNewWindow(String),
    TogglePin(String),
    LaunchSettings,
    OpenLauncher,
    ToggleLauncher,
    ToggleControlCenter,
    /// Abre/fecha o popup da bateria e perfis de energia.
    ToggleBattery,
    /// Abre/fecha o menu de energia ancorado na marca da headerbar.
    TogglePowerMenu,
    /// Abre/fecha o calendário ancorado no relógio da headerbar.
    ToggleCalendar,
    /// Abre/fecha o painel do AutoClick na headerbar.
    ToggleAutoClick,
    /// Abre/fecha o histórico de clipboard na headerbar.
    ToggleClipboardHistory,
    /// Texto novo/limpo observado no clipboard do sistema.
    ClipboardEvent(ClipboardEvent),
    /// Copia novamente um item do histórico.
    ClipboardSelect(usize),
    /// Alterna o estado fixado de um item (quando permitido).
    ClipboardTogglePin(usize),
    /// Remove um item do histórico.
    ClipboardDelete(usize),
    /// Limpa todo o histórico e os pins salvos.
    ClipboardClear,
    /// Inicia/para o AutoClick e atualiza o painel.
    AutoClickStart,
    AutoClickStop,
    AutoClickReset,
    AutoClickTick,
    AutoClickSetInterval(u16),
    AutoClickSetJitter(u16),
    AutoClickSetButton(AutoClickButton),
    AutoClickSetClicksPerCycle(u8),
    AutoClickSetLimit(u32),
    /// Alterna entre cliques contínuos e script.
    AutoClickSetMode(AutoClickMode),
    /// Ação do editor de script (digitação, cursor, seleção).
    AutoClickScriptAction(text_editor::Action),
    /// Insere o script de exemplo no editor.
    AutoClickScriptExample,
    /// Grava o script após o debounce da digitação.
    AutoClickScriptSaveTick,
    /// Entra no modo de captura de coordenada/clique na tela.
    AutoClickCaptureStart(CaptureKind),
    /// Posição do ponteiro durante a captura (coordenadas da superfície).
    AutoClickCapturePointer(Point),
    /// Confirma o ponto clicado durante a captura.
    AutoClickCaptureConfirm,
    /// Cancela a captura sem alterar o script.
    AutoClickCaptureCancel,
    /// Grava as preferências do AutoClick depois de soltar o slider.
    AutoClickCommit,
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
    /// Abre uma pasta na grade do Launchpad.
    LauncherOpenFolder(String),
    /// Volta da pasta aberta para a grade principal.
    LauncherCloseFolder,
    /// Começa a editar o nome da pasta informada.
    LauncherStartRenameFolder(String),
    /// Texto digitado no campo de nome da pasta.
    LauncherFolderNameChanged(String),
    /// Confirma o nome da pasta em edição.
    LauncherFolderNameSubmit,
    /// Cancela a edição do nome da pasta.
    LauncherFolderNameCancel,
    /// Desfaz a pasta; os apps voltam para a grade principal.
    LauncherDeleteFolder(String),
    /// O ponteiro está sobre um app/pasta/borda da grade durante um arrasto.
    LauncherDropHover(LauncherDropTarget),
    /// O ponteiro saiu da grade do Launchpad durante um arrasto.
    LauncherDropLeave,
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
    /// Solta o item arrastado (a posição vem do último `DockHover`/`DockDrop`).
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
    /// Perfis de energia recarregados do sistema.
    PowerStateLoaded(PowerState),
    /// Aplica um perfil de energia.
    SetPowerProfile(PowerProfile),
    /// Resultado de aplicar o perfil de energia.
    PowerProfileApplied(Result<(), String>),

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

    /// Abre o diálogo de opções de captura/gravação (tela, região ou janela).
    OpenCaptureOptions,
    /// Alterna a aba do diálogo entre captura de tela e gravação.
    CaptureDialogModeChanged(CaptureDialogMode),
    /// Recarrega a lista de janelas abertas do diálogo de captura.
    RefreshCaptureWindows,
    /// Captura de tela inteira (WebP) pelo Control Center / atalho Pila.
    TakeScreenshot,
    /// Captura uma região escolhida com `slurp`.
    TakeScreenshotRegion,
    /// Captura uma janela específica pelo ID do toplevel do Pila.
    TakeScreenshotWindow(String),
    /// Lista de janelas carregada para o diálogo de captura.
    CaptureWindowsLoaded(Option<Vec<WindowInfo>>),
    /// Resultado assíncrono da captura: caminho salvo ou erro.
    ScreenshotFinished(Result<String, String>),
    /// Inicia ou para a gravação WebM (VP8/VP9 + Opus/Vorbis).
    ToggleRecording,
    /// Inicia a gravação escolhendo a origem no portal (tela/região ou janela).
    StartRecordingSource(RecordingSource),
    /// Resultado assíncrono do toggle de gravação.
    RecordingToggled(Result<String, String>),
    /// Atualiza o indicador visual com o estado lido do processo de gravação.
    CaptureStatusTick,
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
    Capture,
    AutoClick,
    Clipboard,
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

            LaunchNewWindow(_) | TogglePin(_) | LaunchSettings | CloseApp(_) => MessageGroup::Apps,

            OpenLauncher
            | ToggleLauncher
            | LauncherQueryChanged(_)
            | LauncherClearQuery
            | LauncherSubmit
            | LauncherPage(_)
            | LauncherOpenFolder(_)
            | LauncherCloseFolder
            | LauncherStartRenameFolder(_)
            | LauncherFolderNameChanged(_)
            | LauncherFolderNameSubmit
            | LauncherFolderNameCancel
            | LauncherDeleteFolder(_)
            | LauncherDropHover(_)
            | LauncherDropLeave => MessageGroup::Launcher,

            ToggleControlCenter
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
            | OpenCaptureOptions
            | ShowInfo(_)
            | Power(_)
            | ConfirmPower
            | CancelPower
            | ToggleBattery => MessageGroup::Overlays,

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

            ToggleMute
            | VolumeSet(_)
            | VolumeApply
            | VolumeQuick(_)
            | ToggleMicMute
            | MicVolumeSet(_)
            | MicVolumeStep(_)
            | MicVolumeApply
            | BrightnessSet(_)
            | BrightnessApply
            | PowerStateLoaded(_)
            | SetPowerProfile(_)
            | PowerProfileApplied(_) => MessageGroup::Hardware,

            CaptureDialogModeChanged(_)
            | RefreshCaptureWindows
            | TakeScreenshot
            | TakeScreenshotRegion
            | TakeScreenshotWindow(_)
            | CaptureWindowsLoaded(_)
            | ScreenshotFinished(_)
            | ToggleRecording
            | StartRecordingSource(_)
            | RecordingToggled(_)
            | CaptureStatusTick => MessageGroup::Capture,

            ToggleWifi
            | WifiRefresh
            | WifiScanned(_)
            | WifiConnectResult(_)
            | WifiChoose { .. }
            | WifiPasswordChanged(_)
            | WifiConnect
            | WifiCancel
            | WifiDisconnect => MessageGroup::Network,

            ToggleAutoClick
            | AutoClickStart
            | AutoClickStop
            | AutoClickReset
            | AutoClickTick
            | AutoClickSetInterval(_)
            | AutoClickSetJitter(_)
            | AutoClickSetButton(_)
            | AutoClickSetClicksPerCycle(_)
            | AutoClickSetLimit(_)
            | AutoClickSetMode(_)
            | AutoClickScriptAction(_)
            | AutoClickScriptExample
            | AutoClickScriptSaveTick
            | AutoClickCaptureStart(_)
            | AutoClickCapturePointer(_)
            | AutoClickCaptureConfirm
            | AutoClickCaptureCancel
            | AutoClickCommit => MessageGroup::AutoClick,

            ToggleClipboardHistory
            | ClipboardEvent(_)
            | ClipboardSelect(_)
            | ClipboardTogglePin(_)
            | ClipboardDelete(_)
            | ClipboardClear => MessageGroup::Clipboard,

            // Mensagens internas geradas pelo `#[to_layer_message]` do
            // iced-layershell (região de input, âncoras etc.).
            _ => MessageGroup::Runtime,
        }
    }
}
