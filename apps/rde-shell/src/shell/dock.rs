//! Estado da dock: itens derivados, animações, arrasto e auto-hide.

use crate::system;
use crate::ui::{DockItem, DragState, SpringValue};
use iced::Point;
use smallvec::SmallVec;

use super::layer::dock_layer_settings;
use std::time::Instant;

pub struct DockState {
    pub items: SmallVec<[DockItem; 16]>,
    pub hover_anims: SmallVec<[SpringValue; 16]>,
    pub drag: Option<DragState>,
    pub drag_pointer: Option<Point>,
    /// Primeira posição observada do ponteiro durante o arrasto (para saber
    /// se o gesto realmente saiu do clique).
    pub drag_origin_pointer: Option<Point>,
    pub last_anim_tick: Instant,
    pub last_outputs: Vec<system::outputs::Output>,
    pub active_workspace: Option<u32>,
    pub autohide: bool,
    pub hovered: bool,
    /// Último slot de dock sinalizado pelo ponteiro; evita reiniciar molas
    /// quando `DockHover` repete o mesmo índice.
    pub hover_slot: Option<usize>,
    pub hide_pending: bool,
    pub hide_at: Instant,
    pub input_full: bool,
    pub io_ready: bool,
    /// Dock oculta durante a tela preta de atualização.
    pub update_hidden: bool,
}

impl Default for DockState {
    fn default() -> Self {
        Self {
            items: SmallVec::new(),
            hover_anims: SmallVec::new(),
            drag: None,
            drag_pointer: None,
            drag_origin_pointer: None,
            last_anim_tick: Instant::now(),
            last_outputs: Vec::new(),
            active_workspace: None,
            autohide: false,
            hovered: false,
            hover_slot: None,
            hide_pending: false,
            hide_at: Instant::now(),
            input_full: true,
            io_ready: false,
            update_hidden: false,
        }
    }
}

/// Retângulo ocupado pela dock no monitor focado.
#[derive(Debug, Clone, Copy)]
struct DockRect {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
}

/// Decide se uma janela cobre a área da dock no workspace/monitor ativos.
fn window_covers_dock(
    window: &system::windows::WindowInfo,
    output: &system::outputs::Output,
    active_workspace: Option<u32>,
    area: DockRect,
) -> bool {
    if window.minimized {
        return false;
    }
    if !window.all_workspaces
        && let Some(active) = active_workspace
        && window
            .workspace
            .is_some_and(|workspace| workspace != active)
    {
        return false;
    }
    if let Some(name) = &window.output
        && !name.is_empty()
        && name != &output.name
    {
        return false;
    }

    let left = window.x as f32;
    let top = window.y as f32;
    let right = left + window.width as f32;
    let bottom = top + window.height as f32;
    right > area.left && left < area.right && bottom > area.top && top < area.bottom
}

use super::*;

impl Shell {
    /// Commita um arrasto: clique vira lançamento; soltar em outro slot
    /// reordena/fixa; soltar na grade sem movimento abre o app.
    pub(super) fn finish_drag(&mut self) -> Task<Message> {
        let Some(drag) = self.dock.drag.take() else {
            return Task::none();
        };
        self.dock.drag_pointer = None;
        self.dock.drag_origin_pointer = None;

        // Sem movimento é clique: abre/foca o app (não relança um que já roda).
        if !drag.moved {
            return self.activate_app(&drag.id);
        }

        // Soltar sobre um app/pasta do Launchpad cria uma pasta ou adiciona o
        // app à pasta de destino; soltar numa borda reordena a grade/pasta.
        if drag.source == DragSource::Launcher
            && let Some(target) = drag.launcher_over.clone()
        {
            return match target {
                LauncherDropTarget::Before(index) => self.commit_launcher_reorder(&drag.id, index),
                LauncherDropTarget::After(index) => {
                    self.commit_launcher_reorder(&drag.id, index.saturating_add(1))
                }
                other => self.commit_launcher_drop(&drag.id, other),
            };
        }

        // Soltar sobre a dock usa a posição de inserção (0..=n) calculada pelo
        // ponteiro; soltar fora (over = None) cancela.
        if let Some(target) = drag.over {
            self.place_in_dock(&drag.id, target);
            if drag.source == DragSource::Launcher {
                // Trazer um app de dentro de uma pasta para a dock não pode
                // deixá-lo aparecendo também no Launchpad.
                self.config.remove_app_from_folders(&drag.id);
            }
            self.rebuild_dock();
            return self.save_config_async();
        }

        // Arrastar um app de dentro de uma pasta para fora (grade vazia)
        // devolve o app à grade principal.
        if drag.source == DragSource::Launcher {
            return self.unfile_launcher_app(&drag.id);
        }

        Task::none()
    }

    /// Move/fixa `id` na posição de inserção `target` da dock (0..=n, vinda do
    /// ponteiro). Índices depois dos fixados (apps apenas em execução) viram o
    /// fim da lista de fixados.
    pub(super) fn place_in_dock(&mut self, id: &str, target: usize) {
        let index = reorder_pinned_apps(&mut self.config.pinned_apps, id, target);
        tracing::info!(app = %id, index, "app fixado/reordenado na dock");
    }

    /// A dock (molas ou pulo de lançamento) precisa de frames contínuos.
    pub(super) fn dock_animation_active(&self) -> bool {
        !self.apps.launching.is_empty() || self.dock.hover_anims.iter().any(SpringValue::is_active)
    }

    /// Passo único de animação da dock: avança as molas de hover e, se o
    /// compositor não estiver transmitindo eventos ao vivo, consulta as
    /// janelas em segundo plano para saber se o app lançado já abriu.
    pub(super) fn tick_dock_animation(&mut self, now: Instant) -> Task<Message> {
        let dt = now
            .duration_since(self.dock.last_anim_tick)
            .as_secs_f32()
            .clamp(0.001, 0.033);
        self.dock.last_anim_tick = now;

        for spring in &mut self.dock.hover_anims {
            spring.step(dt, DOCK_SPRING_STIFFNESS, DOCK_SPRING_DAMPING);
        }

        if self.apps.launching.is_empty() {
            return Task::none();
        }
        if self.apps.compositor_live {
            // O stream de eventos cobre a abertura/fechamento; aqui só
            // expiramos lançamentos que nunca criaram janela (o pulo não pode
            // prender o driver de frames para sempre).
            self.reconcile_launches(true);
            return Task::none();
        }
        if self.apps.windows_polling
            || now.duration_since(self.apps.last_launch_poll).as_millis() < 250
        {
            return Task::none();
        }
        self.apps.last_launch_poll = now;
        self.apps.windows_polling = true;

        Task::perform(async { system::windows::list() }, Message::WindowsSnapshot)
    }

    /// Decide se a dock deve se esconder: só em layer-shell, e quando alguma
    /// janela visível do workspace ativo cobre o retângulo que a pílula ocupa
    /// no monitor focado.
    pub(super) fn update_dock_autohide(&mut self) {
        if !self.layer_shell {
            self.dock.autohide = false;
            return;
        }
        let Some(output) = self
            .dock
            .last_outputs
            .iter()
            .find(|output| output.focused)
            .or_else(|| self.dock.last_outputs.first())
        else {
            self.dock.autohide = false;
            return;
        };

        let metrics = ui::dock::DockMetrics::new(self.config.dock.icon_size);
        let width = metrics.dock_width(self.dock.items.len());
        let height = metrics.pill_height() + self.config.dock.margin.max(4.0);
        let dock_left = output.x as f32 + (output.width as f32 - width) / 2.0;
        let dock_right = dock_left + width;
        let output_bottom = output.y as f32 + output.height as f32;
        let dock_top = output_bottom - height;

        let active_workspace = self.dock.active_workspace;
        let area = DockRect {
            left: dock_left,
            right: dock_right,
            top: dock_top,
            bottom: output_bottom,
        };
        self.dock.autohide = self
            .apps
            .last_windows
            .iter()
            .any(|window| window_covers_dock(window, output, active_workspace, area));
    }

    /// Leva o tween de revelação da dock para o alvo atual (visível enquanto o
    /// ponteiro está nela, um menu da dock está aberto ou a dock não precisa
    /// se esconder).
    pub(super) fn sync_dock_reveal(&mut self) {
        let hide = self.layer_shell
            && self.dock.autohide
            && !self.dock.hovered
            && !self.dock.hide_pending
            && self.dock.drag.is_none()
            && self.overlays.dock_menu().is_none()
            // A dock standalone fica coberta pelo Launchpad; mantenha-a pronta
            // para aparecer quando ele fechar.
            && !self.launcher.open;
        self.animations
            .dock_reveal
            .set_target(if hide { 0.0 } else { 1.0 }, Instant::now());
    }

    /// Recalcula apenas o que a dock/headerbar derivam do estado. Chamado
    /// quando catálogo, configuração, apps em execução ou foco mudam — nunca
    /// no caminho de `view`.
    pub(super) fn rebuild_dock(&mut self) {
        self.apps.focused_name = self
            .apps
            .focused_app
            .as_deref()
            .map(|id| self.apps.name_for(id));

        let old_items = std::mem::take(&mut self.dock.items);
        let old_anims = std::mem::take(&mut self.dock.hover_anims);
        self.dock.items = self.apps.dock_items(&self.config);

        // Uma mola por item + o launcher no fim. Preserva a mola de cada app
        // pelo id: um app abrindo/fechando não reinicia o hover dos demais.
        let launcher_spring = old_anims
            .get(old_items.len())
            .copied()
            .unwrap_or_else(|| SpringValue::new(0.0));
        let mut hover_anims: SmallVec<[SpringValue; 16]> =
            SmallVec::with_capacity(self.dock.items.len() + 1);
        for item in &self.dock.items {
            let spring = old_items
                .iter()
                .position(|old| old.id == item.id)
                .and_then(|index| old_anims.get(index).copied())
                .unwrap_or_else(|| SpringValue::new(0.0));
            hover_anims.push(spring);
        }
        hover_anims.push(launcher_spring);
        self.dock.hover_anims = hover_anims;

        // Reaplica os alvos de hover nos índices atuais (a lista pode ter
        // mudado); se o slot antigo não existe mais, limpa o hover.
        match self.dock.hover_slot {
            Some(hovered) if hovered < self.dock.hover_anims.len() => {
                for (slot, spring) in self.dock.hover_anims.iter_mut().enumerate() {
                    let target = if slot == hovered {
                        1.0
                    } else if slot.abs_diff(hovered) == 1 {
                        0.32
                    } else {
                        0.0
                    };
                    spring.set_target(target);
                }
            }
            Some(_) => self.dock.hover_slot = None,
            None => {}
        }

        self.rebuild_launcher_results();

        // A largura da dock mudou: pode deixar de caber (ou passar a caber)
        // atrás de uma janela.
        self.update_dock_autohide();
        self.sync_dock_reveal();
    }

    /// Cria a superfície da dock ancorada na base. Só no modo layer-shell.
    pub(super) fn create_dock_task(&mut self) -> Task<Message> {
        if !self.layer_shell {
            return Task::none();
        }
        let id = window::Id::unique();
        self.layer.windows.insert(id, WindowKind::Dock);
        self.dock.io_ready = false;
        self.layer.applied_dock_height =
            Some(ui::dock::layer_height(&self.config.dock).ceil() as u32);
        self.layer.applied_dock_blur = None;
        Task::done(Message::NewLayerShell {
            settings: dock_layer_settings(&self.config),
            id,
        })
    }

    pub(super) fn dock_view(&self, reveal: f32, interactive: bool) -> DockView<'_> {
        DockView {
            items: &self.dock.items,
            config: &self.config.dock,
            launcher_open: self.launcher.open,
            hover_anims: &self.dock.hover_anims,
            launching: &self.apps.launching,
            drag: self.dock.drag.as_ref(),
            reveal,
            interactive,
            layer_shell: self.layer_shell,
        }
    }
}

impl Shell {
    /// Handler do grupo `dock`: recebe apenas as mensagens roteadas por
    /// [`Message::group`](crate::ui::Message::group).
    pub(super) fn handle_dock(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::DockEnter => {
                self.dock.hovered = true;
                self.dock.hide_pending = false;
                self.sync_dock_reveal();
            }
            Message::DockLeave => {
                self.dock.hovered = false;
                // Esconde com um atraso curto: encostar/sair da borda não pode
                // fazer a dock subir e descer em loop.
                if self.layer_shell
                    && self.dock.autohide
                    && self.dock.drag.is_none()
                    && self.overlays.dock_menu().is_none()
                    && !self.launcher.open
                {
                    self.dock.hide_pending = true;
                    self.dock.hide_at = Instant::now() + Duration::from_millis(260);
                } else {
                    self.sync_dock_reveal();
                }
            }
            Message::DockHideTick => {
                if !self.dock.hide_pending {
                    return Task::none();
                }
                if self.dock.hovered || !self.dock.autohide {
                    self.dock.hide_pending = false;
                } else if Instant::now() >= self.dock.hide_at {
                    self.dock.hide_pending = false;
                    self.sync_dock_reveal();
                }
            }
            Message::DockHover(index) => {
                if self.dock.hover_slot != index {
                    self.dock.hover_slot = index;
                    for (slot, spring) in self.dock.hover_anims.iter_mut().enumerate() {
                        let target = match index {
                            Some(hovered) if slot == hovered => 1.0,
                            Some(hovered) if slot.abs_diff(hovered) == 1 => 0.32,
                            _ => 0.0,
                        };
                        spring.set_target(target);
                    }
                    self.dock.last_anim_tick = Instant::now();
                }

                // Ao entrar num slot, usa o índice dele como alvo provisório
                // (o `DockDrop` refina pela posição exata dentro da pílula).
                // O slot visual do lançador fica no fim do vetor de molas,
                // mas na pílula ele está à esquerda: soltar nele insere no
                // início da lista de apps.
                let count = self.dock.items.len();
                if let Some(drag) = &mut self.dock.drag
                    && let Some(slot) = index
                {
                    let target = if slot >= count { 0 } else { slot.min(count) };
                    drag.over = Some(target);
                    let different = match drag.source {
                        DragSource::Launcher => true,
                        DragSource::Dock(origin) => !(target == origin || target == origin + 1),
                    };
                    // Sticky: voltar ao ponto de origem não transforma um
                    // arrasto em clique (evita abrir o app ao cancelar).
                    if different {
                        drag.moved = true;
                    }
                }
            }
            Message::DockDrop(index) => {
                let count = self.dock.items.len();
                let target = index.min(count);
                if let Some(drag) = &mut self.dock.drag {
                    drag.over = Some(target);
                    let different = match drag.source {
                        DragSource::Launcher => true,
                        DragSource::Dock(origin) => !(target == origin || target == origin + 1),
                    };
                    if different {
                        drag.moved = true;
                    }
                }
            }
            Message::DockDropEnd => {
                if let Some(drag) = &mut self.dock.drag {
                    drag.over = None;
                }
            }
            // O piloto do arrasto pode vir do Launchpad ou da própria dock;
            // `DragPointer` só é emitido pela superfície do Launchpad (onde o
            // ghost acompanha o ponteiro), então o movimento para reordenação
            // na dock vem de `DockHover`/`DockDrop`.
            Message::DragPointer(position) => {
                if self.dock.drag.is_some() {
                    self.dock.drag_pointer = Some(position);
                    match self.dock.drag_origin_pointer {
                        None => self.dock.drag_origin_pointer = Some(position),
                        Some(origin) => {
                            let delta = position - origin;
                            if delta.x.abs().max(delta.y.abs()) > 10.0
                                && let Some(drag) = &mut self.dock.drag
                                && drag.source == DragSource::Launcher
                            {
                                drag.moved = true;
                            }
                        }
                    }
                }
            }
            Message::DragStart { id, source } => {
                let over = match source {
                    DragSource::Dock(index) => Some(index),
                    DragSource::Launcher => None,
                };
                self.dock.drag = Some(DragState {
                    id,
                    source,
                    over,
                    launcher_over: None,
                    moved: false,
                });
                self.dock.drag_pointer = None;
                self.dock.drag_origin_pointer = None;
            }
            Message::DragEnd => {
                return self.finish_drag();
            }
            _ => {}
        }
        Task::none()
    }
}

/// Aplica `id` na posição de inserção `target` (0..=n) da lista de fixados,
/// devolvendo o índice final. `target` usa a posição visual da dock antes de
/// remover o item, por isso o ajuste quando ele já estava antes do destino.
fn reorder_pinned_apps(pinned: &mut Vec<String>, id: &str, target: usize) -> usize {
    let existing = pinned
        .iter()
        .position(|pinned_id| pinned_id.eq_ignore_ascii_case(id));
    let mut target = target;
    if let Some(old) = existing {
        pinned.remove(old);
        if old < target {
            target -= 1;
        }
    }
    let index = target.min(pinned.len());
    pinned.insert(index, id.to_string());
    index
}

#[cfg(test)]
mod tests {
    use super::reorder_pinned_apps;

    fn pinned(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_string()).collect()
    }

    #[test]
    fn reorders_pinned_items_before_and_after() {
        let mut list = pinned(&["a", "b", "c"]);
        assert_eq!(reorder_pinned_apps(&mut list, "a", 3), 2);
        assert_eq!(list, pinned(&["b", "c", "a"]));

        let mut list = pinned(&["a", "b", "c"]);
        assert_eq!(reorder_pinned_apps(&mut list, "c", 1), 1);
        assert_eq!(list, pinned(&["a", "c", "b"]));

        // Destino na posição atual não muda nada.
        let mut list = pinned(&["a", "b", "c"]);
        assert_eq!(reorder_pinned_apps(&mut list, "b", 1), 1);
        assert_eq!(list, pinned(&["a", "b", "c"]));
        assert_eq!(reorder_pinned_apps(&mut list, "b", 2), 1);
        assert_eq!(list, pinned(&["a", "b", "c"]));
    }

    #[test]
    fn pins_running_app_at_insertion_index() {
        let mut list = pinned(&["a", "b"]);
        assert_eq!(reorder_pinned_apps(&mut list, "running", 1), 1);
        assert_eq!(list, pinned(&["a", "running", "b"]));

        // Cai no fim dos fixados mesmo quando o alvo é depois de apps que só
        // estão em execução.
        let mut list = pinned(&["a", "b"]);
        assert_eq!(reorder_pinned_apps(&mut list, "a", 4), 1);
        assert_eq!(list, pinned(&["b", "a"]));
    }
}
