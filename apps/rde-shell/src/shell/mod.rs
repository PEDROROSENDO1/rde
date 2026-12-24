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

use crate::system;
use crate::system::{BatteryHistory, HardwareStatus};
use crate::ui;
use crate::ui::{
    DOCK_SPRING_DAMPING, DOCK_SPRING_STIFFNESS, DockView, DragSource, LauncherDropTarget,
    MenuAction, Message, SpringValue, Surface, TopBarView, UiAnimations,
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
            size: Some((0, top_height)),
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
    _window: iced::window::Id,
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
        // ficaria na tela como um "fantasma" até o próximo tick;
        // qualquer mensagem força o redraw de todas as janelas.
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(_)) => Some(Message::Redraw),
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
    // `wgpu_hal` loga um aviso inofensivo quando o Vulkan não expõe
    // `VK_EXT_physical_device_drm`; `layershellev` loga "mouse hasn't entered."
    // em eventos de ponteiro fora da superfície (comportamento normal ao
    // alternar entre barra/overlay). Mantemos `error` para essas crates e
    // preservamos os avisos do restante do sistema.
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("rde=info,warn,wgpu_hal=error,layershellev=error"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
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
    /// Controle de gamma dos monitores para o modo luz laranja.
    night_light: NightLightHandle,
    /// O shell está rodando como superfícies layer-shell.
    layer_shell: bool,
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

        let dock = DockState::default();
        let launcher = LauncherState::default();
        let overlays = OverlayState::default();
        let network = NetworkUi::new(wifi);
        let layer = LayerState::default();
        let apps = AppRuntime::new(Arc::clone(&catalog));
        let hardware = HardwareState::new(hardware, battery_history);
        let clipboard = ClipboardState::new(&config.clipboard);
        let autoclick = AutoClickState::new(&config.autoclick.script);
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
            night_light,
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

        (
            shell,
            Task::batch([
                icons_task,
                dock_task,
                windows_task,
                geometry_task,
                power_task,
            ]),
        )
    }

    fn subscription(&self) -> Subscription<Message> {
        let seconds = self.config.top_bar.show_clock && self.config.top_bar.show_seconds;

        let dock_animating = self.dock.hover_anims.iter().any(SpringValue::is_active)
            || !self.apps.launching.is_empty();
        let dock_animation = if dock_animating {
            iced::time::every(Duration::from_millis(16)).map(|_| Message::DockTick)
        } else {
            Subscription::none()
        };

        let surface_animation = if self.animations.is_active(Instant::now()) {
            iced::time::every(Duration::from_millis(16)).map(|_| Message::AnimTick)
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

        // Indicador de gravação em andamento (inclusive as iniciadas pelo
        // atalho global do Pila em outro processo).
        let capture_status =
            iced::time::every(Duration::from_millis(500)).map(|_| Message::CaptureStatusTick);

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
            iced::time::every(Duration::from_secs(30)).map(|_| Message::HardwareTick),
            // A dock precisa refletir o fechamento de janelas quase na hora:
            // `pila msg windows` é barato e roda fora da thread da UI.
            iced::time::every(Duration::from_secs(1)).map(|_| Message::WindowsTick),
            iced::window::close_events().map(Message::WindowClosed),
            system::watch::config_watch(),
            system::watch::apps_watch(),
            system::watch::launcher_watch(),
            clipboard::events_subscription(self.clipboard.events_key()),
            dock_animation,
            surface_animation,
            dock_hide,
            menu_close,
            capture_status,
            autoclick_tick,
            script_save,
            shell_events,
        ])
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        let task = self.update_inner(message);
        if self.layer_shell {
            Task::batch([task, self.sync_layer_windows()])
        } else {
            task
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
        }
    }
}
