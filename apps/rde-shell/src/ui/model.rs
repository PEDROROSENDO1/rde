//! Modelos e DTOs compartilhados entre as views e o controlador do shell.
//!
//! São tipos passivos: não guardam estado global nem executam efeitos.

use crate::system::HardwareStatus;
use crate::system::battery::BatteryHistory;
use crate::system::network::WifiState;
use rde_core::DockConfig;
use rde_ui::icons::AppIcon;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

/// Tamanho usado para resolver o arquivo de ícone dos apps. A dock desenha em
/// ~50 px e o launcher em ~58 px; resolver uma única vez em 128 px cobre os
/// dois casos e evita um `Mutex`/lookup por frame.
pub const APP_ICON_LOOKUP_PX: u16 = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfoPage {
    About,
    Shortcuts,
}

impl InfoPage {
    pub fn title(self) -> &'static str {
        match self {
            Self::About => "Sobre o RocketDesktop",
            Self::Shortcuts => "Atalhos de teclado",
        }
    }
}

/// Aba escolhida no diálogo de captura/gravação.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CaptureDialogMode {
    #[default]
    Screenshot,
    Record,
}

/// Menus tradicionais da barra, como em um app de desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuBar {
    File,
    Edit,
    View,
    Help,
}

impl MenuBar {
    pub const ALL: [Self; 4] = [Self::File, Self::Edit, Self::View, Self::Help];

    pub fn index(self) -> usize {
        match self {
            Self::File => 0,
            Self::Edit => 1,
            Self::View => 2,
            Self::Help => 3,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::File => "Arquivo",
            Self::Edit => "Editar",
            Self::View => "Exibir",
            Self::Help => "Ajuda",
        }
    }
}

/// Ações que dependem do app focado (ou do próprio shell).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    NewWindow,
    CloseWindow,
    Quit,
}

/// Menu de contexto aberto por um app da dock.
#[derive(Debug, Clone)]
pub struct DockMenuState {
    pub id: String,
    /// Slot visual da dock (usado para ancorar o menu sobre o ícone).
    pub index: usize,
}

/// Mola usada pela dock (física igual à do PenguinDE): a posição avança com
/// sub-passos fixos para não explodir em quedas de frame.
#[derive(Debug, Clone, Copy)]
pub struct SpringValue {
    pub value: f32,
    pub target: f32,
    pub velocity: f32,
}

impl SpringValue {
    pub const fn new(initial: f32) -> Self {
        Self {
            value: initial,
            target: initial,
            velocity: 0.0,
        }
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn is_active(&self) -> bool {
        (self.value - self.target).abs() > 0.001 || self.velocity.abs() > 0.005
    }

    pub fn step(&mut self, dt: f32, stiffness: f32, damping: f32) -> bool {
        if !self.is_active() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }

        let mut remaining = dt.clamp(0.0, 0.05);
        while remaining > 0.0 {
            let h = remaining.min(0.008);
            let force = -stiffness * (self.value - self.target);
            let acceleration = force - damping * self.velocity;
            self.velocity += acceleration * h;
            self.value += self.velocity * h;
            remaining -= h;
        }

        if !self.is_active() {
            self.value = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }
}

/// Constantes da mola da dock (mesmas do projeto PenguinDE).
pub const DOCK_SPRING_STIFFNESS: f32 = 460.0;
pub const DOCK_SPRING_DAMPING: f32 = 22.0;

/// Um app em processo de abertura: a dock pula até a janela aparecer.
#[derive(Debug, Clone)]
pub struct LaunchedApp {
    pub started: Instant,
    /// Nome do executável (ou app id de Flatpak), já em minúsculas, para casar
    /// com a janela.
    pub program: String,
    /// Nome visível do app, já em minúsculas (usado no título da janela).
    pub name: String,
    /// Janelas que já existiam no clique; só uma janela nova encerra o pulo.
    pub known_ids: HashSet<String>,
    /// PID do processo iniciado (quando conhecido). Se ele morrer antes da
    /// janela aparecer, o app some da dock imediatamente.
    pub pid: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct DockItem {
    pub id: String,
    pub name: String,
    /// Ícone já resolvido (SVG/PNG/fallback), reutilizado a cada frame.
    pub icon: AppIcon,
    pub running: bool,
    pub focused: bool,
}

/// De onde o usuário começou a arrastar um app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragSource {
    /// Slot da dock (o índice é a posição visual no momento do clique).
    Dock(usize),
    /// Grade do Launchpad.
    Launcher,
}

/// Estado do arrasto de app entre a grade do Launchpad e a dock.
#[derive(Debug, Clone)]
pub struct DragState {
    pub id: String,
    pub source: DragSource,
    /// Posição de inserção (0..=n) na dock sob o cursor; `None` fora da pílula.
    pub over: Option<usize>,
    /// O arrasto passou por uma posição que mudaria a ordem de fato.
    pub moved: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAction {
    Suspend,
    Hibernate,
    Reboot,
    PowerOff,
}

impl PowerAction {
    pub fn systemctl_arg(self) -> &'static str {
        match self {
            Self::Suspend => "suspend",
            Self::Hibernate => "hibernate",
            Self::Reboot => "reboot",
            Self::PowerOff => "poweroff",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Suspend => "Suspender",
            Self::Hibernate => "Hibernar",
            Self::Reboot => "Reiniciar",
            Self::PowerOff => "Desligar",
        }
    }

    pub fn question(self) -> &'static str {
        match self {
            Self::Suspend => "Suspender o computador agora?",
            Self::Hibernate => "Hibernar o computador agora?",
            Self::Reboot => "Reiniciar o computador agora?",
            Self::PowerOff => "Desligar o computador agora?",
        }
    }

    pub fn confirm_label(self) -> &'static str {
        match self {
            Self::Suspend => "Suspender",
            Self::Hibernate => "Hibernar",
            Self::Reboot => "Reiniciar",
            Self::PowerOff => "Desligar",
        }
    }
}

pub struct TopBarView<'a> {
    pub clock: &'a str,
    pub active_app: Option<&'a str>,
    pub hardware: &'a HardwareStatus,
    pub control_center_open: bool,
    /// Menu tradicional da barra aberto (layer-shell).
    pub menu_bar_open: Option<MenuBar>,
    /// O calendário do relógio está aberto.
    pub calendar_open: bool,
    pub wifi: &'a WifiState,
    pub wifi_selected: Option<&'a str>,
    pub wifi_password: &'a str,
    pub battery_history: &'a BatteryHistory,
    /// Pontos do gráfico já reduzidos no `HardwareTick` (sem clonar por frame).
    pub battery_graph: &'a [crate::system::battery::BatterySample],
    /// Em layer-shell os popovers da barra são substituídos pelo Control Center.
    pub layer_shell: bool,
    /// Gravação de tela ativa (indicador REC clicável).
    pub recording: bool,
    pub recording_starting: bool,
    /// Captura em andamento (feedback visual breve na barra).
    pub screenshot_pending: bool,
}

pub struct DockView<'a> {
    pub items: &'a [DockItem],
    pub config: &'a DockConfig,
    pub launcher_open: bool,
    /// Mola 0..1 por item (inclui o launcher no fim) para o hover.
    pub hover_anims: &'a [SpringValue],
    /// Apps com animação de "abrindo" (pulo até a janela aparecer).
    pub launching: &'a HashMap<String, LaunchedApp>,
    /// Arrasto em andamento (Launchpad → dock ou reordenação na dock).
    pub drag: Option<&'a DragState>,
    /// 1 = dock inteiramente visível; 0 = escondida abaixo da borda.
    pub reveal: f32,
    /// A dock standalone reage a entrar/sair com o ponteiro (auto-hide). A
    /// replica dentro do Launchpad é sempre visível e não envia esses eventos.
    pub interactive: bool,
    /// Em layer-shell os tooltips ficam desativados para não serem cortados.
    pub layer_shell: bool,
}
