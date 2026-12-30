//! Dock flutuante do RocketDesktop.
//!
//! Comportamento baseado na dock do PenguinDE:
//! - cada ícone vive num slot de altura constante, com 14 px reservados para o
//!   deslocamento vertical;
//! - no hover, uma mola física (stiffness 460 / damping 22) ergue o ícone em
//!   até 12 px; os vizinhos sobem 32% desse valor, criando a "onda";
//! - ao lançar um app, o ícone pula em ciclos de 14 px até o compositor
//!   informar que a janela apareceu (ou até o timeout);
//! - o ponto de execução fica fixo embaixo; só o ícone se move;
//! - a área de hover é o slot inteiro (tamanho fixo), então o ícone pode subir
//!   sem o cursor "sair" dele e causar tremor.

use crate::ui::{DockView, DragSource, LaunchedApp, Message};
use iced::widget::float::Float;
use iced::widget::{column, container, mouse_area, row};
use iced::{Alignment, Border, Element, Length, Padding, Vector, mouse};
use rde_core::DockConfig;
use rde_ui::components::DOCK_BOUNCE_ROOM;
use rde_ui::icons;
use rde_ui::prelude::*;

/// Altura reservada para o hover/pulo (igual ao `DOCK_BOUNCE_ROOM`).
const MAX_BOUNCE_PX: f32 = DOCK_BOUNCE_ROOM;
/// Deslocamento máximo do hover.
const MAX_HOVER_LIFT_PX: f32 = 12.0;
/// Espaço entre slots (macOS usa de 8 a 10 px).
const SLOT_GAP: f32 = 9.0;
/// Margem horizontal extra do slot em relação ao ícone.
const SLOT_INSET: f32 = 4.0;
/// Largura do separador vertical entre o lançador e os apps: 1 px de linha +
/// 4 px de padding de cada lado em `divider_sized` + 2 px de padding externo
/// de cada lado em `vertical_separator`.
const SEPARATOR_WIDTH: f32 = 13.0;
/// Folga transparente acima da pílula para a sombra esfumaçar sem recorte.
pub const SHADOW_TOP_ROOM: f32 = 24.0;
/// Duração total de um pulo de lançamento (ativo + pausa).
const LAUNCH_HOP_CYCLE: f32 = 0.78;
/// Parte ativa do ciclo (o restante é a pausa no chão).
const LAUNCH_HOP_ACTIVE: f32 = 0.56;

/// Geometria da dock derivada do tamanho do ícone.
///
/// Fonte única das medidas usadas pelo layout, pelo alvo de drop, pelo
/// posicionamento do menu de contexto e pelo auto-hide. Os padding/gaps estão
/// embutidos para que view e controle nunca divirjam.
#[derive(Debug, Clone, Copy)]
pub struct DockMetrics {
    pub icon_size: f32,
    pub slot_width: f32,
}

impl DockMetrics {
    pub fn new(icon_size: f32) -> Self {
        let icon_size = icon_size.clamp(36.0, 54.0);
        Self {
            icon_size,
            slot_width: icon_size + SLOT_INSET,
        }
    }

    /// Altura do conteúdo do tile (ícone + folga de hover + ponto + espaço).
    pub fn tile_height(self) -> f32 {
        self.icon_size + DOCK_BOUNCE_ROOM + 4.0 + 3.0
    }

    /// Altura da pílula (topo 2 + tile + base 8).
    pub fn pill_height(self) -> f32 {
        2.0 + self.tile_height() + 8.0
    }

    /// Altura da faixa da dock: folga da sombra + pílula + margem.
    pub fn layer_height(self, margin: f32) -> f32 {
        SHADOW_TOP_ROOM + self.pill_height() + margin.max(4.0)
    }

    /// Região arredondada da pílula no espaço da superfície da dock.
    pub fn blur_region(
        self,
        item_count: usize,
        surface_width: f32,
        margin: f32,
        reveal: f32,
        radius: f32,
    ) -> Option<DockBlur> {
        let surface_width = surface_width.round().max(1.0) as i32;
        let surface_height = self.layer_height(margin).ceil().max(1.0) as i32;
        let width = self.dock_width(item_count).round().max(1.0) as i32;
        let height = self.pill_height().round().max(1.0) as i32;
        let x = ((surface_width as f32 - width as f32) / 2.0).round() as i32;
        let base_top = surface_height as f32 - margin.max(4.0) - self.pill_height();
        let offset = (1.0 - reveal.clamp(0.0, 1.0)) * self.layer_height(margin);
        let y = (base_top + offset).round() as i32;
        // Fora da superfície (dock escondida) o compositor não teria nada
        // para desfocar: uma região vazia também limpa o blur anterior.
        if y >= surface_height || y + height <= 0 {
            return None;
        }
        Some(DockBlur {
            x,
            y,
            width,
            height,
            radius: radius.round().max(0.0) as i32,
            surface_width,
            surface_height,
        })
    }

    /// Largura da pílula para `item_count` apps (inclui o lançador).
    pub fn dock_width(self, item_count: usize) -> f32 {
        let children = item_count as f32 + 2.0;
        let content = self.slot_width
            + SEPARATOR_WIDTH
            + item_count as f32 * self.slot_width
            + (children - 1.0) * SLOT_GAP;
        content + 24.0
    }

    fn first_center(self) -> f32 {
        12.0 + self.slot_width + SLOT_GAP + SEPARATOR_WIDTH + SLOT_GAP + self.slot_width / 2.0
    }

    /// Posição de inserção (0..=n) para um `x` local à pílula da dock.
    pub fn drop_index(self, x: f32, item_count: usize) -> usize {
        let step = self.slot_width + SLOT_GAP;
        let first_center = self.first_center();
        let mut target = 0;
        for index in 0..item_count {
            if x > first_center + index as f32 * step {
                target = index + 1;
            } else {
                break;
            }
        }
        target
    }

    /// Centro horizontal (em coordenadas da superfície) do slot `index`.
    pub fn item_center_x(self, index: usize, item_count: usize, surface_width: f32) -> f32 {
        let content_left = (surface_width - self.dock_width(item_count)) / 2.0 + 12.0;
        let first_item = content_left + self.slot_width + SLOT_GAP + SEPARATOR_WIDTH + SLOT_GAP;
        first_item + index as f32 * (self.slot_width + SLOT_GAP) + self.slot_width / 2.0
    }

    /// Distância da base da superfície até logo acima da pílula da dock.
    pub fn menu_bottom_offset(self, margin: f32) -> f32 {
        margin + 2.0 + self.tile_height() + 8.0 + 8.0
    }
}

/// Região de blur da pílula da dock, em coordenadas da superfície.
///
/// A pílula tem cantos arredondados; o `ext-background-effect-v1` recebe
/// retângulos, então ela é teselada em faixas de 1 px nas bordas curvas e uma
/// faixa central (<= 57 retângulos, abaixo do limite de 64 do Pila antes de
/// ele cair para a caixa delimitadora).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DockBlur {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    radius: i32,
    surface_width: i32,
    surface_height: i32,
}

impl DockBlur {
    /// Retângulos da região, já recortados à superfície.
    pub fn rects(self) -> Vec<(i32, i32, i32, i32)> {
        let mut rects = Vec::new();
        if self.width <= 0 || self.height <= 0 {
            return rects;
        }
        let radius = self.radius.clamp(0, self.width.min(self.height) / 2);
        let push = |rects: &mut Vec<(i32, i32, i32, i32)>, x: i32, y: i32, w: i32, h: i32| {
            let x0 = x.max(0);
            let y0 = y.max(0);
            let x1 = (x + w).min(self.surface_width);
            let y1 = (y + h).min(self.surface_height);
            if x1 > x0 && y1 > y0 {
                rects.push((x0, y0, x1 - x0, y1 - y0));
            }
        };

        if radius == 0 {
            push(&mut rects, self.x, self.y, self.width, self.height);
            return rects;
        }

        // As linhas de cima e de baixo usam a mesma meia-corda da circunferência
        // de cada canto; a faixa central fica retangular.
        let radius_f = radius as f32;
        for row in 0..radius {
            let dy = radius_f - (row as f32 + 0.5);
            let chord = (radius_f * radius_f - dy * dy).max(0.0).sqrt();
            let inset = ((radius as f32) - chord).ceil() as i32;
            let inset = inset.clamp(0, radius);
            let w = self.width - 2 * inset;
            if w <= 0 {
                continue;
            }
            let x = self.x + inset;
            push(&mut rects, x, self.y + row, w, 1);
            push(&mut rects, x, self.y + self.height - 1 - row, w, 1);
        }
        let center_height = self.height - 2 * radius;
        if center_height > 0 {
            push(
                &mut rects,
                self.x,
                self.y + radius,
                self.width,
                center_height,
            );
        }
        rects
    }
}

pub fn view<'a>(theme: &'a RdeTheme, data: &DockView<'a>) -> Element<'a, Message> {
    let metrics = DockMetrics::new(data.config.icon_size);
    let base = metrics.icon_size;
    let tile = base;
    let slot_width = metrics.slot_width;

    let hover = |index: usize| {
        data.hover_anims
            .get(index)
            .map(|spring| spring.value)
            .unwrap_or(0.0)
    };

    let mut items = row![].spacing(SLOT_GAP).align_y(Alignment::Center);

    let dragging = data.drag.map(|drag| drag.id.as_str());
    let drop_target = data.drag.and_then(|drag| drag.over);
    let item_count = data.items.len();
    // A posição de inserção (0..=n) afeta o slot que recebe o anel: para
    // inserir "antes" de um item, destaca o item; para anexar no fim (n),
    // destaca o último item.
    let ring_index = drop_target.map(|target| target.min(item_count.saturating_sub(1)));

    let launcher_index = item_count;
    let launcher_hover = hover(launcher_index);
    let launcher = app_tile(
        theme,
        AppTileProps {
            icon: icons::icon(
                icons::grid_apps().clone(),
                (base * 0.56).round(),
                theme.text_primary(),
            ),
            size: tile,
            hovered: launcher_hover > 0.5,
            running: data.launcher_open,
            focused: data.launcher_open,
            lift: launcher_hover * MAX_HOVER_LIFT_PX,
            on_press: Some(Message::ToggleLauncher),
            on_right_press: None,
            tooltip: (!data.layer_shell).then_some("Aplicativos"),
        },
    );
    items = items.push(
        mouse_area(dock_slot(theme, launcher, slot_width, 0.0))
            .on_enter(Message::DockHover(Some(launcher_index)))
            .on_exit(Message::DockHover(None)),
    );
    items = items.push(vertical_separator(theme, base));

    for (index, item) in data.items.iter().enumerate() {
        let is_dragged = dragging == Some(item.id.as_str());
        let factor = if is_dragged { 1.0 } else { hover(index) };
        let hover_lift = if data.config.magnify || is_dragged {
            factor * MAX_HOVER_LIFT_PX
        } else {
            0.0
        };
        let hop = data.launching.get(&item.id).map(launch_hop).unwrap_or(0.0);
        let lift = hop.max(hover_lift);

        let show_running = item.running && (data.config.show_running_indicators || item.focused);
        let tile = app_tile(
            theme,
            AppTileProps {
                icon: app_icon_resolved(theme, &item.icon, base - 4.0),
                size: tile,
                hovered: factor > 0.5,
                running: show_running,
                focused: item.focused,
                lift,
                on_press: None,
                on_right_press: None,
                tooltip: (!data.layer_shell).then_some(item.name.as_str()),
            },
        );

        // O item arrastado "descola" da dock: sobe com a mola e cresce um
        // pouco, como se estivesse na mão.
        let tile: Element<'a, Message> = if is_dragged {
            Float::new(tile).scale(1.08).into()
        } else {
            tile
        };

        // O destino do arrasto é indicado por um anel no slot que receberá o
        // app (sem inserir um elemento, para não deslocar o layout). O item
        // arrastado não recebe anel: ele já está "na mão" (levantado e maior).
        let highlight = if ring_index == Some(index) && !is_dragged {
            1.0
        } else {
            0.0
        };

        // O `mouse_area` abraça o slot de tamanho fixo (e não o ícone que se
        // move). Pressionar inicia o arrasto; soltar sobre a dock commita o
        // movimento (abrir, reordenar ou fixar). O botão direito abre o menu
        // de contexto do app na superfície de overlay (a dock é baixa demais
        // para um dropdown próprio).
        items = items.push(
            mouse_area(dock_slot(theme, tile, slot_width, highlight))
                .on_press(Message::DragStart {
                    id: item.id.clone(),
                    source: DragSource::Dock(index),
                })
                .on_right_press(Message::DockMenuOpen {
                    id: item.id.clone(),
                    index,
                })
                .on_enter(Message::DockHover(Some(index)))
                .on_exit(Message::DockHover(None))
                .interaction(mouse::Interaction::Pointer),
        );
    }

    let pill = container(items)
        .padding(Padding {
            top: 2.0,
            right: 12.0,
            bottom: 8.0,
            left: 12.0,
        })
        .style(move |_| style::dock(theme));

    // A pílula inteira é a área de drop: o ponteiro em qualquer ponto (inclusive
    // vãos e padding) resolve para a posição de inserção mais próxima. Sair da
    // pílula cancela o alvo.
    let pill: Element<'a, Message> = mouse_area(pill)
        .on_move(move |point| Message::DockDrop(metrics.drop_index(point.x, item_count)))
        .on_exit(Message::DockDropEnd)
        .into();

    // A pílula vive numa faixa da altura exata da superfície da dock (ou da
    // faixa reservada no Launchpad). O auto-hide desloca essa faixa para baixo
    // com o `Float`; a área de hover continua sendo a faixa inteira.
    let layer = container(column![pill])
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::End)
        .padding(Padding {
            top: 0.0,
            right: 0.0,
            bottom: data.config.margin.max(4.0),
            left: 0.0,
        });

    let offset = (1.0 - data.reveal.clamp(0.0, 1.0)) * metrics.layer_height(data.config.margin);
    let floating = Float::new(layer).translate(move |_, _| Vector::new(0.0, offset));

    let area = container(floating)
        .width(Length::Fill)
        .height(Length::Fixed(metrics.layer_height(data.config.margin)));

    let area = if data.interactive {
        mouse_area(area)
            .on_enter(Message::DockEnter)
            .on_exit(Message::DockLeave)
            .on_release(Message::DragEnd)
    } else {
        mouse_area(area).on_release(Message::DragEnd)
    };

    // No preview a faixa fica ancorada na base do desktop; em layer-shell a
    // superfície já tem exatamente essa altura.
    container(area)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Alignment::End)
        .into()
}

/// Altura da faixa da dock: a pílula (ícone + folga de hover + ponto e
/// paddings) mais a margem até a borda da tela.
pub fn layer_height(config: &DockConfig) -> f32 {
    DockMetrics::new(config.icon_size).layer_height(config.margin)
}

/// Centro horizontal (em coordenadas da superfície) do slot `index`.
///
/// Espelha o layout de [`view`]: a pílula é centralizada, tem 12 px de padding
/// lateral, um slot do lançador, o separador e os slots dos apps com
/// `SLOT_GAP` entre eles. Usado para ancorar o menu de contexto sobre o ícone.
pub fn item_center_x(index: usize, item_count: usize, icon_size: f32, surface_width: f32) -> f32 {
    DockMetrics::new(icon_size).item_center_x(index, item_count, surface_width)
}

/// Distância da base da superfície até logo acima da pílula da dock (onde o
/// menu de contexto deve terminar, com uma folga).
pub fn menu_bottom_offset(icon_size: f32, margin: f32) -> f32 {
    DockMetrics::new(icon_size).menu_bottom_offset(margin)
}

/// Slot de largura fixa; a altura é a do conteúdo + 14 px de folga reservada
/// dentro do próprio `app_tile`. `highlight` (0..1, vindo da mola de hover)
/// desenha o anel de destino do arrasto sem alterar o layout.
fn dock_slot<'a>(
    theme: &'a RdeTheme,
    content: impl Into<Element<'a, Message>>,
    width: f32,
    highlight: f32,
) -> iced::widget::container::Container<'a, Message> {
    let highlight = highlight.clamp(0.0, 1.0);
    container(content)
        .width(Length::Fixed(width))
        .align_x(Alignment::Center)
        .style(move |_| container::Style {
            border: if highlight > 0.01 {
                Border {
                    color: alpha(theme.accent(), 0.85 * highlight),
                    width: 1.5 * highlight,
                    radius: 14.0.into(),
                }
            } else {
                Border::default()
            },
            ..container::Style::default()
        })
}

/// Pulo contínuo enquanto o app abre: 14 px, ida e volta com desaceleração
/// suave, seguido de uma pausa curta no chão (ciclo de 0.78 s).
fn launch_hop(launch: &LaunchedApp) -> f32 {
    let cycle = launch.started.elapsed().as_secs_f32() % LAUNCH_HOP_CYCLE;
    if cycle >= LAUNCH_HOP_ACTIVE {
        return 0.0;
    }
    let u = (cycle / LAUNCH_HOP_ACTIVE).clamp(0.0, 1.0);
    let shaped = u.powf(0.72);
    (shaped * std::f32::consts::PI).sin() * MAX_BOUNCE_PX
}

#[cfg(test)]
mod tests {
    use super::{DockBlur, DockMetrics};

    #[test]
    fn drop_index_uses_item_centers() {
        let metrics = DockMetrics::new(46.0);
        let step = metrics.slot_width + 9.0;
        let first = metrics.first_center();

        assert_eq!(metrics.drop_index(0.0, 3), 0);
        assert_eq!(metrics.drop_index(first - 0.1, 3), 0);
        assert_eq!(metrics.drop_index(first + 0.1, 3), 1);
        assert_eq!(metrics.drop_index(first + step - 0.1, 3), 1);
        assert_eq!(metrics.drop_index(first + step + 0.1, 3), 2);
        assert_eq!(metrics.drop_index(first + 2.0 * step + 0.1, 3), 3);
        assert_eq!(metrics.drop_index(first + 3.0 * step + 10.0, 3), 3);
        assert_eq!(metrics.drop_index(999.0, 0), 0);
    }

    #[test]
    fn blur_region_is_rounded_and_bounded() {
        let metrics = DockMetrics::new(46.0);
        let blur = metrics
            .blur_region(4, 1920.0, 12.0, 1.0, 24.0)
            .expect("visible dock has a blur region");
        let rects = blur.rects();
        assert!(rects.len() <= 64, "{} retângulos", rects.len());
        assert_eq!(rects.len(), 49);
        // As linhas dos cantos são mais estreitas que a faixa central e tudo
        // fica dentro da superfície.
        let width = metrics.dock_width(4).round() as i32;
        for &(x, y, w, h) in &rects {
            assert!(x >= 0 && y >= 0);
            assert!(x + w <= 1920 && y + h <= metrics.layer_height(12.0).ceil() as i32);
            assert!(w <= width);
            if y == blur.y || y == blur.y + blur.height - 1 {
                assert!(w < width);
            }
        }
        // Escondida (deslocada para fora da superfície) não desfoca nada.
        assert!(metrics.blur_region(4, 1920.0, 12.0, 0.0, 24.0).is_none());
        // Raio zero vira um único retângulo.
        let square = DockBlur { radius: 0, ..blur };
        assert_eq!(square.rects().len(), 1);
        // O maior raio do tema ainda cabe no limite do compositor.
        let big = metrics
            .blur_region(4, 1920.0, 12.0, 1.0, 28.0)
            .expect("visible dock has a blur region");
        assert_eq!(big.rects().len(), 57);
        assert!(big.rects().len() < 64);
    }

    #[test]
    fn dock_width_matches_item_centers() {
        let metrics = DockMetrics::new(46.0);
        let surface_width = 1920.0;
        let pill_left = (surface_width - metrics.dock_width(4)) / 2.0;
        // Largura real da pílula: 12 px de padding + lançador + separador
        // (13 px) + 4 slots + 5 espaçamentos de 9 px + 12 px de padding.
        assert_eq!(
            metrics.dock_width(4),
            24.0 + metrics.slot_width + 13.0 + 4.0 * metrics.slot_width + 5.0 * 9.0
        );
        for index in 0..4 {
            // `item_center_x` está em coordenadas da superfície; `drop_index`
            // usa coordenadas locais à pílula.
            let center = metrics.item_center_x(index, 4, surface_width) - pill_left;
            // O centro do slot i cai exatamente na fronteira entre inserir
            // antes (i) e depois (i+1) do item.
            assert_eq!(metrics.drop_index(center - 0.1, 4), index);
            assert_eq!(metrics.drop_index(center + 0.1, 4), index + 1);
        }
    }
}

fn vertical_separator<'a>(theme: &'a RdeTheme, icon_size: f32) -> Element<'a, Message> {
    let height = (icon_size * 0.60).clamp(18.0, 30.0);
    container(divider_sized(theme, height))
        .padding(Padding {
            top: MAX_BOUNCE_PX,
            bottom: 7.0,
            left: 2.0,
            right: 2.0,
        })
        .align_y(Alignment::Center)
        .into()
}
