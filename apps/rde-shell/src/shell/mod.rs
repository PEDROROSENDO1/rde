mod apps;
mod autoclick;
mod capture;
mod clipboard;
mod dock;
mod hardware;
mod identity;
mod launcher;
mod layer;
mod network;
mod overlays;
mod runtime;
mod session;
mod update;
mod views;
mod windows;

use layer::*;
use views::resolve_icons;

pub use apps::AppRuntime;
pub use autoclick::AutoClickState;
pub use capture::CaptureState;
pub use clipboard::ClipboardState;
pub use dock::DockState;
pub use hardware::HardwareState;
pub use launcher::LauncherState;
pub use layer::{LayerState, OverlayInput, WindowKind};
pub use network::NetworkUi;
pub use overlays::{Overlay, OverlayState};
pub use session::SessionState;
pub use update::UpdateState;

use crate::system;
use crate::system::{BatteryHistory, HardwareStatus};
use crate::ui;
use crate::ui::{
    DOCK_SPRING_DAMPING, DOCK_SPRING_STIFFNESS, DockView, DragSource, LauncherDropTarget,
    MenuAction, Message, Surface, TopBarView, UiAnimations,
};
use chrono::Timelike;
use iced::{Color, Element, Length, Subscription, Task, window};
use iced_layershell::actions::ActionCallback;
use iced_layershell::reexport::{
    Anchor, KeyboardInteractivity, Layer, NewLayerShellSettings, OutputOption,
};
use iced_layershell::settings::{LayerShellSettings, Settings as LayerSettings, StartMode};
use rde_core::{
    AppCatalog, RdeConfig, ThemeTokens, launchpad_folder_token, spawn_detached,
    spawn_detached_with_pid,
};
use rde_platform::nightlight::{NightLightHandle, local_minutes_now};
use rde_ui::RdeTheme;
use rde_ui::icons::{self, AppIcon};
use rde_ui::prelude::*;
use std::collections::{HashMap, HashSet};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Ponto de entrada do shell (Chamado por `main.rs`).
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    init_tracing();
    if let Err(err) = rde_platform::pila_blur::ensure_rde_opacity_rules() {
        tracing::warn!(%err, "não foi possível atualizar as regras de opacidade do Pila");
    }
    ensure_polkit_agent();
    ensure_wallpaper_daemon();

    #[cfg(feature = "profile-dhat")]
    let _profiler = dhat::Profiler::new_heap();

    if layer_shell_enabled() {
        run_layershell()?;
    } else {
        run_preview()?;
    }

    Ok(())
}

/// Sobe o agente de autenticação Polkit do RDE junto com o shell, para que
/// aplicativos que usam Polkit (pkexec, UDisks2, etc.) mostrem um diálogo
/// gráfico em vez de cair no agente textual do terminal.
fn ensure_polkit_agent() {
    if std::env::var_os("RDE_DISABLE_POLKIT_AGENT").is_some() {
        return;
    }
    let sibling = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("rde-polkit-agent")))
        .filter(|path| path.is_file());
    let mut command = match sibling {
        Some(path) => Command::new(path),
        None => Command::new("rde-polkit-agent"),
    };
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if let Err(err) = spawn_detached(command) {
        tracing::debug!(%err, "rde-polkit-agent não encontrado; diálogo Polkit indisponível");
    }
}

/// Sobe o daemon de papel de parede personalizado se a configuração tiver um
/// arquivo escolhido. Sem papel personalizado, o fundo padrão do compositor
/// continua valendo.
fn ensure_wallpaper_daemon() {
    if RdeConfig::load().wallpaper.source.is_some()
        && let Err(err) = rde_platform::wallpaper::restart_daemon()
    {
        tracing::warn!(%err, "não foi possível iniciar rde-wallpaper");
    }
}

fn layer_shell_enabled() -> bool {
    std::env::args().any(|arg| arg == "--layershell" || arg == "--layer-shell")
        || std::env::var("RDE_LAYERSHELL").is_ok_and(|value| value != "0")
}

fn run_preview() -> iced::Result {
    let mut application = iced::application(Shell::boot, Shell::update, Shell::view_preview)
        .title("RocketDesktop")
        .subscription(Shell::subscription)
        .theme(|_: &Shell| iced::Theme::Dark)
        .window(window::Settings {
            size: iced::Size::new(1360.0, 860.0),
            min_size: Some(iced::Size::new(960.0, 600.0)),
            position: window::Position::Centered,
            decorations: false,
            transparent: false,
            ..window::Settings::default()
        });

    for font in rde_ui::fonts::BUNDLED_FONTS {
        application = application.font(font);
    }

    application.run()
}

fn run_layershell() -> iced_layershell::Result {
    let config = RdeConfig::load();
    let top_height = config.top_bar.height.clamp(24.0, 64.0).ceil() as u32;
    let top_surface_height = top_height + super::shell::layer::TOP_BAR_SHADOW_ROOM;

    let mut application = iced_layershell::build_pattern::daemon(
        Shell::boot,
        || "rde-shell".to_string(),
        Shell::update,
        Shell::view_layer,
    )
    .subscription(Shell::subscription)
    .style(|_, _| iced::theme::Style {
        background_color: Color::TRANSPARENT,
        text_color: Color::WHITE,
    })
    .settings(LayerSettings {
        layer_settings: LayerShellSettings {
            anchor: Anchor::Top | Anchor::Left | Anchor::Right,
            layer: Layer::Top,
            exclusive_zone: top_height as i32,
            size: Some((0, top_surface_height)),
            margin: (0, 0, 0, 0),
            keyboard_interactivity: KeyboardInteractivity::OnDemand,
            start_mode: StartMode::Active,
            events_transparent: false,
        },
        ..LayerSettings::default()
    });

    for font in rde_ui::fonts::BUNDLED_FONTS {
        application = application.font(font);
    }

    application.run()
}

fn shell_event(
    event: iced::Event,
    _status: iced::event::Status,
    window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, .. })
            if matches!(
                key.as_ref(),
                iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape)
            ) =>
        {
            Some(Message::CloseOverlays)
        }
        // Soltar fora de uma área de drop (barra, grade, desktop)
        // cancela/commita o arrasto em andamento.
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
            Some(Message::DragEnd)
        }
        // Popovers e tooltips internos da headerbar fecham sozinhos no
        // press sem publicar mensagem. Sem este no-op, o frame antigo
        // ficaria na tela como um "fantasma" até o próximo tick; o dano
        // marca apenas a superfície clicada.
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(_)) => Some(Message::Redraw(window)),
        _ => None,
    }
}

fn capture_event(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, .. })
            if matches!(
                key.as_ref(),
                iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape)
            ) =>
        {
            Some(Message::AutoClickCaptureCancel)
        }
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
            Some(Message::AutoClickCapturePointer(position))
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)) => {
            Some(Message::AutoClickCaptureConfirm)
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Right)) => {
            Some(Message::AutoClickCaptureCancel)
        }
        _ => None,
    }
}

fn init_tracing() {
    use tracing_subscriber::EnvFilter;
    use tracing_subscriber::fmt::writer::MakeWriterExt as _;
    // `wgpu_hal` loga um aviso inofensivo quando o Vulkan não expõe
    // `VK_EXT_physical_device_drm`; `layershellev` loga "mouse hasn't entered."
    // em eventos de ponteiro fora da superfície (comportamento normal ao
    // alternar entre barra/overlay). Mantemos `error` para essas crates e
    // preservamos os avisos do restante do sistema.
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("rde=info,warn,wgpu_hal=error,layershellev=error"));
    let writer = std::io::stderr.and(rde_core::file_log_writer);
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_ansi(false)
        .with_writer(writer)
        .try_init();
}

/// Fachada do shell. O estado fica agrupado por componente; este struct só
/// orquestra os componentes e o runtime do iced.
pub struct Shell {
    theme: RdeTheme,
    config: RdeConfig,
    /// Revisão monotônica das gravações assíncronas da configuração.
    config_revision: u64,
    clock: String,
    date: String,
    apps: AppRuntime,
    hardware: HardwareState,
    dock: DockState,
    launcher: LauncherState,
    overlays: OverlayState,
    network: NetworkUi,
    layer: LayerState,
    /// Transições de abertura das superfícies.
    animations: UiAnimations,
    /// Estado visual/ações de captura de tela e gravação.
    capture: CaptureState,
    /// Worker do AutoClick (mouse virtual via uinput).
    autoclick: AutoClickState,
    /// Histórico de clipboard em memória e serviço do clipboard do sistema.
    clipboard: ClipboardState,
    /// Verificação de atualizações e progresso da instalação.
    update: UpdateState,
    /// Controle de gamma dos monitores para o modo luz laranja.
    night_light: NightLightHandle,
    /// Inatividade (escurecer/bloquear) e estado do bloqueador nativo.
    session: SessionState,
    /// Intervalo entre frames do driver de animação, derivado da taxa do
    /// monitor focado (fallback 60 Hz).
    frame_interval: Duration,
    /// O shell está rodando como superfícies layer-shell.
    layer_shell: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct DirtyMask {
    pub top_bar: bool,
    pub dock: bool,
    pub launcher: bool,
    pub overlay: bool,
    pub all: bool,
}

/// Mapeia cada mensagem às superfícies cujo conteúdo visual pode mudar.
/// Superfícies persistentes fechadas (Launcher/Overlay) são filtradas depois
/// em `mark_surfaces_dirty` — exceto no frame em que fecham.
fn dirty_mask(message: &Message) -> DirtyMask {
    use crate::ui::MessageGroup;
    use Message::*;
    let mut mask = DirtyMask::default();
    match message {
        ConfigChanged | IdleEvent(_) | LockStateChanged => mask.all = true,
        // Relógio/bateria aparecem na barra; o overlay aberto pode mostrar
        // horário/gravação/volume.
        Tick | HardwareTick => {
            mask.top_bar = true;
            mask.overlay = true;
        }
        MainWindowResolved(_) | AppsChanged | Noop | Redraw(_) => {}
        CatalogLoaded(_) | IconsLoaded { .. } => {
            mask.dock = true;
            mask.top_bar = true;
            mask.launcher = true;
            mask.overlay = true;
        }
        // Um único driver de frames: a dock anima sempre; Launcher/Overlay só
        // se estiverem abertos (filtrados no chamador).
        AnimTick => {
            mask.dock = true;
            mask.launcher = true;
            mask.overlay = true;
        }
        LaunchNewWindow(_) | TogglePin(_) | LaunchSettings | CloseApp(_) => {
            mask.dock = true;
            mask.top_bar = true;
            mask.launcher = true;
            mask.overlay = true;
        }
        OpenLauncher | ToggleLauncher => {
            mask.launcher = true;
            mask.dock = true;
            mask.top_bar = true;
            mask.overlay = true;
        }
        LauncherQueryChanged(_)
        | LauncherClearQuery
        | LauncherPage(_)
        | LauncherOpenFolder(_)
        | LauncherCloseFolder
        | LauncherStartRenameFolder(_)
        | LauncherFolderNameChanged(_)
        | LauncherFolderNameSubmit
        | LauncherFolderNameCancel
        | LauncherDropHover(_)
        | LauncherDropLeave => {
            mask.launcher = true;
        }
        LauncherSubmit => {
            mask.launcher = true;
            mask.dock = true;
            mask.top_bar = true;
            // `activate_app` pode fechar o menu da barra/dock.
            mask.overlay = true;
        }
        LauncherDeleteFolder(_) => {
            mask.launcher = true;
            mask.dock = true;
        }
        ToggleControlCenter
        | TogglePowerMenu
        | ToggleCalendar
        | ToggleBattery
        | ToggleAutoClick
        | ToggleClipboardHistory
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
        | CancelPower => {
            mask.overlay = true;
            mask.top_bar = true;
            // Alguns overlays fecham o Launchpad; o antes/depois garante o
            // frame final de limpeza.
            mask.launcher = true;
        }
        DockEnter
        | DockLeave
        | DockHideTick
        | DockHover(_)
        | DockDrop(_)
        | DockDropEnd
        | DragStart { .. }
        | DragEnd => {
            mask.dock = true;
            mask.launcher = true;
            // Ativar/focar um app ao soltar também pode mudar o app da barra
            // e fechar o menu da barra/dock.
            if matches!(message, DragEnd) {
                mask.top_bar = true;
                mask.overlay = true;
            }
        }
        // O fantasma do arrasto vive só na superfície do Launchpad.
        DragPointer(_) => {
            mask.launcher = true;
        }
        WindowClosed(_) | WindowsTick | WindowsSnapshot(_) | WindowsReconciled(_)
        | CompositorEvent(_) => {
            mask.dock = true;
            mask.top_bar = true;
            mask.launcher = true;
            mask.overlay = true;
        }
        // Spinner: só a superfície da tela de atualização precisa redesenhar.
        UpdateSpinnerTick => {
            mask.overlay = true;
        }
        _ => match message.group() {
            MessageGroup::Hardware
            | MessageGroup::Network
            | MessageGroup::Capture
            | MessageGroup::AutoClick
            | MessageGroup::Clipboard
            | MessageGroup::Update => {
                mask.top_bar = true;
                mask.dock = true;
                mask.overlay = true;
                // Filtrado depois: só marca o Launchpad se ele estiver aberto
                // ou tiver acabado de fechar (frame final de limpeza).
                mask.launcher = true;
            }
            // Variante nova não mapeada: melhor redesenhar tudo do que deixar
            // a tela obsoleta.
            _ => mask.all = true,
        },
    }
    mask
}

impl Shell {
    fn boot() -> (Self, Task<Message>) {
        let config = RdeConfig::load();
        let tokens = ThemeTokens::load_for(config.theme_mode);
        let theme = RdeTheme::from_tokens(tokens);
        let mut hardware = HardwareStatus::default();
        hardware.refresh();
        hardware.sync_audio_levels();
        let wifi = if hardware.wifi_supported {
            system::network::probe()
        } else {
            system::network::WifiState::default()
        };
        let mut battery_history = BatteryHistory::load();
        if battery_history.record(hardware.battery.as_ref(), system::battery::now_unix()) {
            // Escrita única no boot, antes da UI entrar no loop.
            battery_history.save();
        }
        let catalog = Arc::new(AppCatalog::load_cached());
        let layer_shell = layer_shell_enabled();
        if layer_shell {
            iced_layershell::damage::enable();
        }

        let dock = DockState::default();
        let launcher = LauncherState::default();
        let overlays = OverlayState::default();
        let network = NetworkUi::new(wifi);
        let layer = LayerState::default();
        let apps = AppRuntime::new(Arc::clone(&catalog));
        let hardware = HardwareState::new(hardware, battery_history);
        let clipboard = ClipboardState::new(&config.clipboard);
        let autoclick = AutoClickState::new(&config.autoclick);
        let idle_timeouts = rde_platform::idle::IdleTimeouts::from_secs(
            config.screen.dim_after_secs,
            config.screen.lock_after_secs,
        );
        let (idle_handle, idle_rx) = rde_platform::idle::spawn(idle_timeouts);
        session::register_idle_receiver(idle_rx);
        let mut night_light = NightLightHandle::spawn();
        night_light.set_temperature(
            config
                .night_light
                .active_temperature_at(local_minutes_now()),
        );
        let mut shell = Self {
            theme,
            config,
            config_revision: 0,
            clock: ui::time_text(false),
            date: ui::date_text(),
            apps,
            hardware,
            dock,
            launcher,
            overlays,
            network,
            layer,
            animations: UiAnimations::default(),
            capture: CaptureState::bootstrap(),
            clipboard,
            autoclick,
            update: UpdateState::default(),
            night_light,
            session: SessionState::new(idle_handle),
            frame_interval: Duration::from_secs_f64(1.0 / 60.0),
            layer_shell,
        };
        shell.ensure_pinned_icons();
        shell.animations.dock_reveal.reset(1.0);
        shell.rebuild_dock();
        shell.rebuild_launcher_results();

        // Resolver todos os ícones fora do boot/UI. A dock usa os ícones dos
        // fixados desde o primeiro frame; os demais chegam por `IconsLoaded`.
        let icons_task = Task::perform(async move { resolve_icons(catalog) }, |icons| {
            Message::IconsLoaded { revision: 0, icons }
        });
        let dock_task = shell.create_dock_task();
        let windows_task = Task::done(Message::WindowsTick);
        let geometry_task = shell.apply_layer_geometry();
        let power_task = Task::perform(
            async { rde_platform::power::snapshot() },
            Message::PowerStateLoaded,
        );
        shell.adopt_running_update();
        let mut tasks = vec![
            icons_task,
            dock_task,
            windows_task,
            geometry_task,
            power_task,
        ];
        if let Some(update_task) = shell.boot_update_check() {
            tasks.push(update_task);
        }

        (shell, Task::batch(tasks))
    }

    fn subscription(&self) -> Subscription<Message> {
        let seconds = self.config.top_bar.show_clock && self.config.top_bar.show_seconds;

        // Um único driver de frames (molas da dock + transições de superfície),
        // ativo apenas enquanto há animação e no ritmo do monitor focado.
        let frame_active =
            self.dock_animation_active() || self.animations.is_active(Instant::now());
        let animation = if frame_active {
            iced::time::every(self.frame_interval).map(|_| Message::AnimTick)
        } else {
            Subscription::none()
        };

        // Atraso curto para esconder a dock: evita piscar quando o ponteiro
        // encosta/sai da borda.
        let dock_hide = if self.dock.hide_pending {
            iced::time::every(Duration::from_millis(50)).map(|_| Message::DockHideTick)
        } else {
            Subscription::none()
        };

        // Fechamento do menu da barra após o ponteiro sair da barra/popup.
        let menu_close = if self.overlays.menu_close_pending {
            iced::time::every(Duration::from_millis(50)).map(|_| Message::MenuCloseTick)
        } else {
            Subscription::none()
        };

        // Indicador de gravação: o watcher de `recording.state` cobre o
        // caminho normal. Enquanto há gravação/abertura em andamento, um tick
        // lento limpa estado obsoleto (ex.: processo morto por kill -9).
        let recording_tick = if self.capture.recording || self.capture.recording_starting {
            iced::time::every(Duration::from_secs(2)).map(|_| Message::CaptureStatusTick)
        } else {
            Subscription::none()
        };

        // Sem o stream do compositor (pila ausente/antigo), reconcilia em
        // ritmo lento para não apagar indicadores nem parar atualizações.
        let windows_fallback = if !self.apps.compositor_live {
            iced::time::every(Duration::from_secs(5)).map(|_| Message::WindowsTick)
        } else {
            Subscription::none()
        };

        // Enquanto o AutoClick está ativo (contagem regressiva ou clicando),
        // atualiza contador/countdown/erro na UI.
        let autoclick_tick = if self.autoclick.is_active() {
            iced::time::every(Duration::from_millis(100)).map(|_| Message::AutoClickTick)
        } else {
            Subscription::none()
        };

        // Grava o script pouco depois da última edição, sem escrever no disco
        // a cada tecla.
        let script_save = if self.autoclick.script_dirty {
            iced::time::every(Duration::from_millis(200)).map(|_| Message::AutoClickScriptSaveTick)
        } else {
            Subscription::none()
        };

        let autoclick_capturing = self.autoclick.is_capturing();

        let update_auto = if self.config.update.auto_check {
            iced::time::every(Duration::from_secs(6 * 60 * 60)).map(|_| Message::UpdateCheckTick)
        } else {
            Subscription::none()
        };
        let update_tick = if self.update.installing
            || self.update.shutdown_checking
            || matches!(self.overlays.surface, Overlay::Updating(_))
            || self.update.close_at.is_some()
        {
            iced::time::every(Duration::from_millis(350)).map(|_| Message::UpdateStateTick)
        } else {
            Subscription::none()
        };
        let update_spinner = if self.update.installing
            || self
                .update
                .progress
                .as_ref()
                .is_some_and(|progress| progress.stage.is_running())
            || matches!(
                self.overlays.surface,
                Overlay::Updating(ref progress) if progress.stage.is_running()
            )
        {
            iced::time::every(Duration::from_millis(40)).map(|_| Message::UpdateSpinnerTick)
        } else {
            Subscription::none()
        };

        // `listen_with` (em vez de `keyboard::listen`) recebe o evento mesmo
        // quando o `text_input` da busca o consome — necessário para o Esc
        // fechar o Launchpad com o campo focado. Durante a captura de
        // coordenada do AutoClick trocamos o listener para registrar o clique
        // e a posição do ponteiro sem gerar mensagens de movimento o tempo todo.
        let shell_events = if autoclick_capturing {
            iced::event::listen_with(capture_event)
        } else {
            iced::event::listen_with(shell_event)
        };

        Subscription::batch([
            system::clock::clock_watch(seconds),
            iced::time::every(Duration::from_secs(60)).map(|_| Message::HardwareTick),
            system::watch::compositor_watch(),
            system::watch::lock_watch(),
            session::idle_watch(),
            windows_fallback,
            iced::window::close_events().map(Message::WindowClosed),
            system::watch::config_watch(),
            system::watch::apps_watch(),
            system::watch::launcher_watch(),
            system::watch::recording_watch(),
            system::watch::update_watch(),
            clipboard::events_subscription(self.clipboard.events_key()),
            animation,
            dock_hide,
            menu_close,
            recording_tick,
            autoclick_tick,
            script_save,
            update_auto,
            update_tick,
            update_spinner,
            shell_events,
        ])
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        // O iced_layershell só reconstrói/redesenha as superfícies marcadas
        // como sujas; capturamos o antes/depois de Launcher/Overlay para que
        // fechar uma superfície persistente ainda gere o frame final de
        // limpeza (senão o último conteúdo ficaria "fantasma").
        let mask = if matches!(message, Message::AnimTick) {
            self.anim_dirty_mask()
        } else if matches!(message, Message::DragEnd) && self.dock.drag.is_none() {
            // Soltar sem arrasto em andamento não muda nenhuma superfície.
            DirtyMask::default()
        } else {
            dirty_mask(&message)
        };
        let redraw_window = match &message {
            Message::Redraw(id) => Some(*id),
            _ => None,
        };
        let was_launcher = self.launcher.open;
        let was_updating = matches!(self.overlays.surface, Overlay::Updating(_));
        let was_overlay = self.overlays.is_open() && !was_updating;
        let task = self.update_inner(message);
        if self.layer_shell {
            if let Some(id) = redraw_window {
                iced_layershell::damage::mark_dirty(id);
            }
            self.mark_surfaces_dirty(mask, was_launcher, was_overlay, was_updating);
            Task::batch([task, self.sync_layer_windows()])
        } else {
            task
        }
    }

    /// Superfícies que realmente mudam neste frame de animação. Inclui o
    /// frame em que o tween/mola assenta no alvo (`*_pending`).
    fn anim_dirty_mask(&self) -> DirtyMask {
        let dock_moving = self.dock_animation_active();
        let mut mask = DirtyMask::default();
        if self.launcher.open {
            mask.launcher = dock_moving || self.animations.launcher_pending();
        } else {
            mask.dock = dock_moving || self.animations.dock_reveal_pending();
        }
        if self.overlays.is_open() {
            mask.overlay = self.animations.overlay_pending();
        }
        mask
    }

    fn mark_surfaces_dirty(
        &self,
        mask: DirtyMask,
        was_launcher: bool,
        was_overlay: bool,
        was_updating: bool,
    ) {
        if mask.all {
            iced_layershell::damage::mark_all();
            return;
        }
        if mask.top_bar {
            match self.layer.top_bar_window {
                Some(id) => iced_layershell::damage::mark_dirty(id),
                None => iced_layershell::damage::mark_all(),
            }
        }
        // A dock standalone é escondida/mostrada conforme o Launchpad abre e
        // fecha; o redesenho precisa acontecer mesmo quando a mensagem não
        // pediu explicitamente `mask.dock`.
        if mask.dock || was_launcher != self.launcher.open {
            if let Some((id, _)) = self
                .layer
                .windows
                .iter()
                .find(|(_, kind)| **kind == WindowKind::Dock)
            {
                iced_layershell::damage::mark_dirty(*id);
            }
        }
        if mask.launcher
            && (was_launcher || self.launcher.open)
            && let Some(id) = self.layer.launcher_window
        {
            iced_layershell::damage::mark_dirty(id);
        }
        let updating = matches!(self.overlays.surface, Overlay::Updating(_));
        let overlay_open = self.overlays.is_open() && !updating;
        if mask.overlay
            && (was_overlay || overlay_open)
            && let Some(id) = self.layer.overlay_window
        {
            iced_layershell::damage::mark_dirty(id);
        }
        if mask.overlay
            && (was_updating || updating)
            && let Some(id) = self.layer.update_window
        {
            iced_layershell::damage::mark_dirty(id);
        }
    }

    fn update_inner(&mut self, message: Message) -> Task<Message> {
        use crate::ui::MessageGroup;

        match message.group() {
            MessageGroup::Runtime => self.handle_runtime(message),
            MessageGroup::Apps => self.handle_apps(message),
            MessageGroup::Launcher => self.handle_launcher(message),
            MessageGroup::Overlays => self.handle_overlays(message),
            MessageGroup::Dock => self.handle_dock(message),
            MessageGroup::Windows => self.handle_windows(message),
            MessageGroup::Hardware => self.handle_hardware(message),
            MessageGroup::Network => self.handle_network(message),
            MessageGroup::Capture => self.handle_capture(message),
            MessageGroup::AutoClick => self.handle_autoclick(message),
            MessageGroup::Clipboard => self.handle_clipboard(message),
            MessageGroup::Update => self.handle_update(message),
            MessageGroup::Session => self.handle_session(message),
        }
    }
}
