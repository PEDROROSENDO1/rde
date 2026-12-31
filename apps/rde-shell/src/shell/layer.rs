//! Estado e integração com as superfícies layer-shell persistentes.

use iced::window;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowKind {
    Dock,
    Launcher,
    Overlay,
    /// Tela preta de atualização, numa camada abaixo do overlay do agente
    /// Polkit para que o diálogo de senha do `pkexec` não fique escondido.
    Update,
    /// Overlay preto translúcido do escurecimento por inatividade.
    Dim,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverlayInput {
    #[default]
    None,
    Full,
    Popup {
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    },
}

#[derive(Clone, PartialEq)]
pub(super) struct LayerSyncKey {
    dock_present: bool,
    dock_io_ready: bool,
    dock_full: bool,
    launcher_present: bool,
    launcher_open: bool,
    launcher_blur: bool,
    overlay_present: bool,
    overlay_input: OverlayInput,
    overlay_keyboard: KeyboardInteractivity,
    update_present: bool,
    update_active: bool,
    dock_update_hidden: bool,
    dock_blur: Option<ui::dock::DockBlur>,
    dim_present: bool,
    dim_active: bool,
}

#[derive(Default)]
pub struct LayerState {
    pub windows: HashMap<window::Id, WindowKind>,
    /// Janela principal (a superfície inicial do daemon é a barra superior).
    pub top_bar_window: Option<window::Id>,
    pub overlay_window: Option<window::Id>,
    pub launcher_window: Option<window::Id>,
    pub update_window: Option<window::Id>,
    pub dim_window: Option<window::Id>,
    pub launcher_input: bool,
    pub overlay_input: OverlayInput,
    pub overlay_keyboard: Option<KeyboardInteractivity>,
    pub update_active: bool,
    pub dim_active: bool,
    /// Últimas dimensões aplicadas às superfícies, para não reenviar ações
    /// idênticas a cada recarga de configuração.
    pub(super) applied_top_height: Option<u32>,
    pub(super) applied_dock_height: Option<u32>,
    pub(super) applied_dock_blur: Option<ui::dock::DockBlur>,
    pub(super) applied_launcher_blur: Option<bool>,
    pub(super) applied_launcher_top: Option<i32>,
    /// Última combinação sincronizada; evita recalcular/aplicar ações de
    /// superfície a cada mensagem quando nada que elas dependem mudou.
    pub(super) sync_key: Option<LayerSyncKey>,
}

/// Folga transparente abaixo da barra superior para a sombra esfumaçar.
pub(super) const TOP_BAR_SHADOW_ROOM: u32 = 16;

use super::*;
use iced::widget::{Space, container};

/// Resolve os ícones de todos os apps fora da thread da UI.
///
/// `AppIcon` é composto por handles `Arc` do iced, então o mapa pode ser
/// enviado de volta como mensagem sem decodificar imagem na thread da UI.
pub(super) fn dock_layer_settings(config: &RdeConfig) -> NewLayerShellSettings {
    let height = ui::dock::layer_height(&config.dock).ceil() as u32;

    NewLayerShellSettings {
        size: Some((0, height)),
        layer: Layer::Top,
        anchor: Anchor::Bottom | Anchor::Left | Anchor::Right,
        // `DontCare` (-1) evita que o compositor desloque a dock pela área
        // reservada da barra; ela é ancorada na borda real do output.
        exclusive_zone: Some(-1),
        margin: Some((0, 0, 0, 0)),
        keyboard_interactivity: KeyboardInteractivity::None,
        output_option: OutputOption::None,
        events_transparent: false,
        namespace: Some("rde-dock".to_string()),
    }
}

/// Superfície de overlay persistente (menus, Control Center, dock menu e
/// diálogos). Criada fechada (sem input/teclado) e reaproveitada; assim o
/// compositor não anima nem guarda "fantasma" a cada abertura/fechamento.
pub(super) fn overlay_layer_settings(active: bool) -> NewLayerShellSettings {
    NewLayerShellSettings {
        size: None,
        layer: Layer::Overlay,
        anchor: Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right,
        exclusive_zone: Some(-1),
        margin: Some((0, 0, 0, 0)),
        keyboard_interactivity: if active {
            KeyboardInteractivity::Exclusive
        } else {
            KeyboardInteractivity::None
        },
        output_option: OutputOption::None,
        events_transparent: !active,
        namespace: Some("rde-overlay".to_string()),
    }
}

/// Superfície da tela preta de atualização.
///
/// Fica na camada `Top` (com teclado exclusivo enquanto ativa), e não em
/// `Overlay`: assim o overlay do `rde-polkit-agent` (que também usa `Overlay`)
/// fica sempre acima dela e o diálogo de senha do `pkexec` continua visível e
/// clicável durante a instalação. Uma superfície `Top` com teclado exclusivo
/// também não é coberta por janelas em tela cheia.
pub(super) fn update_layer_settings(active: bool) -> NewLayerShellSettings {
    NewLayerShellSettings {
        size: None,
        layer: Layer::Top,
        anchor: Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right,
        exclusive_zone: Some(-1),
        margin: Some((0, 0, 0, 0)),
        keyboard_interactivity: if active {
            KeyboardInteractivity::Exclusive
        } else {
            KeyboardInteractivity::None
        },
        output_option: OutputOption::None,
        events_transparent: !active,
        namespace: Some("rde-update".to_string()),
    }
}

/// Superfície própria do Launchpad: começa abaixo da HeaderBar e desce até a
/// base (a dock é desenhada dentro dela, então continua visível e clicável).
/// Persistente, como o overlay; quando fechada não recebe input nem teclado.
/// Overlay de escurecimento por inatividade: cobre a tela inteira incluindo
/// janelas normais e painéis, sem aceitar cliques nem teclado.
pub(super) fn dim_layer_settings() -> NewLayerShellSettings {
    NewLayerShellSettings {
        size: None,
        layer: Layer::Top,
        anchor: Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right,
        exclusive_zone: Some(-1),
        margin: Some((0, 0, 0, 0)),
        keyboard_interactivity: KeyboardInteractivity::None,
        output_option: OutputOption::None,
        events_transparent: true,
        namespace: Some("rde-dim".to_string()),
    }
}

pub(super) fn launcher_layer_settings(config: &RdeConfig, active: bool) -> NewLayerShellSettings {
    let top = config.top_bar.height.clamp(24.0, 64.0).ceil() as i32;
    NewLayerShellSettings {
        size: None,
        layer: Layer::Overlay,
        anchor: Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right,
        exclusive_zone: Some(-1),
        margin: Some((top, 0, 0, 0)),
        keyboard_interactivity: if active {
            KeyboardInteractivity::Exclusive
        } else {
            KeyboardInteractivity::None
        },
        output_option: OutputOption::None,
        events_transparent: !active,
        namespace: Some("rde-launcher".to_string()),
    }
}

impl Shell {
    /// Aplica em tempo real as dimensões que dependem da configuração:
    /// altura/área exclusiva da barra superior, altura da dock e margem
    /// superior do Launchpad. Sem isso, mudanças no Settings só valeriam
    /// depois de reiniciar o shell, pois as superfícies mantêm o tamanho do
    /// boot.
    pub(super) fn apply_layer_geometry(&mut self) -> Task<Message> {
        if !self.layer_shell {
            return Task::none();
        }

        let mut tasks = Vec::new();
        let top_height = self.config.top_bar.height.clamp(24.0, 64.0).ceil() as u32;
        let dock_height = ui::dock::layer_height(&self.config.dock).ceil() as u32;

        match self.layer.top_bar_window {
            Some(id) => {
                if self.layer.applied_top_height != Some(top_height) {
                    tasks.push(Task::done(Message::SizeChange {
                        id,
                        size: (0, top_height + TOP_BAR_SHADOW_ROOM),
                    }));
                    tasks.push(Task::done(Message::ExclusiveZoneChange {
                        id,
                        zone_size: top_height as i32,
                    }));
                    tasks.push(Task::done(Message::SetInputRegion {
                        id,
                        callback: top_bar_input_region(top_height as i32),
                    }));
                    self.layer.applied_top_height = Some(top_height);
                }
            }
            None => {
                // A superfície inicial do daemon precisa do id para receber
                // ações; o iced o entrega via `oldest()`.
                tasks.push(iced::window::oldest().map(Message::MainWindowResolved));
            }
        }

        let dock_id = self
            .layer
            .windows
            .iter()
            .find(|(_, kind)| **kind == WindowKind::Dock)
            .map(|(id, _)| *id);
        if let Some(id) = dock_id
            && self.layer.applied_dock_height != Some(dock_height)
        {
            tasks.push(Task::done(Message::SizeChange {
                id,
                size: (0, dock_height),
            }));
            self.layer.applied_dock_height = Some(dock_height);
        }

        if let Some(id) = self.layer.launcher_window {
            let top = top_height as i32;
            if self.layer.applied_launcher_top != Some(top) {
                tasks.push(Task::done(Message::MarginChange {
                    id,
                    margin: (top, 0, 0, 0),
                }));
                self.layer.applied_launcher_top = Some(top);
            }
        }

        Task::batch(tasks)
    }

    /// Região de input e teclado desejados para a superfície de overlay.
    fn desired_overlay_state(&self) -> (OverlayInput, KeyboardInteractivity) {
        let updating = matches!(self.overlays.surface, Overlay::Updating(_));
        let overlay_active = self.overlays.is_open() && !updating;
        let desired = if self.autoclick.is_capturing() {
            OverlayInput::Full
        } else if let Some(menu) = self.overlays.menu_bar_open() {
            let (x, y, width, height) = ui::menu_bar::popup_rect(
                &self.theme,
                menu,
                self.apps.focused_name.as_deref(),
                self.config.top_bar.height,
            );
            OverlayInput::Popup {
                x: x.round() as i32,
                y: y.round() as i32,
                width: width.ceil() as i32,
                height: height.ceil() as i32,
            }
        } else if self.overlays.autoclick_open() {
            let output_width = self
                .dock
                .last_outputs
                .iter()
                .find(|output| output.focused)
                .or_else(|| self.dock.last_outputs.first())
                .map(|output| output.width as f32)
                .unwrap_or(1920.0);
            let (x, y, width, height) = ui::autoclick::popup_rect(
                output_width,
                self.config.top_bar.height,
                self.config.autoclick.mode,
            );
            OverlayInput::Popup {
                x: x.round() as i32,
                y: y.round() as i32,
                width: width.ceil() as i32,
                height: height.ceil() as i32,
            }
        } else if overlay_active {
            OverlayInput::Full
        } else {
            OverlayInput::None
        };

        // O AutoClick usa OnDemand para os campos de texto (espera, limite e
        // editor de script) receberem teclado ao serem clicados sem roubar o
        // foco dos outros aplicativos; durante a captura de coordenada o
        // teclado fica exclusivo para o Esc cancelar.
        let desired_keyboard = if self.autoclick.is_capturing() {
            KeyboardInteractivity::Exclusive
        } else if self.overlays.autoclick_open() {
            KeyboardInteractivity::OnDemand
        } else if overlay_active {
            KeyboardInteractivity::Exclusive
        } else {
            KeyboardInteractivity::None
        };

        (desired, desired_keyboard)
    }

    /// Região de blur da pílula da dock para o estado atual.
    fn desired_dock_blur(&self, update_active: bool) -> Option<ui::dock::DockBlur> {
        // Durante a atualização ou com o Launchpad aberto a dock standalone
        // fica escondida (o Launchpad embute a própria dock).
        if update_active || self.launcher.open {
            return None;
        }
        let surface_width = self
            .dock
            .last_outputs
            .iter()
            .find(|output| output.focused)
            .or_else(|| self.dock.last_outputs.first())
            .map(|output| output.width as f32)
            .unwrap_or(1920.0);
        let metrics = ui::dock::DockMetrics::new(self.config.dock.icon_size);
        metrics.blur_region(
            self.dock.items.len(),
            surface_width,
            self.config.dock.margin,
            self.animations.dock_reveal.value(),
            style::dock_radius(&self.theme),
        )
    }

    /// Mantém as superfícies layer-shell e sincroniza input/teclado.
    ///
    /// A dock, o Launchpad e o overlay são **persistentes**: fechar um painel
    /// só limpa o conteúdo e desliga input/teclado. Assim o compositor não
    /// anima nem deixa um snapshot "fantasma" da superfície a cada abertura.
    pub(super) fn sync_layer_windows(&mut self) -> Task<Message> {
        if !self.layer_shell {
            return Task::none();
        }

        // Mantém o alvo do auto-hide coerente com o estado atual.
        self.sync_dock_reveal();

        // A maioria das mensagens não muda nada nas superfícies; uma chave
        // barata evita refazer cálculos e montar batches vazios a cada tick.
        let dock_present = self
            .layer
            .windows
            .values()
            .any(|kind| *kind == WindowKind::Dock);
        let update_active = matches!(self.overlays.surface, Overlay::Updating(_));
        let dim_active = self.session.dimmed && !self.session.locked && !update_active;
        let dock_full = !update_active
            && !self.launcher.open
            && (self.dock.hovered
                || self.animations.dock_reveal.value() > 0.005
                || !self.dock.autohide);
        let (overlay_input, overlay_keyboard) = self.desired_overlay_state();
        let dock_blur = self.desired_dock_blur(update_active);
        let launcher_blur = self.launcher.open && !update_active;
        let key = LayerSyncKey {
            dock_present,
            dock_io_ready: self.dock.io_ready,
            dock_full,
            launcher_present: self.layer.launcher_window.is_some(),
            launcher_open: self.launcher.open,
            launcher_blur,
            overlay_present: self.layer.overlay_window.is_some(),
            overlay_input,
            overlay_keyboard,
            update_present: self.layer.update_window.is_some(),
            update_active,
            dock_update_hidden: self.dock.update_hidden,
            dock_blur,
            dim_present: self.layer.dim_window.is_some(),
            dim_active,
        };
        if self.layer.sync_key.as_ref() == Some(&key) {
            return Task::none();
        }
        self.layer.sync_key = Some(key);

        let mut tasks = Vec::new();

        // Dock (criada no boot ou aqui, se ainda não existir).
        let dock_id = self
            .layer
            .windows
            .iter()
            .find(|(_, kind)| **kind == WindowKind::Dock)
            .map(|(id, _)| *id);
        let dock_id = match dock_id {
            Some(id) => Some(id),
            None => {
                let id = window::Id::unique();
                self.layer.windows.insert(id, WindowKind::Dock);
                self.dock.io_ready = false;
                self.layer.applied_dock_height =
                    Some(ui::dock::layer_height(&self.config.dock).ceil() as u32);
                self.layer.applied_dock_blur = None;
                tasks.push(Task::done(Message::NewLayerShell {
                    settings: dock_layer_settings(&self.config),
                    id,
                }));
                Some(id)
            }
        };

        // Dock escondida: só a faixa inferior revela ao passar o ponteiro. A
        // região só é trocada depois que a superfície inicializou o
        // `wl_input_region` (evita a ação ser ignorada no primeiro frame).
        if let Some(id) = dock_id {
            if self.dock.io_ready {
                let height = ui::dock::layer_height(&self.config.dock).ceil() as i32;
                if update_active || self.launcher.open {
                    // Tela preta de atualização ou Launchpad aberto: a dock
                    // standalone fica invisível e sem input (o Launchpad já
                    // desenha a própria dock no rodapé; evita dock duplicada).
                    if !self.dock.update_hidden || self.dock.input_full {
                        tasks.push(Task::done(Message::SetInputRegion {
                            id,
                            callback: empty_input_region(),
                        }));
                        self.dock.update_hidden = true;
                        self.dock.input_full = false;
                    }
                } else if self.dock.update_hidden {
                    let callback = if dock_full {
                        dock_pill_input_region(height)
                    } else {
                        dock_reveal_region(height)
                    };
                    tasks.push(Task::done(Message::SetInputRegion { id, callback }));
                    self.dock.update_hidden = false;
                    self.dock.input_full = dock_full;
                } else if dock_full != self.dock.input_full {
                    // Com o ponteiro sobre a dock a região cobre a pílula e a
                    // margem inferior, deixando a folga da sombra clicável para
                    // o que estiver atrás sem causar subir/descer em loop.
                    let callback = if dock_full {
                        dock_pill_input_region(height)
                    } else {
                        dock_reveal_region(height)
                    };
                    tasks.push(Task::done(Message::SetInputRegion { id, callback }));
                    self.dock.input_full = dock_full;
                }
            } else {
                self.dock.io_ready = true;
            }
            // O blur não depende do `wl_input_region` já existente: a ação é
            // enfileirada pelo iced_layershell até a janela ficar pronta.
            if self.layer.applied_dock_blur != dock_blur {
                tasks.push(Task::done(Message::SetBlurRegion {
                    id,
                    callback: dock_blur_region(dock_blur),
                }));
                self.layer.applied_dock_blur = dock_blur;
            }
        }

        // Launchpad persistente, abaixo da barra.
        if self.layer.launcher_window.is_none() {
            let id = window::Id::unique();
            self.layer.launcher_window = Some(id);
            self.layer.launcher_input = self.launcher.open;
            self.layer.applied_launcher_blur = None;
            self.layer.applied_launcher_top =
                Some(self.config.top_bar.height.clamp(24.0, 64.0).ceil() as i32);
            self.layer.windows.insert(id, WindowKind::Launcher);
            tasks.push(Task::done(Message::NewLayerShell {
                settings: launcher_layer_settings(&self.config, self.launcher.open),
                id,
            }));
        } else if let Some(id) = self.layer.launcher_window
            && self.layer.launcher_input != self.launcher.open
        {
            self.layer.launcher_input = self.launcher.open;
            tasks.push(Task::done(Message::SetInputRegion {
                id,
                callback: if self.launcher.open {
                    full_input_region()
                } else {
                    empty_input_region()
                },
            }));
            tasks.push(Task::done(Message::KeyboardInteractivityChange {
                id,
                keyboard_interactivity: if self.launcher.open {
                    KeyboardInteractivity::Exclusive
                } else {
                    KeyboardInteractivity::None
                },
            }));
        }
        if let Some(id) = self.layer.launcher_window
            && self.layer.applied_launcher_blur != Some(launcher_blur)
        {
            tasks.push(Task::done(Message::SetBlurRegion {
                id,
                callback: launcher_blur_region(launcher_blur),
            }));
            self.layer.applied_launcher_blur = Some(launcher_blur);
        }

        // Overlay persistente (menus, Control Center, dock menu e diálogos).
        // Com um menu da barra aberto a região cobre só o retângulo do popup:
        // a barra continua recebendo hover para trocar de menu.
        let overlay_active = self.overlays.is_open() && !update_active;
        if self.layer.overlay_window.is_none() {
            let id = window::Id::unique();
            self.layer.overlay_window = Some(id);
            self.layer.overlay_input = if overlay_active {
                OverlayInput::Full
            } else {
                OverlayInput::None
            };
            self.layer.overlay_keyboard = if overlay_active {
                Some(KeyboardInteractivity::Exclusive)
            } else {
                None
            };
            self.layer.windows.insert(id, WindowKind::Overlay);
            tasks.push(Task::done(Message::NewLayerShell {
                settings: overlay_layer_settings(overlay_active),
                id,
            }));
        } else if let Some(id) = self.layer.overlay_window {
            if self.layer.overlay_input != overlay_input {
                let callback = match overlay_input {
                    OverlayInput::None => empty_input_region(),
                    OverlayInput::Full => full_input_region(),
                    OverlayInput::Popup {
                        x,
                        y,
                        width,
                        height,
                    } => popup_input_region(x, y, width, height),
                };
                tasks.push(Task::done(Message::SetInputRegion { id, callback }));
                self.layer.overlay_input = overlay_input;
            }
            if self.layer.overlay_keyboard != Some(overlay_keyboard) {
                self.layer.overlay_keyboard = Some(overlay_keyboard);
                tasks.push(Task::done(Message::KeyboardInteractivityChange {
                    id,
                    keyboard_interactivity: overlay_keyboard,
                }));
            }
        }

        // Tela de atualização persistente na camada Top: fica abaixo do
        // overlay do Polkit, mas acima de janelas e da barra/dock.
        if self.layer.update_window.is_none() {
            let id = window::Id::unique();
            self.layer.update_window = Some(id);
            self.layer.update_active = update_active;
            self.layer.windows.insert(id, WindowKind::Update);
            tasks.push(Task::done(Message::NewLayerShell {
                settings: update_layer_settings(update_active),
                id,
            }));
        } else if let Some(id) = self.layer.update_window
            && self.layer.update_active != update_active
        {
            self.layer.update_active = update_active;
            tasks.push(Task::done(Message::SetInputRegion {
                id,
                callback: if update_active {
                    full_input_region()
                } else {
                    empty_input_region()
                },
            }));
            let keyboard_interactivity = if update_active {
                KeyboardInteractivity::Exclusive
            } else {
                KeyboardInteractivity::None
            };
            tasks.push(Task::done(Message::KeyboardInteractivityChange {
                id,
                keyboard_interactivity,
            }));
        }

        // Overlay de escurecimento persistente (transparente quando a tela
        // está normal; preto translúcido quando ociosa).
        if self.layer.dim_window.is_none() {
            let id = window::Id::unique();
            self.layer.dim_window = Some(id);
            self.layer.dim_active = dim_active;
            self.layer.windows.insert(id, WindowKind::Dim);
            tasks.push(Task::done(Message::NewLayerShell {
                settings: dim_layer_settings(),
                id,
            }));
        } else {
            self.layer.dim_active = dim_active;
        }

        Task::batch(tasks)
    }

    /// Cada superfície layer-shell recebe só o seu pedaço de UI.
    pub(super) fn view_layer(&self, id: window::Id) -> Element<'_, Message> {
        let updating = matches!(self.overlays.surface, Overlay::Updating(_));
        match self.layer.windows.get(&id) {
            Some(WindowKind::Dock) => {
                // Com o Launchpad aberto a dock standalone some: a dock visível
                // ali é a embutida na superfície do Launchpad (sem duplicar).
                if updating || self.launcher.open {
                    Space::new().width(Length::Fill).height(Length::Fill).into()
                } else {
                    container(ui::dock::view(
                        &self.theme,
                        &self.dock_view(self.animations.dock_reveal.value(), true),
                    ))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
                }
            }
            // Superfície persistente: fechada, ela fica transparente e sem
            // input (a barra continua visível acima dela).
            Some(WindowKind::Launcher) => {
                if self.launcher.open && !updating {
                    self.launcher_element()
                } else {
                    Space::new().width(Length::Fill).height(Length::Fill).into()
                }
            }
            Some(WindowKind::Overlay) => {
                if updating {
                    Space::new().width(Length::Fill).height(Length::Fill).into()
                } else {
                    match self.overlay_content() {
                        Some(overlay) => overlay,
                        None => Space::new().width(Length::Fill).height(Length::Fill).into(),
                    }
                }
            }
            Some(WindowKind::Update) => {
                if updating {
                    match self.overlay_content() {
                        Some(overlay) => overlay,
                        None => Space::new().width(Length::Fill).height(Length::Fill).into(),
                    }
                } else {
                    Space::new().width(Length::Fill).height(Length::Fill).into()
                }
            }
            Some(WindowKind::Dim) => {
                if self.session.dimmed && !self.session.locked && !updating {
                    container(Space::new())
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .style(move |_| container::Style {
                            background: Some(iced::Background::Color(alpha(Color::BLACK, 0.55))),
                            ..container::Style::default()
                        })
                        .into()
                } else {
                    Space::new().width(Length::Fill).height(Length::Fill).into()
                }
            }
            // A superfície inicial do daemon é a barra superior.
            None => {
                if updating {
                    Space::new().width(Length::Fill).height(Length::Fill).into()
                } else {
                    container(ui::top_bar::view(
                        &self.theme,
                        &self.top_bar_view(),
                        &self.config.top_bar,
                    ))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
                }
            }
        }
    }
}

/// Foca o campo de busca do Launchpad ao abrir.
pub(super) fn focus_search() -> Task<Message> {
    iced::widget::operation::focus(ui::launcher::SEARCH_INPUT_ID)
}

/// Foca o campo de nome da pasta do Launchpad em edição.
pub(super) fn focus_folder_name() -> Task<Message> {
    iced::widget::operation::focus(ui::launcher::FOLDER_NAME_INPUT_ID)
}

/// Região de input que cobre a superfície inteira (o compositor recorta à
/// superfície; o retângulo grande evita depender da largura do output).
pub(super) fn full_input_region() -> ActionCallback {
    ActionCallback::new(|region| region.add(0, 0, 1_000_000, 1_000_000))
}

/// Região de input vazia: a superfície fica transparente a cliques.
pub(super) fn empty_input_region() -> ActionCallback {
    ActionCallback::new(|_| {})
}

/// Região de input que cobre apenas a barra superior (deixa a folga da sombra
/// abaixo dela transparente a cliques).
pub(super) fn top_bar_input_region(height: i32) -> ActionCallback {
    ActionCallback::new(move |region| region.add(0, 0, 1_000_000, height.max(1)))
}

/// Região de input da dock visível: exclui a folga superior da sombra.
pub(super) fn dock_pill_input_region(height: i32) -> ActionCallback {
    let top = ui::dock::SHADOW_TOP_ROOM.floor() as i32;
    let body = (height - top).max(1);
    ActionCallback::new(move |region| region.add(0, top, 1_000_000, body))
}

/// Faixa de 4 px na base da superfície: é o que resta clicável quando a dock
/// está escondida e serve de gatilho para revelá-la.
pub(super) fn dock_reveal_region(height: i32) -> ActionCallback {
    let strip = height.clamp(1, 12).min(8);
    ActionCallback::new(move |region| region.add(0, height - strip, 1_000_000, strip))
}

/// Região de input restrita ao popup do menu da barra.
pub(super) fn popup_input_region(x: i32, y: i32, width: i32, height: i32) -> ActionCallback {
    ActionCallback::new(move |region| region.add(x, y, width, height))
}

/// Região de blur da pílula da dock (vazia quando escondida/atualizando).
pub(super) fn dock_blur_region(blur: Option<ui::dock::DockBlur>) -> ActionCallback {
    ActionCallback::new(move |region| {
        if let Some(blur) = blur {
            for (x, y, width, height) in blur.rects() {
                region.add(x, y, width, height);
            }
        }
    })
}

/// Região de blur do fundo do Launchpad: a superfície inteira abaixo da
/// barra superior, limpa quando fechado ou durante a atualização.
pub(super) fn launcher_blur_region(active: bool) -> ActionCallback {
    ActionCallback::new(move |region| {
        if active {
            region.add(0, 0, 1_000_000, 1_000_000);
        }
    })
}
