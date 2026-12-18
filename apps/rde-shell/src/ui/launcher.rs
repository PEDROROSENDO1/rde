//! Launchpad em tela cheia, inspirado no visual do PenguinDE.
//!
//! Estrutura: scrim escuro, busca centralizada e grade de 7 colunas paginada
//! com indicador de páginas. O layout se adapta à altura da janela (4 ou 5
//! linhas) para manter ícones, rótulos e espaçamentos consistentes.

use crate::ui::{DragSource, Message};
use iced::widget::{Space, column, container, mouse_area, responsive, row, stack, text_input};
use iced::{Alignment, Background, Border, Element, Length, Padding, Point, Size};
use rde_core::{AppCatalog, DesktopApp, truncate_label};
use rde_ui::icons::{self, AppIcon};
use rde_ui::prelude::*;
use std::collections::{HashMap, HashSet};

const COLS: usize = 7;
/// Tamanho do "fantasma" do app que acompanha o ponteiro no arrasto.
const GHOST_SIZE: f32 = 60.0;
/// Folga interna do tile (borda → conteúdo).
const TILE_PAD: f32 = 4.0;
/// Espaço entre o ícone e o rótulo.
const ICON_GAP: f32 = 6.0;
/// Espaço entre o rótulo e o ponto de execução.
const DOT_GAP: f32 = 4.0;
/// Diâmetro do ponto de execução.
const DOT_SIZE: f32 = 4.0;

/// ID do campo de busca: o shell usa `Task::focus` ao abrir o Launchpad.
pub const SEARCH_INPUT_ID: &str = "rde_launchpad_search";

#[derive(Debug, Clone, Copy)]
struct Metrics {
    tile_w: f32,
    tile_h: f32,
    icon: f32,
    icon_box: f32,
    col_gap: f32,
    row_gap: f32,
    top_pad: f32,
    bottom_pad: f32,
    rows: usize,
}

impl Metrics {
    fn for_size(size: Size) -> Self {
        // 5 linhas só entram quando sobra espaço de verdade: grade (5 tiles +
        // 4 gaps) + busca + indicador + paddings ≈ 792 px de altura. A largura
        // mínima evita a grade grande (944 px + paddings) estourar as laterais.
        if size.height >= 820.0 && size.width >= 1024.0 {
            Self {
                tile_w: 116.0,
                tile_h: 108.0,
                icon: 58.0,
                icon_box: 64.0,
                col_gap: 22.0,
                row_gap: 18.0,
                top_pad: 32.0,
                bottom_pad: 20.0,
                rows: 5,
            }
        } else {
            Self {
                tile_w: 102.0,
                tile_h: 96.0,
                icon: 46.0,
                icon_box: 52.0,
                col_gap: 16.0,
                row_gap: 10.0,
                top_pad: 24.0,
                bottom_pad: 18.0,
                rows: 4,
            }
        }
    }

    fn per_page(self) -> usize {
        COLS * self.rows
    }

    fn grid_width(self) -> f32 {
        COLS as f32 * self.tile_w + (COLS - 1) as f32 * self.col_gap
    }
}

/// Grade do Launchpad com a dock embutida no rodapé.
// `catalog`, `icons`, `results` etc. são fatias emprestadas do shell; agrupá-las
// num struct só criaria uma alocação/indireção por frame sem ganho.
#[allow(clippy::too_many_arguments)]
pub fn view<'a>(
    theme: &'a RdeTheme,
    catalog: &'a AppCatalog,
    icons: &'a HashMap<String, AppIcon>,
    results: &'a [usize],
    query: &'a str,
    page: usize,
    running: &'a HashSet<String>,
    dragging: Option<&'a str>,
    drag_pointer: Option<Point>,
    dock: Element<'a, Message>,
    appear: f32,
) -> Element<'a, Message> {
    let appear = appear.clamp(0.0, 1.0);
    let body = responsive(move |size| {
        let metrics = Metrics::for_size(size);
        let per_page = metrics.per_page().max(1);
        let total = results.len();
        let total_pages = if total == 0 {
            1
        } else {
            total.div_ceil(per_page)
        };
        let page = page.min(total_pages.saturating_sub(1));
        let start = page * per_page;
        let end = (start + per_page).min(total);

        let search = mouse_area(search_bar(theme, query))
            .on_press(Message::Noop)
            .into();

        let grid: Element<'a, Message> = if start >= end {
            empty_state(theme)
        } else {
            app_grid(
                theme,
                catalog,
                &results[start..end],
                icons,
                metrics,
                running,
                dragging,
            )
        };

        let pager: Element<'a, Message> = if total_pages > 1 {
            page_dots(theme, page, total_pages)
        } else {
            Space::new().height(Length::Fixed(24.0)).into()
        };

        let body = column![
            header(search),
            Space::new().height(Length::Fill),
            grid,
            Space::new().height(Length::Fill),
            pager,
        ]
        .align_x(Alignment::Center)
        .width(Length::Fill)
        .height(Length::Fill);

        // Ao abrir, a grade desce alguns pixels e assenta; a dock fica parada.
        let content = container(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding {
                top: metrics.top_pad + (1.0 - appear) * 18.0,
                right: 32.0,
                bottom: metrics.bottom_pad,
                left: 32.0,
            });

        // Entrar na grade cancela um alvo da dock (arrasto de volta).
        mouse_area(content)
            .on_enter(Message::DockHover(None))
            .into()
    });

    let content = column![body, dock]
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center);

    let content = container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            // Fundo opaco desde o primeiro frame: um fade deixaria o desktop
            // (papel de parede e saudação) aparecer atrás da grade durante a
            // abertura. A animação fica só no conteúdo.
            background: Some(Background::Color(mix(
                color_rgba(theme.tokens.surfaces.window_bg_rgba),
                theme.accent(),
                0.05,
            ))),
            ..container::Style::default()
        });

    // Em arrasto, rastreia o ponteiro na superfície para o ghost do app
    // acompanhar o cursor (o `on_move` só existe durante o arrasto, então não
    // há mensagens extras em hover normal).
    let content = if dragging.is_some() {
        mouse_area(content)
            .on_move(Message::DragPointer)
            .on_release(Message::DragEnd)
    } else {
        mouse_area(content).on_release(Message::DragEnd)
    };

    // O ghost fica numa camada acima de tudo (inclusive da dock embutida). Ele
    // é desenhado um pouco acima do ponteiro: assim o anel de destino na dock
    // continua visível embaixo e parece que o app está sendo carregado.
    let (ghost_left, ghost_top) = match (dragging, drag_pointer) {
        (Some(_), Some(pointer)) => (
            (pointer.x - GHOST_SIZE / 2.0).max(0.0),
            (pointer.y - GHOST_SIZE - 10.0).max(0.0),
        ),
        _ => (0.0, 0.0),
    };
    let ghost: Element<'a, Message> = match (dragging, drag_pointer) {
        (Some(id), Some(_)) => drag_ghost(theme, icons, id),
        _ => Space::new().into(),
    };
    let ghost_layer = container(ghost)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Start)
        .align_y(Alignment::Start)
        .padding(Padding {
            top: ghost_top,
            right: 0.0,
            bottom: 0.0,
            left: ghost_left,
        });

    stack![content, ghost_layer].into()
}

/// Ícone do app "na mão" do usuário durante o arrasto.
fn drag_ghost<'a>(
    theme: &'a RdeTheme,
    icons: &'a HashMap<String, AppIcon>,
    id: &str,
) -> Element<'a, Message> {
    let icon = match icons.get(id) {
        Some(icon) => app_icon_resolved(theme, icon, 40.0),
        None => app_icon_resolved(
            theme,
            &AppIcon::Fallback(icons::app_fallback_icon(id)),
            40.0,
        ),
    };

    container(icon)
        .width(Length::Fixed(GHOST_SIZE))
        .height(Length::Fixed(GHOST_SIZE))
        .center_x(Length::Fixed(GHOST_SIZE))
        .center_y(Length::Fixed(GHOST_SIZE))
        .style(move |_| style::popover(theme))
        .into()
}

fn header<'a>(search: Element<'a, Message>) -> Element<'a, Message> {
    row![
        Space::new().width(Length::Fill),
        search,
        Space::new().width(Length::Fill),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn search_bar<'a>(theme: &'a RdeTheme, query: &str) -> Element<'a, Message> {
    let input = text_input("Buscar aplicativos", query)
        .id(SEARCH_INPUT_ID)
        .font(ui_font(&theme.tokens))
        .size(14.0)
        .width(Length::Fill)
        .on_input(Message::LauncherQueryChanged)
        .on_submit(Message::LauncherSubmit)
        .padding(Padding {
            top: 9.0,
            right: 40.0,
            bottom: 9.0,
            left: 40.0,
        })
        .style(move |_, _| style::text_input(theme, 999.0));

    let input = container(input)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Alignment::Center);

    let left = container(icons::icon(
        icons::search().clone(),
        15.0,
        theme.text_muted(),
    ))
    .width(Length::Fill)
    .height(Length::Fill)
    .align_x(Alignment::Start)
    .align_y(Alignment::Center)
    .padding([0, 14]);

    let clear: Element<'a, Message> = if query.is_empty() {
        Space::new().width(Length::Fixed(22.0)).into()
    } else {
        let icon = container(button_align(
            icons::icon(icons::x().clone(), 11.0, theme.text_muted()),
            Alignment::Center,
        ))
        .width(Length::Fixed(20.0))
        .height(Length::Fixed(20.0));

        pressable(
            icon,
            Some(Message::LauncherClearQuery),
            move |hover, press| container::Style {
                background: Some(Background::Color(alpha(
                    theme.text_primary(),
                    0.08 + hover * 0.08 + press * 0.06,
                ))),
                border: Border {
                    radius: 999.0.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            },
        )
    };

    let right = container(row![clear].align_y(Alignment::Center))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::End)
        .align_y(Alignment::Center)
        .padding([0, 12]);

    container(
        stack![input, left, right]
            .width(Length::Fixed(360.0))
            .height(Length::Fixed(40.0)),
    )
    .width(Length::Fixed(360.0))
    .height(Length::Fixed(40.0))
    .into()
}

fn app_grid<'a>(
    theme: &'a RdeTheme,
    catalog: &'a AppCatalog,
    indexes: &[usize],
    icons: &'a HashMap<String, AppIcon>,
    metrics: Metrics,
    running: &HashSet<String>,
    dragging: Option<&'a str>,
) -> Element<'a, Message> {
    let mut grid = column![]
        .spacing(metrics.row_gap)
        .align_x(Alignment::Start)
        .width(Length::Fixed(metrics.grid_width()));

    for chunk in indexes.chunks(COLS) {
        let mut line = row![].spacing(metrics.col_gap).align_y(Alignment::Center);
        for &index in chunk {
            let Some(app) = catalog.apps().get(index) else {
                continue;
            };
            line = line.push(launcher_tile(
                theme,
                app,
                icons,
                metrics,
                running.contains(&app.id),
                dragging == Some(app.id.as_str()),
            ));
        }

        // A última linha quase nunca fecha as 7 colunas. Centralizar a linha
        // dentro da largura total da grade evita que os apps "pendam" para a
        // esquerda e mantém o bloco opticamente alinhado com o resto da grade.
        grid = grid.push(
            container(line)
                .width(Length::Fixed(metrics.grid_width()))
                .align_x(Alignment::Center),
        );
    }

    container(grid)
        .width(Length::Fixed(metrics.grid_width()))
        .align_x(Alignment::Center)
        .into()
}

fn launcher_tile<'a>(
    theme: &'a RdeTheme,
    app: &'a DesktopApp,
    icons: &'a HashMap<String, AppIcon>,
    metrics: Metrics,
    running: bool,
    dragging: bool,
) -> Element<'a, Message> {
    let (label, _) = truncate_label(&app.name, 16);
    let icon = match icons.get(&app.id) {
        Some(icon) => app_icon_resolved(theme, icon, metrics.icon),
        // O catálogo de ícones é resolvido em background. Até ele chegar, usa
        // o fallback estático em vez de fazer I/O de ícone no `view`.
        None => app_icon_resolved(
            theme,
            &icons::AppIcon::Fallback(icons::app_fallback_icon(&app.id)),
            metrics.icon,
        ),
    };

    let icon_box = container(icon)
        .width(Length::Fixed(metrics.icon_box))
        .height(Length::Fixed(metrics.icon_box))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center);

    // O ponto reserva altura mesmo quando o app está parado; assim o rótulo
    // não sobe/desce conforme o estado de execução.
    let dot = container(Space::new())
        .width(Length::Fixed(DOT_SIZE))
        .height(Length::Fixed(DOT_SIZE))
        .style(move |_| container::Style {
            background: running.then(|| Background::Color(theme.accent())),
            border: Border {
                radius: 999.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        });

    // `Length::Fill` no rótulo e na coluna garante que o conteúdo ocupe a
    // largura inteira do tile; sem isso cada app criava uma coluna do tamanho
    // do seu texto e o conjunto ficava deslocado para a esquerda.
    let content = column![
        icon_box,
        Space::new().height(ICON_GAP),
        iced::widget::text(label)
            .size(12.0)
            .font(ui_font(&theme.tokens))
            .color(theme.text_primary())
            .width(Length::Fill)
            .align_x(iced::alignment::Horizontal::Center)
            .wrapping(iced::widget::text::Wrapping::None),
        Space::new().height(DOT_GAP),
        dot,
    ]
    .width(Length::Fill)
    .align_x(Alignment::Center)
    .spacing(0.0);

    // O `button` posiciona o conteúdo no canto superior esquerdo; este
    // container centraliza o bloco inteiro (ícone + rótulo + ponto) tanto na
    // horizontal quanto na vertical.
    let content = container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center);

    let tile = container(content)
        .width(Length::Fixed(metrics.tile_w))
        .height(Length::Fixed(metrics.tile_h))
        .padding(TILE_PAD);

    // Pressionar começa um arrasto; soltar sobre a dock fixa o app, e soltar
    // na grade abre o app (tratado pelo `DragEnd` da superfície). Enquanto o
    // arrasto está ativo o tile fica tingido de accent — o tile continua na
    // grade, então este é o indicador de "o que está na mão".
    Pressable::new(tile, None::<Message>, move |hover, press| {
        if dragging {
            container::Style {
                background: Some(Background::Color(alpha(
                    theme.accent(),
                    0.16 + 0.05 * hover,
                ))),
                text_color: Some(theme.text_primary()),
                border: Border {
                    color: alpha(theme.accent(), 0.55),
                    width: 1.0,
                    radius: 18.0.into(),
                },
                ..container::Style::default()
            }
        } else {
            container::Style {
                background: Some(Background::Color(alpha(
                    theme.text_primary(),
                    0.09 * hover + 0.06 * press,
                ))),
                text_color: Some(theme.text_primary()),
                border: Border {
                    radius: 18.0.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            }
        }
    })
    .on_press_start(Message::DragStart {
        id: app.id.clone(),
        source: DragSource::Launcher,
    })
    .into()
}

fn empty_state<'a>(theme: &'a RdeTheme) -> Element<'a, Message> {
    column![
        icons::icon(
            icons::search().clone(),
            34.0,
            alpha(theme.text_primary(), 0.35)
        ),
        Space::new().height(10),
        strong(
            theme,
            "Nenhum aplicativo encontrado",
            16.0,
            theme.text_primary()
        ),
        text(
            theme,
            "Experimente buscar por outro nome.",
            13.0,
            theme.text_muted()
        ),
    ]
    .spacing(8)
    .align_x(Alignment::Center)
    .into()
}

fn page_dots<'a>(theme: &'a RdeTheme, page: usize, total: usize) -> Element<'a, Message> {
    let mut dots = row![].spacing(6).align_y(Alignment::Center);

    for index in 0..total {
        let active = index == page;
        let width = if active { 18.0 } else { 7.0 };
        let dot = container(
            Space::new()
                .width(Length::Fixed(width))
                .height(Length::Fixed(6.0)),
        )
        .padding([4, 3]);

        dots = dots.push(pressable(
            dot,
            Some(Message::LauncherPage(index)),
            move |hover, press| {
                let base: f32 = if active { 0.92 } else { 0.32 };
                let a = (base + hover * 0.22 + press * 0.12).min(1.0);
                container::Style {
                    background: Some(Background::Color(alpha(theme.text_primary(), a))),
                    border: Border {
                        radius: 999.0.into(),
                        ..Border::default()
                    },
                    ..container::Style::default()
                }
            },
        ));
    }

    container(dots)
        .padding(Padding::from([4.0, 10.0]))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.text_primary(), 0.05))),
            border: Border {
                width: 1.0,
                radius: 999.0.into(),
                color: alpha(theme.text_primary(), 0.08),
            },
            ..container::Style::default()
        })
        .into()
}
