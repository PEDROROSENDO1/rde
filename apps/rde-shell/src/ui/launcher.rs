//! Launchpad em tela cheia, inspirado no visual do PenguinDE.
//!
//! Estrutura: scrim escuro, busca centralizada e grade de 7 colunas paginada
//! com indicador de páginas. O layout se adapta à altura da janela (4 ou 5
//! linhas) para manter ícones, rótulos e espaçamentos consistentes. Inclui
//! pastas: arrastar um app sobre outro cria uma pasta, e apps podem ser
//! movidos para dentro/fora dela.

use crate::ui::{
    DragSource, DragState, FolderNameEdit, LauncherDropTarget, LauncherEntry, Message,
};
use iced::widget::{Space, column, container, mouse_area, responsive, row, stack, text_input};
use iced::{Alignment, Background, Border, Element, Length, Padding, Point, Size};
use rde_core::{AppCatalog, DesktopApp, LaunchpadFolder, RdeConfig, truncate_label};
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
/// ID do campo de nome da pasta em edição.
pub const FOLDER_NAME_INPUT_ID: &str = "rde_launchpad_folder_name";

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
#[allow(clippy::too_many_arguments)]
pub fn view<'a>(
    theme: &'a RdeTheme,
    catalog: &'a AppCatalog,
    icons: &'a HashMap<String, AppIcon>,
    entries: &'a [LauncherEntry],
    query: &'a str,
    page: usize,
    running: &'a HashSet<String>,
    drag: Option<&'a DragState>,
    drag_pointer: Option<Point>,
    open_folder: Option<&'a LaunchpadFolder>,
    folder_edit: Option<&'a FolderNameEdit>,
    config: &'a RdeConfig,
    dock: Element<'a, Message>,
    appear: f32,
) -> Element<'a, Message> {
    let appear = appear.clamp(0.0, 1.0);
    let body = responsive(move |size| {
        let metrics = Metrics::for_size(size);
        let per_page = metrics.per_page().max(1);
        let total = entries.len();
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
                icons,
                config,
                entries,
                start,
                end,
                metrics,
                running,
                drag,
                query.trim().is_empty(),
                open_folder.is_some() && query.trim().is_empty(),
            )
        };

        let pager: Element<'a, Message> = if total_pages > 1 {
            mouse_area(page_dots(theme, page, total_pages))
                .on_press(Message::Noop)
                .into()
        } else {
            Space::new().height(Length::Fixed(24.0)).into()
        };

        let folder_header: Option<Element<'a, Message>> = if query.trim().is_empty() {
            open_folder.map(|folder| {
                let visible_apps = folder
                    .apps
                    .iter()
                    .filter(|id| !config.is_app_hidden(id) && catalog.index_of(id).is_some())
                    .count();
                mouse_area(folder_header_view(theme, folder, folder_edit, visible_apps))
                    .on_press(Message::Noop)
                    .into()
            })
        } else {
            None
        };

        let mut body = column![header(search)];
        if let Some(folder_header) = folder_header {
            body = body.push(Space::new().height(12)).push(folder_header);
        }
        let body = body
            .push(Space::new().height(Length::Fill))
            .push(grid)
            .push(Space::new().height(Length::Fill))
            .push(pager)
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .height(Length::Fill);

        // Ao abrir, a grade desce alguns pixels e assenta; a dock fica parada.
        let content = container(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding {
                top: metrics.top_pad + (1.0 - appear) * 12.0,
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

    // O fundo do Launchpad tem opacidade própria (derivada de `[blur]
    // opacity`); a camada fica opaca no compositor para que ícones e rótulos
    // não percam brilho. O blur do Pila aparece atrás desse fundo translúcido.
    let backdrop = style::with_blur_opacity(
        theme,
        mix(
            color_rgba(theme.tokens.surfaces.window_bg_rgba),
            theme.accent(),
            0.05,
        ),
    );
    let content = container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(backdrop)),
            ..container::Style::default()
        });

    let dragging = drag.map(|drag| drag.id.as_str());

    // Em arrasto, rastreia o ponteiro na superfície para o ghost do app
    // acompanhar o cursor (o `on_move` só existe durante o arrasto, então não
    // há mensagens extras em hover normal). Clicar no vazio (fora de tiles,
    // busca, cabeçalho de pasta, paginação e dock) fecha o Launchpad: esses
    // widgets capturam o press antes que ele chegue a esta área de fundo.
    let content = if dragging.is_some() {
        mouse_area(content)
            .on_press(Message::CloseOverlays)
            .on_move(Message::DragPointer)
            .on_release(Message::DragEnd)
    } else {
        mouse_area(content)
            .on_press(Message::CloseOverlays)
            .on_release(Message::DragEnd)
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

fn folder_header_view<'a>(
    theme: &'a RdeTheme,
    folder: &'a LaunchpadFolder,
    edit: Option<&'a FolderNameEdit>,
    visible_apps: usize,
) -> Element<'a, Message> {
    let editing = edit.filter(|edit| edit.folder_id == folder.id);

    let back = text_button(
        theme,
        "Voltar",
        ButtonTone::Ghost,
        Some(Message::LauncherCloseFolder),
    );

    let mut content = row![
        back,
        Space::new().width(10),
        icon_badge(theme, icons::folder().clone(), true, 34.0),
        Space::new().width(8),
    ]
    .align_y(Alignment::Center)
    .spacing(4);

    if let Some(edit) = editing {
        let input = text_input("Nome da pasta", &edit.draft)
            .id(FOLDER_NAME_INPUT_ID)
            .font(ui_font(&theme.tokens))
            .size(style::INPUT_TEXT_SIZE)
            .width(Length::Fixed(240.0))
            .on_input(Message::LauncherFolderNameChanged)
            .on_submit(Message::LauncherFolderNameSubmit)
            .line_height(style::INPUT_LINE_HEIGHT)
            .padding(style::INPUT_PADDING_COMPACT)
            .style(style::text_input_status(theme, 9.0));
        content = content
            .push(input)
            .push(text_button(
                theme,
                "Salvar",
                ButtonTone::Primary,
                Some(Message::LauncherFolderNameSubmit),
            ))
            .push(text_button(
                theme,
                "Cancelar",
                ButtonTone::Ghost,
                Some(Message::LauncherFolderNameCancel),
            ));
    } else {
        content = content
            .push(strong(
                theme,
                folder.name.as_str(),
                15.0,
                theme.text_primary(),
            ))
            .push(Space::new().width(4))
            .push(text(
                theme,
                format!(
                    "{visible_apps} {}",
                    if visible_apps == 1 {
                        "aplicativo"
                    } else {
                        "aplicativos"
                    }
                ),
                11.0,
                theme.text_muted(),
            ))
            .push(Space::new().width(10))
            .push(text_button(
                theme,
                "Renomear",
                ButtonTone::Ghost,
                Some(Message::LauncherStartRenameFolder(folder.id.clone())),
            ))
            .push(text_button(
                theme,
                "Excluir pasta",
                ButtonTone::Danger,
                Some(Message::LauncherDeleteFolder(folder.id.clone())),
            ));
    }

    container(content)
        .padding(Padding::from([8.0, 12.0]))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.text_primary(), 0.05))),
            border: Border {
                color: alpha(theme.text_primary(), 0.10),
                width: 1.0,
                radius: 14.0.into(),
            },
            ..container::Style::default()
        })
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
        .size(style::INPUT_TEXT_SIZE)
        .width(Length::Fill)
        .on_input(Message::LauncherQueryChanged)
        .on_submit(Message::LauncherSubmit)
        .line_height(style::INPUT_LINE_HEIGHT)
        .padding(Padding {
            top: 0.0,
            right: 40.0,
            bottom: 0.0,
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
            .height(Length::Fixed(style::CONTROL_HEIGHT)),
    )
    .width(Length::Fixed(360.0))
    .height(Length::Fixed(style::CONTROL_HEIGHT))
    .into()
}

#[allow(clippy::too_many_arguments)]
fn app_grid<'a>(
    theme: &'a RdeTheme,
    catalog: &'a AppCatalog,
    icons: &'a HashMap<String, AppIcon>,
    config: &'a RdeConfig,
    entries: &'a [LauncherEntry],
    start: usize,
    end: usize,
    metrics: Metrics,
    running: &HashSet<String>,
    drag: Option<&'a DragState>,
    allow_insert: bool,
    folder_view: bool,
) -> Element<'a, Message> {
    let mut grid = column![]
        .spacing(metrics.row_gap)
        .align_x(Alignment::Start)
        .width(Length::Fixed(metrics.grid_width()));

    let dragging = drag.map(|drag| drag.id.as_str());
    let launcher_drag = drag.filter(|drag| drag.source == DragSource::Launcher);
    let drop_target = launcher_drag.and_then(|drag| drag.launcher_over.as_ref());

    for (row_index, chunk) in entries[start..end].chunks(COLS).enumerate() {
        let mut line = row![].spacing(metrics.col_gap).align_y(Alignment::Center);
        for (col_index, &entry) in chunk.iter().enumerate() {
            let global_index = start + row_index * COLS + col_index;
            let insert_before = drop_target == Some(&LauncherDropTarget::Before(global_index));
            let insert_after = drop_target == Some(&LauncherDropTarget::After(global_index));
            let tile: Element<'a, Message> = match entry {
                LauncherEntry::App(index) => {
                    let Some(app) = catalog.apps().get(index) else {
                        continue;
                    };
                    let target = LauncherDropTarget::App(app.id.clone());
                    let drop_hover =
                        drop_target == Some(&target) && dragging != Some(app.id.as_str());
                    let tile = launcher_tile(
                        theme,
                        app,
                        icons,
                        metrics,
                        running.contains(&app.id),
                        dragging == Some(app.id.as_str()),
                        drop_hover,
                    );
                    with_insert_indicator(tile, theme, metrics, insert_before, insert_after)
                }
                LauncherEntry::Folder(index) => {
                    let Some(folder) = config.launchpad_folders.get(index) else {
                        continue;
                    };
                    let target = LauncherDropTarget::Folder(folder.id.clone());
                    let drop_hover = drop_target == Some(&target);
                    let tile =
                        folder_tile(theme, folder, catalog, icons, config, metrics, drop_hover);
                    with_insert_indicator(tile, theme, metrics, insert_before, insert_after)
                }
            };
            line = line.push(tile);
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

    let grid: Element<'a, Message> = container(grid)
        .width(Length::Fixed(metrics.grid_width()))
        .align_x(Alignment::Center)
        .into();

    if launcher_drag.is_some() {
        mouse_area(grid)
            .on_move(move |point| {
                match launcher_drop_target_at(
                    point,
                    entries,
                    start,
                    end,
                    metrics,
                    catalog,
                    config,
                    allow_insert,
                    folder_view,
                ) {
                    Some(target) => Message::LauncherDropHover(target),
                    None => Message::LauncherDropLeave,
                }
            })
            .on_exit(Message::LauncherDropLeave)
            .into()
    } else {
        grid
    }
}

/// Calcula o alvo de drop a partir do ponteiro (coordenadas locais da grade).
///
/// A zona central dos tiles mantém a criação/uso de pastas; as bordas (e os
/// vãos entre tiles) viram inserção para reordenar. Dentro de uma pasta aberta
/// toda a largura do tile reordena, já que não há pastas aninhadas.
#[allow(clippy::too_many_arguments)]
fn launcher_drop_target_at(
    point: Point,
    entries: &[LauncherEntry],
    start: usize,
    end: usize,
    metrics: Metrics,
    catalog: &AppCatalog,
    config: &RdeConfig,
    allow_insert: bool,
    folder_view: bool,
) -> Option<LauncherDropTarget> {
    let count = end.saturating_sub(start);
    if count == 0 {
        return None;
    }
    let rows = count.div_ceil(COLS);
    let total_height =
        rows as f32 * metrics.tile_h + rows.saturating_sub(1) as f32 * metrics.row_gap;
    let y = point.y.clamp(0.0, (total_height - 0.01).max(0.0));
    let row = (((y + metrics.row_gap / 2.0) / (metrics.tile_h + metrics.row_gap)).floor() as usize)
        .min(rows - 1);
    let row_len = (count - row * COLS).min(COLS);
    let line_width =
        row_len as f32 * metrics.tile_w + row_len.saturating_sub(1) as f32 * metrics.col_gap;
    let offset_x = (metrics.grid_width() - line_width) / 2.0;
    let x = point.x.clamp(0.0, (metrics.grid_width() - 0.01).max(0.0));
    let local_x = x - offset_x;
    let col = (((local_x + metrics.col_gap / 2.0) / (metrics.tile_w + metrics.col_gap)).floor())
        .clamp(0.0, (row_len - 1) as f32) as usize;
    let cell_left = offset_x + col as f32 * (metrics.tile_w + metrics.col_gap);
    let rel_x = x - cell_left;
    let local_index = row * COLS + col;
    let global_index = start + local_index;

    let edge = (metrics.tile_w * 0.28).clamp(18.0, 34.0);
    if folder_view || (allow_insert && (rel_x < edge || rel_x > metrics.tile_w - edge)) {
        return Some(if rel_x < metrics.tile_w / 2.0 {
            LauncherDropTarget::Before(global_index)
        } else {
            LauncherDropTarget::After(global_index)
        });
    }

    match *entries.get(start + local_index)? {
        LauncherEntry::App(index) => {
            let app = catalog.apps().get(index)?;
            Some(LauncherDropTarget::App(app.id.clone()))
        }
        LauncherEntry::Folder(index) => {
            let folder = config.launchpad_folders.get(index)?;
            Some(LauncherDropTarget::Folder(folder.id.clone()))
        }
    }
}

/// Desenha a barra de inserção na borda do tile sem alterar o layout.
fn with_insert_indicator<'a>(
    tile: Element<'a, Message>,
    theme: &'a RdeTheme,
    metrics: Metrics,
    before: bool,
    after: bool,
) -> Element<'a, Message> {
    if !before && !after {
        return tile;
    }
    let bar = container(Space::new())
        .width(Length::Fixed(3.0))
        .height(Length::Fixed((metrics.tile_h - 16.0).max(4.0)))
        .style(move |_| container::Style {
            background: Some(Background::Color(theme.accent())),
            border: Border {
                radius: 999.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        });
    let layer = container(bar)
        .width(Length::Fixed(metrics.tile_w))
        .height(Length::Fixed(metrics.tile_h))
        .align_x(if before {
            Alignment::Start
        } else {
            Alignment::End
        })
        .align_y(Alignment::Center);
    stack![tile, layer].into()
}

fn folder_tile<'a>(
    theme: &'a RdeTheme,
    folder: &'a LaunchpadFolder,
    catalog: &'a AppCatalog,
    icons: &'a HashMap<String, AppIcon>,
    config: &'a RdeConfig,
    metrics: Metrics,
    drop_hover: bool,
) -> Element<'a, Message> {
    let (label, _) = truncate_label(&folder.name, 16);

    let preview_apps: Vec<&DesktopApp> = folder
        .apps
        .iter()
        .filter(|id| !config.is_app_hidden(id))
        .filter_map(|id| catalog.find(id))
        .take(4)
        .collect();

    let icon: Element<'a, Message> = if preview_apps.is_empty() {
        icons::icon(icons::folder().clone(), metrics.icon * 0.78, theme.accent())
    } else {
        let mini = metrics.icon * 0.34;
        let mut rows = column![].spacing(3).align_x(Alignment::Center);
        for chunk in preview_apps.chunks(2) {
            let mut line = row![].spacing(3).align_y(Alignment::Center);
            for app in chunk {
                let app_icon = match icons.get(&app.id) {
                    Some(icon) => app_icon_resolved(theme, icon, mini),
                    None => app_icon_resolved(
                        theme,
                        &AppIcon::Fallback(icons::app_fallback_icon(&app.id)),
                        mini,
                    ),
                };
                line = line.push(app_icon);
            }
            rows = rows.push(line);
        }
        container(rows)
            .width(Length::Fixed(metrics.icon_box))
            .height(Length::Fixed(metrics.icon_box))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .into()
    };

    let icon_box = container(icon)
        .width(Length::Fixed(metrics.icon_box))
        .height(Length::Fixed(metrics.icon_box))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center);

    let count = folder
        .apps
        .iter()
        .filter(|id| !config.is_app_hidden(id))
        .count()
        .max(1);
    let badge = container(
        iced::widget::text(count.to_string())
            .size(8.5)
            .font(ui_font(&theme.tokens))
            .color(theme.accent()),
    )
    .padding(Padding::from([0.0, 4.0]))
    .style(move |_| container::Style {
        background: Some(Background::Color(alpha(theme.accent(), 0.16))),
        border: Border {
            color: alpha(theme.accent(), 0.35),
            width: 1.0,
            radius: 999.0.into(),
        },
        ..container::Style::default()
    });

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
        badge,
    ]
    .width(Length::Fill)
    .align_x(Alignment::Center)
    .spacing(0.0);

    let content = container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center);

    let tile = container(content)
        .width(Length::Fixed(metrics.tile_w))
        .height(Length::Fixed(metrics.tile_h))
        .padding(TILE_PAD);

    Pressable::new(
        tile,
        Some(Message::LauncherOpenFolder(folder.id.clone())),
        move |hover, press| {
            if drop_hover {
                container::Style {
                    background: Some(Background::Color(alpha(
                        theme.accent(),
                        0.20 + 0.04 * hover,
                    ))),
                    text_color: Some(theme.text_primary()),
                    border: Border {
                        color: alpha(theme.accent(), 0.82),
                        width: 1.5,
                        radius: 18.0.into(),
                    },
                    ..container::Style::default()
                }
            } else {
                container::Style {
                    background: Some(Background::Color(alpha(
                        theme.text_primary(),
                        0.04 + 0.06 * hover + 0.05 * press,
                    ))),
                    text_color: Some(theme.text_primary()),
                    border: Border {
                        radius: 18.0.into(),
                        ..Border::default()
                    },
                    ..container::Style::default()
                }
            }
        },
    )
    .into()
}

fn launcher_tile<'a>(
    theme: &'a RdeTheme,
    app: &'a DesktopApp,
    icons: &'a HashMap<String, AppIcon>,
    metrics: Metrics,
    running: bool,
    dragging: bool,
    drop_hover: bool,
) -> Element<'a, Message> {
    let (label, _) = truncate_label(&app.name, 16);
    let icon = match icons.get(&app.id) {
        Some(icon) => app_icon_resolved(theme, icon, metrics.icon),
        // O catálogo de ícones é resolvido em background. Até ele chegar, usa
        // o fallback estático em vez de fazer I/O de ícone no `view`.
        None => app_icon_resolved(
            theme,
            &AppIcon::Fallback(icons::app_fallback_icon(&app.id)),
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

    // Pressionar começa um arrasto; soltar sobre a dock fixa o app, soltar
    // sobre outro app/pasta do Launchpad cria/entra numa pasta, e soltar na
    // grade sem movimento abre o app (tratado pelo `DragEnd` da superfície).
    // Enquanto o arrasto está ativo o tile fica tingido de accent — o tile
    // continua na grade, então este é o indicador de "o que está na mão".
    Pressable::new(tile, None::<Message>, move |hover, press| {
        if drop_hover {
            container::Style {
                background: Some(Background::Color(alpha(
                    theme.accent(),
                    0.22 + 0.04 * hover,
                ))),
                text_color: Some(theme.text_primary()),
                border: Border {
                    color: alpha(theme.accent(), 0.85),
                    width: 1.5,
                    radius: 18.0.into(),
                },
                ..container::Style::default()
            }
        } else if dragging {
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
