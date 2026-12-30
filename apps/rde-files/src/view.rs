//! Views do gerenciador de arquivos.
//!
//! As views são funções puras sobre [`FilesApp`]: não fazem I/O e toda a
//! aparência (cores, raios, tipografia, botões, tooltips e ícones) vem do
//! design system em `rde-ui`.

use crate::app::{
    COMPRESS_NAME_INPUT_ID, ContextMenu, DeviceOpKind, Dialog, ELEVATE_PASSWORD_INPUT_ID,
    FORMAT_LABEL_INPUT_ID, FilesApp, GRID_CELL_HEIGHT, GRID_MIN_CELL_WIDTH, GRID_PADDING_TOP,
    GRID_SPACING, HeaderMenu, LIST_ROW_HEIGHT, LIST_ROW_SPACING, LOCATION_INPUT_ID, Message,
    NEW_FOLDER_INPUT_ID, Page, RENAME_INPUT_ID, SCROLL_ID, SEARCH_INPUT_ID, StatusKind,
    StatusMessage, VDISK_HOST_INPUT_ID, VDISK_NAME_INPUT_ID, VDISK_PASSWORD_INPUT_ID,
    VDISK_PORT_INPUT_ID, VDISK_REMOTE_INPUT_ID, VDISK_USER_INPUT_ID, VirtualDiskBusy,
    VirtualDiskField,
};
use crate::config::ViewMode;
use crate::fs::{
    self, DateFilter, EntryCategory, EntryInfo, Place, PlaceKind, SizeFilter, SortKey, TypeFilter,
};
use crate::marquee::MarqueeArea;
use crate::thumbs::ThumbCacheEntry;
use iced::widget::text::IntoFragment;
use iced::widget::text::Wrapping;
use iced::widget::{
    Grid, Space, column, container, image, mouse_area, opaque, row, scrollable, stack, svg,
    text as iced_text, text_input,
};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length, Padding};
use rde_core::truncate_label;
use rde_platform::archive::ArchiveFormat;
use rde_platform::storage::{DiskGroup, DiskInfo, Filesystem, VolumeInfo};
use rde_platform::vdisk::{self, VirtualDisk};
use rde_ui::prelude::*;
use std::path::{Component, Path, PathBuf};

const COL_SIZE: f32 = 92.0;
const COL_MODIFIED: f32 = 148.0;
const COL_KIND: f32 = 96.0;

/// Padding com os quatro lados (top, right, bottom, left).
fn pad(top: f32, right: f32, bottom: f32, left: f32) -> Padding {
    Padding {
        top,
        right,
        bottom,
        left,
    }
}

pub(crate) fn view(app: &FilesApp) -> Element<'_, Message> {
    let theme = &app.theme;
    let main = match app.page {
        Page::Files => main_pane(theme, app),
        Page::Devices => devices_page(theme, app),
    };
    // CSD: a barra de título própria substitui também a toolbar do app; os
    // botões que ficavam no topo do conteúdo agora vivem no slot central da
    // HeaderBar.
    let header_content = match app.page {
        Page::Files => toolbar(theme, app),
        Page::Devices => devices_header_actions(theme, app),
    };
    let header = header_bar(
        theme,
        HeaderBarProps {
            title: std::borrow::Cow::Borrowed("Arquivos"),
            icon: Some(icons::folder_open().clone()),
            content: Some(header_content),
            focused: app.window_focused,
            on_drag: Message::HeaderBar(rde_ui::HeaderBarAction::Drag),
            on_minimize: Message::HeaderBar(rde_ui::HeaderBarAction::Minimize),
            on_toggle_maximize: Message::HeaderBar(rde_ui::HeaderBarAction::ToggleMaximize),
            on_close: Message::HeaderBar(rde_ui::HeaderBarAction::Close),
        },
    );
    let main_content = container(main)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(color_rgba(
                theme.tokens.surfaces.window_bg_rgba,
            ))),
            text_color: Some(theme.text_primary()),
            ..container::Style::default()
        });
    let body = row![sidebar_view(theme, app), main_content]
        .width(Length::Fill)
        .height(Length::Fill);

    let base: Element<'_, Message> = column![header, body]
        .width(Length::Fill)
        .height(Length::Fill)
        .into();

    match &app.dialog {
        Some(dialog) => {
            let overlay = opaque(scrim(
                container(dialog_panel(theme, app, dialog))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            ));
            stack([base, overlay]).into()
        }
        None if app.page == Page::Files && app.context_menu.is_some() => {
            let menu = app.context_menu.as_ref().expect("verificado acima");
            let overlay = context_menu_overlay(theme, app, menu);
            stack([base, overlay]).into()
        }
        None if app.page == Page::Files && app.header_menu != HeaderMenu::None => {
            let overlay = header_popover_overlay(theme, app);
            stack([base, overlay]).into()
        }
        None => match drag_ghost(theme, app) {
            Some(ghost) => stack([base, ghost]).into(),
            None => base,
        },
    }
}

/// Cartão flutuante que acompanha o ponteiro durante o arrasto de arquivos.
fn drag_ghost<'a>(theme: &'a RdeTheme, app: &'a FilesApp) -> Option<Element<'a, Message>> {
    let drag = app.drag.as_ref().filter(|drag| drag.active)?;
    let pointer = app.drag_pointer()?;
    let count = drag.paths.len();
    let label = if count == 1 {
        drag.paths
            .first()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "1 item".to_string())
    } else {
        format!("{count} itens")
    };
    let label = truncate_label(&label, 26).0.into_owned();
    let mut line = row![
        icons::icon(icons::copy().clone(), 14.0, theme.accent()),
        Space::new().width(6),
        strong(theme, label, 12.0, theme.text_primary()),
    ]
    .align_y(Alignment::Center);
    if let Some(hover) = &drag.hover {
        let target = hover
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| hover.display().to_string());
        let verb = if app.drag_copies() {
            "copiar para"
        } else {
            "mover para"
        };
        line = line.push(text(
            theme,
            format!("  →  {verb} {}", truncate_label(&target, 18).0),
            11.0,
            theme.accent(),
        ));
    }

    let card = container(line)
        .padding(Padding::from([6.0, 10.0]))
        .style(move |_| {
            let mut style = style::popover(theme);
            style.background = Some(Background::Color(theme.card()));
            style.border.color = alpha(theme.accent(), 0.75);
            style.border.width = 1.0;
            style.border.radius = theme.radius_button().into();
            style
        });
    let size = app.window_size();
    let left = (pointer.x + 14.0).clamp(8.0, (size.width - 240.0).max(8.0));
    let top = (pointer.y + 14.0).clamp(8.0, (size.height - 48.0).max(8.0));

    Some(
        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Start)
            .align_y(Alignment::Start)
            .padding(pad(top, 0.0, 0.0, left))
            .into(),
    )
}

// ---------------------------------------------------------------------------
// Menu de contexto (botão direito)
// ---------------------------------------------------------------------------

const CONTEXT_MENU_WIDTH: f32 = 252.0;

enum ContextEntry {
    Header {
        title: String,
        subtitle: String,
    },
    Section {
        label: &'static str,
    },
    Separator,
    Item {
        label: &'static str,
        hint: Option<&'static str>,
        icon: svg::Handle,
        danger: bool,
        message: Option<Box<Message>>,
    },
}

impl ContextEntry {
    fn height(&self) -> f32 {
        match self {
            Self::Header { .. } => 40.0,
            Self::Section { .. } => 24.0,
            Self::Separator => 9.0,
            Self::Item { .. } => 32.0,
        }
    }
}

fn context_entry(
    label: &'static str,
    hint: Option<&'static str>,
    icon: svg::Handle,
    danger: bool,
    message: Option<Message>,
) -> ContextEntry {
    ContextEntry::Item {
        label,
        hint,
        icon,
        danger,
        message: message.map(Box::new),
    }
}

fn context_menu_entries(app: &FilesApp, menu: &ContextMenu) -> Vec<ContextEntry> {
    let mut entries = Vec::new();
    let busy = app.fs_busy || app.appimage_busy.is_some() || app.archive_busy.is_some();
    let can_mutate = !busy && app.location_edit.is_none();
    let has_selection = !app.selection.is_empty();
    let single = if app.selection.len() == 1 {
        app.selection
            .iter()
            .next()
            .and_then(|path| app.entry_index.get(path))
            .and_then(|&index| app.entries.get(index))
    } else {
        None
    };

    if let Some(target_path) = &menu.target {
        let target_entry = app
            .entry_index
            .get(target_path)
            .and_then(|&index| app.entries.get(index));
        let selected_count = app.selection.len();
        let (title, subtitle) = if selected_count > 1 {
            (
                format!("{selected_count} itens selecionados"),
                "Ações para a seleção".to_string(),
            )
        } else if let Some(entry) = target_entry {
            (entry.name.clone(), entry.kind_label.clone())
        } else {
            (
                target_path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| target_path.display().to_string()),
                "Item".to_string(),
            )
        };
        let title = truncate_label(&title, 34).0.into_owned();
        entries.push(ContextEntry::Header { title, subtitle });
        entries.push(ContextEntry::Separator);

        if let Some(entry) = single {
            let open_icon = if entry.is_dir {
                icons::folder_open().clone()
            } else {
                icons::file().clone()
            };
            entries.push(context_entry(
                "Abrir",
                Some("Enter"),
                open_icon,
                false,
                Some(Message::ActivateSelection),
            ));
            if entry.category == EntryCategory::AppImage {
                entries.push(context_entry(
                    "Executar AppImage",
                    None,
                    icons::package().clone(),
                    false,
                    can_mutate.then(|| Message::AppImageRun(entry.path.clone())),
                ));
                entries.push(context_entry(
                    "Instalar no sistema",
                    None,
                    icons::download().clone(),
                    false,
                    can_mutate.then(|| Message::AppImageInstall(entry.path.clone())),
                ));
            }
            if entry.category == EntryCategory::Archive && entry.extractable_archive {
                entries.push(context_entry(
                    "Extrair aqui",
                    None,
                    icons::archive().clone(),
                    false,
                    can_mutate.then(|| Message::ExtractArchive(entry.path.clone())),
                ));
            }
        }

        if has_selection || app.clipboard.is_some() {
            entries.push(ContextEntry::Separator);
        }
        if has_selection {
            entries.push(context_entry(
                "Copiar",
                Some("Ctrl+C"),
                icons::copy().clone(),
                false,
                Some(Message::CopySelection),
            ));
            entries.push(context_entry(
                "Recortar",
                Some("Ctrl+X"),
                icons::scissors().clone(),
                false,
                Some(Message::CutSelection),
            ));
        }
        entries.push(context_entry(
            "Colar",
            Some("Ctrl+V"),
            icons::clipboard().clone(),
            false,
            (can_mutate && app.clipboard.is_some()).then_some(Message::Paste),
        ));
        entries.push(ContextEntry::Separator);
        entries.push(context_entry(
            "Compactar…",
            None,
            icons::archive().clone(),
            false,
            (has_selection && can_mutate).then_some(Message::CompressStart),
        ));
        entries.push(context_entry(
            "Renomear…",
            Some("F2"),
            icons::pencil().clone(),
            false,
            (single.is_some() && can_mutate).then_some(Message::RenameStart),
        ));
        entries.push(context_entry(
            "Mover para a lixeira",
            Some("Delete"),
            icons::trash().clone(),
            true,
            (has_selection && can_mutate).then_some(Message::DeleteStart),
        ));
        entries.push(ContextEntry::Separator);
        entries.push(context_entry(
            "Nova pasta",
            Some("Ctrl+Shift+N"),
            icons::folder_plus().clone(),
            false,
            can_mutate.then_some(Message::NewFolderStart),
        ));
    } else {
        let folder_name = app
            .current_dir
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Sistema de arquivos".to_string());
        entries.push(ContextEntry::Header {
            title: truncate_label(&folder_name, 34).0.into_owned(),
            subtitle: "Pasta atual".to_string(),
        });
        entries.push(ContextEntry::Separator);
        if has_selection {
            entries.push(context_entry(
                "Copiar",
                Some("Ctrl+C"),
                icons::copy().clone(),
                false,
                Some(Message::CopySelection),
            ));
            entries.push(context_entry(
                "Recortar",
                Some("Ctrl+X"),
                icons::scissors().clone(),
                false,
                Some(Message::CutSelection),
            ));
            entries.push(context_entry(
                "Compactar…",
                None,
                icons::archive().clone(),
                false,
                can_mutate.then_some(Message::CompressStart),
            ));
            entries.push(context_entry(
                "Renomear…",
                Some("F2"),
                icons::pencil().clone(),
                false,
                (single.is_some() && can_mutate).then_some(Message::RenameStart),
            ));
            entries.push(context_entry(
                "Mover para a lixeira",
                Some("Delete"),
                icons::trash().clone(),
                true,
                can_mutate.then_some(Message::DeleteStart),
            ));
            entries.push(ContextEntry::Separator);
        }
        entries.push(context_entry(
            "Nova pasta",
            Some("Ctrl+Shift+N"),
            icons::folder_plus().clone(),
            false,
            can_mutate.then_some(Message::NewFolderStart),
        ));
        entries.push(context_entry(
            "Colar",
            Some("Ctrl+V"),
            icons::clipboard().clone(),
            false,
            (can_mutate && app.clipboard.is_some()).then_some(Message::Paste),
        ));
        entries.push(ContextEntry::Separator);
        entries.push(context_entry(
            "Atualizar",
            Some("F5"),
            icons::rotate_cw().clone(),
            false,
            Some(Message::Refresh),
        ));
        entries.push(context_entry(
            if app.config.show_hidden {
                "Ocultar arquivos ocultos"
            } else {
                "Mostrar arquivos ocultos"
            },
            Some("Ctrl+H"),
            if app.config.show_hidden {
                icons::eye_off().clone()
            } else {
                icons::eye().clone()
            },
            false,
            Some(Message::ToggleHidden),
        ));
        entries.push(context_entry(
            "Selecionar tudo",
            Some("Ctrl+A"),
            icons::check().clone(),
            false,
            (!app.visible.is_empty()).then_some(Message::SelectAll),
        ));
        let (label, icon, next_mode) = match app.config.view_mode {
            ViewMode::List => (
                "Visualizar em grade",
                icons::grid_apps().clone(),
                ViewMode::Grid,
            ),
            ViewMode::Grid => ("Visualizar em lista", icons::list().clone(), ViewMode::List),
        };
        entries.push(context_entry(
            label,
            None,
            icon,
            false,
            Some(Message::SetViewMode(next_mode)),
        ));
        entries.push(ContextEntry::Separator);
        entries.push(context_entry(
            "Atalhos de teclado",
            Some("F1"),
            icons::mouse_pointer_click().clone(),
            false,
            Some(Message::ShortcutsOpen),
        ));
    }

    entries
}

fn menu_entries_column<'a>(
    theme: &'a RdeTheme,
    entries: Vec<ContextEntry>,
) -> Element<'a, Message> {
    let mut items = column![].spacing(2).width(Length::Fill);
    for entry in entries {
        match entry {
            ContextEntry::Header { title, subtitle } => {
                items = items.push(
                    container(
                        column![
                            strong(theme, title, 12.5, theme.text_primary()),
                            text(theme, subtitle, 10.5, theme.text_muted()),
                        ]
                        .spacing(1)
                        .width(Length::Fill),
                    )
                    .width(Length::Fill)
                    .padding(Padding::from([4.0, 8.0])),
                );
            }
            ContextEntry::Section { label } => {
                items = items.push(
                    container(section_label(theme, label))
                        .width(Length::Fill)
                        .padding(Padding::from([5.0, 8.0])),
                );
            }
            ContextEntry::Separator => {
                items = items.push(menu_divider_spaced(theme, 9.0));
            }
            ContextEntry::Item {
                label,
                hint,
                icon,
                danger,
                message,
            } => {
                let mut props = MenuItemProps::new(label, message.map(|message| *message))
                    .icon(icon)
                    .danger(danger);
                if let Some(hint) = hint {
                    props = props.hint(hint);
                }
                items = items.push(menu_item(theme, props));
            }
        }
    }
    items.into()
}

fn context_menu_overlay<'a>(
    theme: &'a RdeTheme,
    app: &'a FilesApp,
    menu: &ContextMenu,
) -> Element<'a, Message> {
    let entries = context_menu_entries(app, menu);
    let content_height: f32 = entries.iter().map(ContextEntry::height).sum();
    let gaps = entries.len().saturating_sub(1) as f32 * 2.0;
    let estimated_height = 16.0 + content_height + gaps + 4.0;
    let size = app.window_size();
    let x = menu
        .position
        .x
        .clamp(8.0, (size.width - CONTEXT_MENU_WIDTH - 8.0).max(8.0));
    let y = menu
        .position
        .y
        .clamp(8.0, (size.height - estimated_height - 8.0).max(8.0));

    let items = menu_entries_column(theme, entries);
    let card = container(items)
        .width(Length::Fixed(CONTEXT_MENU_WIDTH))
        .padding(Padding::from([8.0, 8.0]))
        .style(move |_| style::popover(theme));
    // O cartão absorve o clique para não fechar o menu ao usar seus itens.
    let card = mouse_area(card)
        .on_press(Message::Noop)
        .on_right_press(Message::Noop);

    let layer = container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Start)
        .align_y(Alignment::Start)
        .padding(Padding {
            top: y,
            left: x,
            right: 0.0,
            bottom: 0.0,
        });
    mouse_area(layer)
        .on_press(Message::ContextMenuClose)
        .on_right_press(Message::ContextMenuClose)
        .into()
}

// ---------------------------------------------------------------------------
// Popovers do cabeçalho: menu hambúrguer e painel de filtros
// ---------------------------------------------------------------------------

fn main_menu_entries(app: &FilesApp) -> Vec<ContextEntry> {
    let mut entries = Vec::new();

    entries.push(ContextEntry::Section {
        label: "VISUALIZAÇÃO",
    });
    let (view_label, view_icon, next_mode) = match app.config.view_mode {
        ViewMode::List => (
            "Visualizar em grade",
            icons::grid_apps().clone(),
            ViewMode::Grid,
        ),
        ViewMode::Grid => ("Visualizar em lista", icons::list().clone(), ViewMode::List),
    };
    entries.push(context_entry(
        view_label,
        Some("Ctrl+1 / Ctrl+2"),
        view_icon,
        false,
        Some(Message::SetViewMode(next_mode)),
    ));
    entries.push(context_entry(
        if app.config.show_hidden {
            "Ocultar arquivos ocultos"
        } else {
            "Mostrar arquivos ocultos"
        },
        Some("Ctrl+H"),
        if app.config.show_hidden {
            icons::eye_off().clone()
        } else {
            icons::eye().clone()
        },
        false,
        Some(Message::ToggleHidden),
    ));
    entries.push(ContextEntry::Separator);

    entries.push(ContextEntry::Section {
        label: "ORDENAR POR",
    });
    for key in SortKey::ALL {
        let active = app.config.sort_key == key;
        let hint = active.then_some(if app.config.sort_ascending {
            "↑"
        } else {
            "↓"
        });
        let icon = if active {
            icons::check().clone()
        } else {
            icons::sort().clone()
        };
        entries.push(context_entry(
            key.label(),
            hint,
            icon,
            false,
            Some(Message::SetSort(key)),
        ));
    }
    entries.push(ContextEntry::Separator);
    entries.push(context_entry(
        "Atalhos de teclado",
        Some("F1"),
        icons::mouse_pointer_click().clone(),
        false,
        Some(Message::ShortcutsOpen),
    ));
    entries
}

fn header_popover_overlay<'a>(theme: &'a RdeTheme, app: &'a FilesApp) -> Element<'a, Message> {
    let (card_body, width, content_height) = match app.header_menu {
        HeaderMenu::Main => {
            let entries = main_menu_entries(app);
            let total: f32 = entries.iter().map(ContextEntry::height).sum();
            let height = total + entries.len().saturating_sub(1) as f32 * 2.0 + 16.0;
            (menu_entries_column(theme, entries), 272.0, height)
        }
        HeaderMenu::Filter => (filter_popover_body(theme, app), 344.0, 430.0),
        HeaderMenu::None => (Space::new().into(), 0.0, 0.0),
    };
    let size = app.window_size();
    // Controles de janela (3×26) + padding direito da headerbar (8): o botão
    // hambúrguer termina em `width - 86`; o popover alinha a borda direita ali.
    let anchor_right = (size.width - 86.0).max(8.0);
    let x = (anchor_right - width).max(8.0);
    let y =
        (rde_ui::HEADER_BAR_HEIGHT + 4.0).clamp(8.0, (size.height - content_height - 8.0).max(8.0));

    let card = container(card_body)
        .width(Length::Fixed(width))
        .padding(Padding::from([8.0, 8.0]))
        .style(move |_| style::popover(theme));
    let card = mouse_area(card)
        .on_press(Message::Noop)
        .on_right_press(Message::Noop);

    let layer = container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Start)
        .align_y(Alignment::Start)
        .padding(Padding {
            top: y,
            left: x,
            right: 0.0,
            bottom: 0.0,
        });
    mouse_area(layer)
        .on_press(Message::HeaderMenuClose)
        .on_right_press(Message::HeaderMenuClose)
        .into()
}

fn filter_popover_body<'a>(theme: &'a RdeTheme, app: &'a FilesApp) -> Element<'a, Message> {
    let header = row![
        icon_badge(
            theme,
            icons::filter().clone(),
            app.filters.is_active(),
            28.0
        ),
        Space::new().width(8),
        column![
            strong(theme, "Filtros", 12.5, theme.text_primary()),
            text(
                theme,
                "Refine os itens exibidos nesta pasta.",
                10.5,
                theme.text_muted(),
            ),
        ]
        .spacing(1)
        .width(Length::Fill),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let type_section = filter_section(
        theme,
        "TIPO",
        &TypeFilter::ALL,
        app.filters.kind,
        TypeFilter::label,
        Message::SetTypeFilter,
    );
    let date_section = filter_section(
        theme,
        "MODIFICADO",
        &DateFilter::ALL,
        app.filters.date,
        DateFilter::label,
        Message::SetDateFilter,
    );
    let size_section = filter_section(
        theme,
        "TAMANHO (ARQUIVOS)",
        &SizeFilter::ALL,
        app.filters.size,
        SizeFilter::label,
        Message::SetSizeFilter,
    );

    let clear = text_button(
        theme,
        "Limpar filtros",
        ButtonTone::Ghost,
        app.filters.is_active().then_some(Message::ClearFilters),
    );

    column![
        header,
        Space::new().height(4),
        type_section,
        Space::new().height(8),
        date_section,
        Space::new().height(8),
        size_section,
        Space::new().height(4),
        row![
            text(
                theme,
                if app.filters.is_active() {
                    "Filtros ativos"
                } else {
                    "Nenhum filtro ativo"
                },
                10.5,
                theme.text_muted(),
            ),
            Space::new().width(Length::Fill),
            clear,
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    ]
    .spacing(2)
    .width(Length::Fill)
    .into()
}

fn filter_section<'a, T: Copy + PartialEq + 'a>(
    theme: &'a RdeTheme,
    title: &'a str,
    options: &[T],
    selected: T,
    label: fn(T) -> &'static str,
    message: fn(T) -> Message,
) -> Element<'a, Message> {
    let mut body = column![section_label(theme, title), Space::new().height(4)]
        .spacing(0)
        .width(Length::Fill);
    for chunk in options.chunks(3) {
        let mut line = row![].spacing(4).width(Length::Fill);
        for &option in chunk {
            line = line.push(
                container(filter_chip(
                    theme,
                    label(option),
                    option == selected,
                    message(option),
                ))
                .width(Length::FillPortion(1)),
            );
        }
        for _ in chunk.len()..3 {
            line = line.push(Space::new().width(Length::FillPortion(1)));
        }
        body = body.push(line);
        body = body.push(Space::new().height(4));
    }
    body.into()
}

fn filter_chip<'a>(
    theme: &'a RdeTheme,
    label: &'a str,
    selected: bool,
    message: Message,
) -> Element<'a, Message> {
    let fg = if selected {
        theme.accent()
    } else {
        theme.text_secondary()
    };
    let content = container(text(theme, label, 11.0, fg))
        .width(Length::Fill)
        .align_x(Alignment::Center)
        .padding(Padding::from([5.0, 7.0]));
    pressable(content, Some(message), move |hover, press| {
        container::Style {
            background: Some(Background::Color(if selected {
                alpha(theme.accent(), 0.15 + hover * 0.05)
            } else {
                alpha(theme.text_primary(), 0.05 + hover * 0.05 + press * 0.04)
            })),
            text_color: Some(fg),
            border: Border {
                color: if selected {
                    alpha(theme.accent(), 0.38)
                } else {
                    alpha(theme.text_primary(), 0.10)
                },
                width: 1.0,
                radius: theme.radius_button().into(),
            },
            ..container::Style::default()
        }
    })
}

// ---------------------------------------------------------------------------
// Sidebar
// ---------------------------------------------------------------------------

fn sidebar_view<'a>(theme: &'a RdeTheme, app: &'a FilesApp) -> Element<'a, Message> {
    let drag_active = app.drag.as_ref().is_some_and(|drag| drag.active);
    let drag_hover = app
        .drag
        .as_ref()
        .filter(|drag| drag.active)
        .and_then(|drag| drag.hover.as_deref());
    let active_user_place: Option<&Path> = if app.page == Page::Files {
        app.user_places
            .iter()
            .filter(|place| app.current_dir.starts_with(&place.path))
            .max_by_key(|place| place.path.components().count())
            .map(|place| place.path.as_path())
    } else {
        None
    };

    let mut groups = Vec::new();

    let local_items = app
        .user_places
        .iter()
        .map(|place| {
            let active = active_user_place == Some(place.path.as_path())
                || (drag_active && drag_hover == Some(place.path.as_path()));
            place_item(place, active)
        })
        .collect();
    groups.push(SidebarGroup::new("LOCAIS", local_items));

    let mut device_items = vec![device_manager_item(theme, app)];
    device_items.extend(
        app.devices
            .removable_volumes()
            .map(|volume| device_sidebar_item(theme, app, volume)),
    );
    groups.push(SidebarGroup::new("DISPOSITIVOS", device_items));

    let mut virtual_items = app
        .config
        .virtual_disks
        .iter()
        .map(|disk| virtual_disk_sidebar_item(theme, app, disk))
        .collect::<Vec<_>>();
    virtual_items.push(virtual_add_sidebar_item());
    groups.push(SidebarGroup::new("DISCOS VIRTUAIS", virtual_items));

    let device_mounts: Vec<&Path> = app
        .devices
        .volumes()
        .flat_map(|volume| volume.mount_points.iter().map(PathBuf::as_path))
        .collect();
    let system_places: Vec<&Place> = app
        .system_places
        .iter()
        .filter(|place| {
            place.path == Path::new("/") || !device_mounts.contains(&place.path.as_path())
        })
        .collect();
    if !system_places.is_empty() {
        let active_system_place: Option<&Path> = if app.page == Page::Files {
            system_places
                .iter()
                .filter(|place| app.current_dir.starts_with(&place.path))
                .max_by_key(|place| place.path.components().count())
                .map(|place| place.path.as_path())
        } else {
            None
        };
        let system_items = system_places
            .iter()
            .map(|place| {
                let active = active_system_place == Some(place.path.as_path())
                    || (drag_active && drag_hover == Some(place.path.as_path()));
                place_item(place, active)
            })
            .collect();
        groups.push(SidebarGroup::new("SISTEMA", system_items));
    }

    sidebar(
        theme,
        SidebarProps {
            groups,
            footer: None,
        },
    )
}

fn place_item<'a>(place: &'a Place, active: bool) -> SidebarItem<'a, Message> {
    let icon = match place.kind {
        PlaceKind::Home => icons::home(),
        PlaceKind::Desktop => icons::monitor(),
        PlaceKind::Documents => icons::file_text(),
        PlaceKind::Downloads => icons::download(),
        PlaceKind::Pictures => icons::image(),
        PlaceKind::Music => icons::music(),
        PlaceKind::Videos => icons::video(),
        PlaceKind::Trash => icons::trash(),
        PlaceKind::Root => icons::hard_drive(),
        PlaceKind::Mount => icons::hard_drive(),
    };
    SidebarItem::new(
        icon.clone(),
        place.label.clone(),
        active,
        Message::Navigate(place.path.clone()),
    )
    .on_enter(Message::DragTargetHover(place.path.clone()))
    .on_exit(Message::DragTargetLeave(place.path.clone()))
}

fn device_manager_item<'a>(theme: &'a RdeTheme, app: &'a FilesApp) -> SidebarItem<'a, Message> {
    let active = app.page == Page::Devices;
    let count = app.devices.volumes().count();
    let mut item = SidebarItem::new(
        icons::hard_drive().clone(),
        "Gerenciar dispositivos",
        active,
        Message::DevicesOpen,
    );
    if count > 0 {
        let badge = container(text(
            theme,
            count.to_string(),
            10.5,
            if active {
                theme.accent()
            } else {
                theme.text_muted()
            },
        ))
        .padding(Padding::from([1.0, 6.0]))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(
                if active {
                    theme.accent()
                } else {
                    theme.text_primary()
                },
                0.10,
            ))),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: theme.radius_pill().into(),
            },
            ..container::Style::default()
        });
        item = item.trailing(badge, false);
    }
    item
}

fn device_sidebar_item<'a>(
    theme: &'a RdeTheme,
    app: &'a FilesApp,
    volume: &'a VolumeInfo,
) -> SidebarItem<'a, Message> {
    let mounted = volume.is_mounted();
    let drop_hover = app
        .drag
        .as_ref()
        .filter(|drag| drag.active)
        .and_then(|drag| drag.hover.as_deref())
        .is_some_and(|hover| volume.mount_points.iter().any(|mount| mount == hover));
    let active = (app.page == Page::Files
        && volume
            .mount_points
            .iter()
            .any(|mount| app.current_dir.starts_with(mount)))
        || drop_hover;
    let title = truncate_label(&volume.title(), 16).0.into_owned();
    let dot_color = if mounted {
        theme.success()
    } else {
        alpha(theme.text_muted(), 0.45)
    };
    let dot = container(Space::new())
        .width(Length::Fixed(7.0))
        .height(Length::Fixed(7.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(dot_color)),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 99.0.into(),
            },
            ..container::Style::default()
        });
    let message = if mounted {
        Message::Navigate(volume.mount_points[0].clone())
    } else {
        Message::DevicesOpen
    };
    let mut item = SidebarItem::new(icons::usb().clone(), title, active, message)
        .muted(!mounted)
        .trailing(dot, true);
    if mounted && let Some(mount) = volume.mount_points.first() {
        item = item
            .on_enter(Message::DragTargetHover(mount.clone()))
            .on_exit(Message::DragTargetLeave(mount.clone()));
    }
    item
}

fn virtual_disk_sidebar_item<'a>(
    theme: &'a RdeTheme,
    app: &'a FilesApp,
    disk: &'a VirtualDisk,
) -> SidebarItem<'a, Message> {
    let id = disk.id;
    let mountpoint = app.vdisk_mounts.get(&id);
    let busy = app.vdisk_busy.get(&id).copied();
    let mounted = mountpoint.is_some();
    let drop_hover = app
        .drag
        .as_ref()
        .filter(|drag| drag.active)
        .and_then(|drag| drag.hover.as_deref())
        .is_some_and(|hover| mountpoint.is_some_and(|mount| mount == hover));
    let active = (app.page == Page::Files
        && mountpoint.is_some_and(|mount| app.current_dir.starts_with(mount)))
        || drop_hover;
    let title = truncate_label(&disk.display_name(), 16).0.into_owned();
    let dot_color = match busy {
        Some(_) => theme.accent(),
        _ if mounted => theme.success(),
        _ => alpha(theme.text_muted(), 0.45),
    };
    let dot = container(Space::new())
        .width(Length::Fixed(7.0))
        .height(Length::Fixed(7.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(dot_color)),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 99.0.into(),
            },
            ..container::Style::default()
        });
    let mut item = SidebarItem::new(
        icons::server().clone(),
        title,
        active,
        Message::VirtualDiskOpen(id),
    )
    .muted(!mounted && busy.is_none())
    .trailing(dot, true);
    if mounted
        && busy.is_none()
        && let Some(mount) = mountpoint
    {
        item = item
            .on_enter(Message::DragTargetHover(mount.clone()))
            .on_exit(Message::DragTargetLeave(mount.clone()));
    }
    item
}

fn virtual_add_sidebar_item<'a>() -> SidebarItem<'a, Message> {
    SidebarItem::new(
        icons::plus().clone(),
        "Adicionar disco virtual",
        false,
        Message::VirtualDiskAddStart,
    )
}

// ---------------------------------------------------------------------------
// Coluna principal: toolbar, busca, conteúdo e rodapé
// ---------------------------------------------------------------------------

fn main_pane<'a>(theme: &'a RdeTheme, app: &'a FilesApp) -> Element<'a, Message> {
    let visible_count = app.visible.len();
    let content_area: Element<'a, Message> =
        RightClickArea::new(content(theme, app), |position| Message::ContextMenuOpen {
            path: None,
            position,
        })
        .into();

    column![content_area, footer(theme, app, visible_count)]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn toolbar<'a>(theme: &'a RdeTheme, app: &'a FilesApp) -> Element<'a, Message> {
    let back = icon_button(
        theme,
        icons::chevron_left().clone(),
        Some("Voltar (Alt+←)"),
        false,
        app.can_back().then_some(Message::Back),
        32.0,
    );
    let forward = icon_button(
        theme,
        icons::chevron_right().clone(),
        Some("Avançar (Alt+→)"),
        false,
        app.can_forward().then_some(Message::Forward),
        32.0,
    );
    let up = icon_button(
        theme,
        icons::arrow_up().clone(),
        Some("Pasta acima (Backspace)"),
        false,
        app.can_up().then_some(Message::Up),
        32.0,
    );
    let refresh = icon_button(
        theme,
        icons::rotate_cw().clone(),
        Some("Recarregar (F5)"),
        false,
        Some(Message::Refresh),
        32.0,
    );
    let search_button = icon_button(
        theme,
        icons::search().clone(),
        Some("Buscar nesta pasta (Ctrl+F)"),
        app.search_active,
        Some(Message::SearchToggle),
        32.0,
    );

    let location: Element<'a, Message> = match &app.location_edit {
        Some(value) => row![
            text_input("Caminho ou pasta…", value)
                .id(LOCATION_INPUT_ID)
                .font(ui_font(&theme.tokens))
                .size(style::INPUT_TEXT_SIZE)
                .on_input(Message::LocationInput)
                .on_submit(Message::LocationSubmit)
                .line_height(style::INPUT_LINE_HEIGHT)
                .padding(style::INPUT_PADDING_COMPACT)
                .width(Length::Fill)
                .style(style::text_input_status(theme, 9.0)),
            Space::new().width(4),
            icon_button(
                theme,
                icons::x().clone(),
                Some("Cancelar (Esc)"),
                false,
                Some(Message::LocationCancel),
                30.0,
            ),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into(),
        None if app.search_active => {
            let input = text_input("Buscar nesta pasta…", &app.query)
                .id(SEARCH_INPUT_ID)
                .font(ui_font(&theme.tokens))
                .size(style::INPUT_TEXT_SIZE)
                .on_input(Message::SearchInput)
                .on_submit(Message::ActivateSelection)
                .line_height(style::INPUT_LINE_HEIGHT)
                .padding(Padding::from([0.0, 3.0]))
                .width(Length::Fill)
                .style(move |_, _| style::search_input(theme));
            let mut contents = row![
                icons::icon(icons::search().clone(), 14.0, theme.text_muted()),
                Space::new().width(6),
                input,
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill);
            if !app.query.is_empty() {
                contents = contents.push(icon_button(
                    theme,
                    icons::x().clone(),
                    Some("Limpar busca (Esc)"),
                    false,
                    Some(Message::SearchClear),
                    24.0,
                ));
            }
            container(contents)
                .height(Length::Fixed(style::SEARCH_BAR_HEIGHT))
                .padding(Padding::from([0.0, 8.0]))
                .align_y(Alignment::Center)
                .width(Length::Fill)
                .style(move |_| style::search_box(theme))
                .into()
        }
        None => container(breadcrumbs(theme, app))
            .width(Length::Fill)
            .height(Length::Fixed(32.0))
            .align_y(Alignment::Center)
            .clip(true)
            .into(),
    };

    let filter_button = icon_button(
        theme,
        icons::filter().clone(),
        Some("Filtros (tipo, data e tamanho)"),
        app.filters.is_active(),
        Some(Message::FilterMenuToggle),
        32.0,
    );
    let menu_button = icon_button(
        theme,
        icons::menu().clone(),
        Some("Menu"),
        app.header_menu == HeaderMenu::Main,
        Some(Message::MainMenuToggle),
        32.0,
    );

    let bar = row![
        back,
        forward,
        up,
        refresh,
        Space::new().width(6),
        search_button,
        Space::new().width(4),
        container(location).width(Length::Fill),
        Space::new().width(4),
        filter_button,
        menu_button,
    ]
    .align_y(Alignment::Center)
    .spacing(2)
    .width(Length::Fill);

    container(bar)
        .padding(pad(0.0, 0.0, 0.0, 0.0))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Alignment::Center)
        .into()
}

/// Ações da página de Dispositivos exibidas no slot central da HeaderBar.
fn devices_header_actions<'a>(theme: &'a RdeTheme, app: &'a FilesApp) -> Element<'a, Message> {
    let mut actions = row![].align_y(Alignment::Center).spacing(4);
    if app.devices_loading {
        actions = actions.push(text(theme, "Atualizando…", 11.0, theme.text_muted()));
    }
    actions = actions
        .push(icon_button(
            theme,
            icons::rotate_cw().clone(),
            Some("Atualizar dispositivos (F5)"),
            false,
            Some(Message::DevicesRefresh),
            30.0,
        ))
        .push(text_button(
            theme,
            "Voltar aos arquivos",
            ButtonTone::Ghost,
            Some(Message::DevicesClose),
        ));
    container(actions)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::End)
        .align_y(Alignment::Center)
        .into()
}

fn breadcrumbs<'a>(theme: &'a RdeTheme, app: &'a FilesApp) -> Element<'a, Message> {
    let crumbs = breadcrumb_segments(&app.current_dir);
    let drag_hover = app
        .drag
        .as_ref()
        .filter(|drag| drag.active)
        .and_then(|drag| drag.hover.as_deref());
    let total = crumbs.len();
    let mut line = row![].align_y(Alignment::Center).spacing(0);

    for (index, (label, target)) in crumbs.into_iter().enumerate() {
        if index > 0 {
            line = line.push(icons::icon(
                icons::chevron_right().clone(),
                12.0,
                alpha(theme.text_muted(), 0.7),
            ));
        }
        let last = index + 1 == total;
        let drop_hover = drag_hover == Some(target.as_path());
        line = line.push(crumb(theme, label, target, last, drop_hover));
    }

    line.into()
}

fn breadcrumb_segments(path: &Path) -> Vec<(String, PathBuf)> {
    let mut segments = Vec::new();
    let mut prefix = PathBuf::new();

    for component in path.components() {
        prefix.push(component.as_os_str());
        let label = match component {
            Component::RootDir => "Sistema".to_string(),
            Component::Normal(name) => name.to_string_lossy().into_owned(),
            _ => continue,
        };
        segments.push((label, prefix.clone()));
    }

    if segments.len() > 4 {
        let hidden_from = segments.len() - 2;
        let ellipsis_target = segments[hidden_from - 1].1.clone();
        let mut compact = vec![segments[0].clone(), ("…".to_string(), ellipsis_target)];
        compact.extend_from_slice(&segments[hidden_from..]);
        compact
    } else {
        segments
    }
}

fn crumb<'a>(
    theme: &'a RdeTheme,
    label: String,
    target: PathBuf,
    last: bool,
    drop_hover: bool,
) -> Element<'a, Message> {
    let fg = if drop_hover {
        theme.accent()
    } else if last {
        theme.text_primary()
    } else {
        theme.text_secondary()
    };
    let content = container(text(theme, label, 12.5, fg)).padding(Padding::from([5.0, 7.0]));

    let base = pressable(
        content,
        Some(Message::Navigate(target.clone())),
        move |hover, press| container::Style {
            background: Some(Background::Color(if drop_hover {
                alpha(theme.accent(), 0.18 + hover * 0.05 + press * 0.04)
            } else {
                alpha(theme.text_primary(), hover * 0.07 + press * 0.06)
            })),
            text_color: Some(theme.text_primary()),
            border: Border {
                color: if drop_hover {
                    alpha(theme.accent(), 0.72)
                } else {
                    Color::TRANSPARENT
                },
                width: if drop_hover { 1.0 } else { 0.0 },
                radius: 7.0.into(),
            },
            ..container::Style::default()
        },
    );
    mouse_area(base)
        .on_enter(Message::DragTargetHover(target.clone()))
        .on_exit(Message::DragTargetLeave(target))
        .into()
}

// ---------------------------------------------------------------------------
// Dispositivos e unidades
// ---------------------------------------------------------------------------

fn devices_page<'a>(theme: &'a RdeTheme, app: &'a FilesApp) -> Element<'a, Message> {
    let header = row![
        icon_badge(theme, icons::usb().clone(), true, 36.0),
        Space::new().width(10),
        column![
            strong(theme, "Dispositivos e unidades", 15.0, theme.text_primary()),
            text(
                theme,
                "Pendrives, partições e discos virtuais SSH/SFTP em um só lugar.",
                11.5,
                theme.text_muted(),
            ),
        ]
        .spacing(2)
        .width(Length::Fill),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let header = container(header).padding(pad(12.0, 14.0, 10.0, 14.0));
    let line = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.text_primary(), 0.08))),
            ..container::Style::default()
        });

    let mut content = column![].spacing(12).width(Length::Fill);

    if let Some(status) = &app.status {
        content = content.push(status_banner(theme, status));
    }
    if let Some(error) = &app.devices_error {
        content = content.push(error_banner(theme, error));
    }

    content = content.push(virtual_disks_section(theme, app));

    if app.devices.groups.is_empty() && app.devices_loading {
        content = content.push(centered_state(
            theme,
            icons::usb().clone(),
            "Lendo dispositivos…",
            "Consultando discos, partições e volumes montados.",
            None,
        ));
    } else if app.devices.groups.is_empty() {
        content = content.push(centered_state(
            theme,
            icons::usb().clone(),
            "Nenhum dispositivo encontrado",
            "Conecte um pendrive ou verifique se o sistema reconhece os discos.",
            Some(text_button(
                theme,
                "Tentar novamente",
                ButtonTone::Primary,
                Some(Message::DevicesRefresh),
            )),
        ));
    } else {
        let removable: Vec<&DiskGroup> = app.devices.removable_groups().collect();
        let internal: Vec<&DiskGroup> = app.devices.internal_groups().collect();

        content = content.push(device_section_heading(
            theme,
            "Dispositivos removíveis",
            removable.len(),
        ));
        if removable.is_empty() {
            content = content.push(empty_devices_card(
                theme,
                icons::usb().clone(),
                "Nenhum pendrive ou disco removível conectado",
                "Ao conectar um USB, o volume aparece aqui automaticamente — mesmo desmontado.",
            ));
        } else {
            for group in removable {
                content = content.push(disk_card(theme, app, group));
            }
        }

        content = content.push(device_section_heading(
            theme,
            "Discos internos e outras partições",
            internal.len(),
        ));
        if internal.is_empty() {
            content = content.push(empty_devices_card(
                theme,
                icons::hard_drive().clone(),
                "Nenhum disco interno detectado",
                "Discos e partições internas aparecerão nesta seção.",
            ));
        } else {
            for group in internal {
                content = content.push(disk_card(theme, app, group));
            }
        }
    }

    let scroll = scrollable(
        container(content)
            .padding(pad(14.0, 14.0, 18.0, 14.0))
            .width(Length::Fill),
    )
    .direction(style::thin_scrollbar())
    .style(style::scrollbar(theme))
    .width(Length::Fill)
    .height(Length::Fill);

    column![header, line, scroll]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn device_section_heading<'a>(
    theme: &'a RdeTheme,
    label: &'a str,
    count: usize,
) -> Element<'a, Message> {
    row![
        section_label(theme, label),
        Space::new().width(6),
        container(text(theme, count.to_string(), 10.5, theme.text_muted()))
            .padding(Padding::from([1.0, 6.0]))
            .style(move |_| container::Style {
                background: Some(Background::Color(alpha(theme.text_primary(), 0.06))),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: theme.radius_pill().into(),
                },
                ..container::Style::default()
            }),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn virtual_disks_section<'a>(theme: &'a RdeTheme, app: &'a FilesApp) -> Element<'a, Message> {
    let count = app.config.virtual_disks.len();
    let heading = row![
        section_label(theme, "Discos virtuais"),
        Space::new().width(6),
        container(text(theme, count.to_string(), 10.5, theme.text_muted()))
            .padding(Padding::from([1.0, 6.0]))
            .style(move |_| container::Style {
                background: Some(Background::Color(alpha(theme.text_primary(), 0.06))),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: theme.radius_pill().into(),
                },
                ..container::Style::default()
            }),
        Space::new().width(Length::Fill),
        text_button(
            theme,
            "Adicionar disco virtual",
            ButtonTone::Primary,
            Some(Message::VirtualDiskAddStart),
        ),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let mut section = column![heading].spacing(8).width(Length::Fill);
    if app.config.virtual_disks.is_empty() {
        section = section.push(empty_devices_card(
            theme,
            icons::server().clone(),
            "Nenhum disco virtual configurado",
            "Adicione um servidor SSH/SFTP para acessar arquivos remotos e transferi-los como uma pasta local.",
        ));
    } else {
        for disk in &app.config.virtual_disks {
            section = section.push(virtual_disk_card(theme, app, disk));
        }
    }
    column![section, Space::new().height(4)]
        .width(Length::Fill)
        .into()
}

fn virtual_disk_card<'a>(
    theme: &'a RdeTheme,
    app: &'a FilesApp,
    disk: &'a VirtualDisk,
) -> Element<'a, Message> {
    let id = disk.id;
    let busy = app.vdisk_busy.get(&id).copied();
    let mounted = app.vdisk_mounts.get(&id);
    let error = app.vdisk_errors.get(&id);
    let interactive = busy.is_none();

    let title = truncate_label(&disk.display_name(), 26).0.into_owned();
    let mut title_row = row![strong(theme, title, 12.5, theme.text_primary())]
        .align_y(Alignment::Center)
        .spacing(6);
    title_row = title_row.push(device_badge(theme, "SSH / SFTP", theme.accent()));

    let connection = truncate_label(&disk.connection_label(), 58).0.into_owned();
    let (status_text, status_color) = match busy {
        Some(VirtualDiskBusy::Mounting) => (
            "Conectando… estabelecendo sessão SSH/SFTP".to_string(),
            theme.accent(),
        ),
        Some(VirtualDiskBusy::Unmounting) => ("Desconectando…".to_string(), theme.accent()),
        Some(VirtualDiskBusy::Removing) => (
            "Desconectando e removendo o disco virtual…".to_string(),
            theme.danger(),
        ),
        None if let Some(mount) = mounted => (
            format!(
                "Conectado · montado em {}",
                truncate_label(&mount.display().to_string(), 38).0
            ),
            theme.success(),
        ),
        None if let Some(error) = error => {
            (truncate_label(error, 72).0.into_owned(), theme.danger())
        }
        None => (
            "Desconectado · clique na barra lateral para conectar.".to_string(),
            theme.text_muted(),
        ),
    };

    let mut actions = row![].spacing(6).align_y(Alignment::Center);
    if mounted.is_some() {
        actions = actions.push(text_button(
            theme,
            "Abrir",
            ButtonTone::Ghost,
            interactive.then_some(Message::VirtualDiskOpen(id)),
        ));
        actions = actions.push(text_button(
            theme,
            "Desmontar",
            ButtonTone::Ghost,
            interactive.then_some(Message::VirtualDiskUnmount(id)),
        ));
    } else {
        let mount_label = match busy {
            Some(VirtualDiskBusy::Mounting) => "Conectando…",
            _ => "Montar",
        };
        actions = actions.push(text_button(
            theme,
            mount_label,
            ButtonTone::Primary,
            interactive.then_some(Message::VirtualDiskMount(id)),
        ));
        actions = actions.push(text_button(
            theme,
            "Editar",
            ButtonTone::Ghost,
            interactive.then_some(Message::VirtualDiskEditStart(id)),
        ));
    }
    actions = actions.push(text_button(
        theme,
        if busy == Some(VirtualDiskBusy::Removing) {
            "Removendo…"
        } else {
            "Remover"
        },
        ButtonTone::Danger,
        interactive.then_some(Message::VirtualDiskRemoveStart(id)),
    ));

    let body = row![
        icon_badge(
            theme,
            icons::server().clone(),
            mounted.is_some() || busy.is_some(),
            34.0
        ),
        Space::new().width(10),
        column![
            title_row,
            text(theme, connection, 11.0, theme.text_secondary()),
            text(theme, status_text, 11.0, status_color),
        ]
        .spacing(3)
        .width(Length::Fill),
        Space::new().width(8),
        actions,
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    container(body)
        .padding(Padding::from([9.0, 10.0]))
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.text_primary(), 0.025))),
            border: Border {
                color: alpha(theme.text_primary(), 0.07),
                width: 1.0,
                radius: theme.radius_button().into(),
            },
            ..container::Style::default()
        })
        .into()
}

fn empty_devices_card<'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    title: &'a str,
    subtitle: &'a str,
) -> Element<'a, Message> {
    container(
        row![
            icon_badge(theme, icon, false, 36.0),
            Space::new().width(10),
            column![
                text(theme, title, 12.5, theme.text_secondary()),
                text(theme, subtitle, 11.0, theme.text_muted()),
            ]
            .spacing(2)
            .width(Length::Fill),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding(Padding::from([12.0, 14.0]))
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(alpha(theme.text_primary(), 0.025))),
        border: Border {
            color: alpha(theme.text_primary(), 0.08),
            width: 1.0,
            radius: theme.radius_button().into(),
        },
        ..container::Style::default()
    })
    .into()
}

fn status_banner<'a>(theme: &'a RdeTheme, status: &'a StatusMessage) -> Element<'a, Message> {
    let color = match status.kind {
        StatusKind::Info => theme.text_secondary(),
        StatusKind::Success => theme.success(),
        StatusKind::Error => theme.danger(),
    };
    container(
        row![
            text(theme, status.text.clone(), 11.5, color),
            Space::new().width(Length::Fill),
            icon_button(
                theme,
                icons::x().clone(),
                Some("Dispensar"),
                false,
                Some(Message::DismissStatus),
                24.0,
            ),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding(pad(7.0, 10.0, 7.0, 12.0))
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(alpha(color, 0.09))),
        border: Border {
            color: alpha(color, 0.22),
            width: 1.0,
            radius: theme.radius_button().into(),
        },
        ..container::Style::default()
    })
    .into()
}

fn error_banner<'a>(theme: &'a RdeTheme, error: &'a str) -> Element<'a, Message> {
    container(
        row![
            icons::icon(icons::x().clone(), 15.0, theme.danger()),
            Space::new().width(8),
            container(text(theme, error, 11.5, theme.danger())).width(Length::Fill),
            Space::new().width(8),
            text_button(
                theme,
                "Tentar novamente",
                ButtonTone::Ghost,
                Some(Message::DevicesRefresh),
            ),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding(Padding::from([8.0, 12.0]))
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(alpha(theme.danger(), 0.09))),
        border: Border {
            color: alpha(theme.danger(), 0.25),
            width: 1.0,
            radius: theme.radius_button().into(),
        },
        ..container::Style::default()
    })
    .into()
}

fn disk_card<'a>(
    theme: &'a RdeTheme,
    app: &'a FilesApp,
    group: &'a DiskGroup,
) -> Element<'a, Message> {
    let disk = &group.disk;
    let icon = if disk.removable {
        icons::usb().clone()
    } else {
        icons::hard_drive().clone()
    };
    let title = disk_display_name(disk);
    let mut meta = vec![disk.name.clone()];
    if let Some(transport) = disk.transport.as_deref().filter(|t| !t.is_empty()) {
        meta.push(transport.to_uppercase());
    }
    meta.push(fs::format_size(disk.size));
    if let Some(serial) = disk.serial.as_deref().filter(|s| !s.is_empty()) {
        meta.push(format!("SN {serial}"));
    }
    let meta = meta.join(" · ");

    let title = truncate_label(&title, 42).0.into_owned();
    let meta = truncate_label(&meta, 64).0.into_owned();
    let mut title_row = row![strong(theme, title, 13.5, theme.text_primary())]
        .align_y(Alignment::Center)
        .spacing(6);
    if disk.system {
        title_row = title_row.push(device_badge(theme, "Sistema", theme.text_muted()));
    }
    if disk.read_only {
        title_row = title_row.push(device_badge(theme, "Somente leitura", theme.text_muted()));
    }

    let header = row![
        icon_badge(theme, icon, disk.removable, 38.0),
        Space::new().width(10),
        column![title_row, text(theme, meta, 11.0, theme.text_muted()),]
            .spacing(3)
            .width(Length::Fill),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let mut volumes = column![].spacing(6).width(Length::Fill);
    for volume in &group.volumes {
        volumes = volumes.push(volume_row(theme, app, volume));
    }

    container(
        column![header, Space::new().height(10), volumes]
            .width(Length::Fill)
            .spacing(0),
    )
    .padding(Padding::from([14.0, 14.0]))
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(alpha(theme.text_primary(), 0.03))),
        border: Border {
            color: alpha(theme.text_primary(), 0.09),
            width: 1.0,
            radius: theme.radius_card().into(),
        },
        ..container::Style::default()
    })
    .into()
}

fn disk_display_name(disk: &DiskInfo) -> String {
    if let Some(model) = disk.model.as_deref().filter(|model| !model.is_empty()) {
        return model.to_string();
    }
    if let Some(vendor) = disk.vendor.as_deref().filter(|vendor| !vendor.is_empty()) {
        return vendor.to_string();
    }
    if disk.removable {
        format!("Dispositivo removível {}", disk.name)
    } else {
        format!("Disco {}", disk.name)
    }
}

fn device_badge<'a>(
    theme: &'a RdeTheme,
    label: impl Into<String>,
    color: Color,
) -> Element<'a, Message> {
    container(text(theme, label.into(), 10.0, color))
        .padding(Padding::from([2.0, 6.0]))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(color, 0.11))),
            border: Border {
                color: alpha(color, 0.22),
                width: 1.0,
                radius: theme.radius_pill().into(),
            },
            ..container::Style::default()
        })
        .into()
}

fn volume_row<'a>(
    theme: &'a RdeTheme,
    app: &'a FilesApp,
    volume: &'a VolumeInfo,
) -> Element<'a, Message> {
    let busy = app.device_busy.as_deref() == Some(volume.path.as_path());
    let mounted = volume.is_mounted();

    let icon = if mounted {
        icons::folder_open().clone()
    } else {
        icons::hard_drive().clone()
    };
    let icon_color = if volume.system {
        theme.text_muted()
    } else if mounted {
        theme.accent()
    } else {
        theme.text_secondary()
    };

    let volume_title = truncate_label(&volume.title(), 34).0.into_owned();
    let mut title_row = row![strong(theme, volume_title, 12.5, theme.text_primary(),)]
        .align_y(Alignment::Center)
        .spacing(6);
    title_row = title_row.push(device_badge(
        theme,
        volume.filesystem_label(),
        if volume.fs_type.is_some() {
            theme.accent()
        } else {
            theme.text_muted()
        },
    ));
    if volume.system {
        title_row = title_row.push(device_badge(theme, "Sistema", theme.text_muted()));
    }
    if volume.read_only {
        title_row = title_row.push(device_badge(theme, "Somente leitura", theme.text_muted()));
    }

    let status_text = if busy {
        match app.device_op {
            Some(DeviceOpKind::Mount) => "Montando…".to_string(),
            Some(DeviceOpKind::Unmount) => "Desmontando…".to_string(),
            Some(DeviceOpKind::Format) => "Formatando…".to_string(),
            None => "Operação em andamento…".to_string(),
        }
    } else if mounted {
        let points = volume
            .mount_points
            .iter()
            .map(|mount| mount.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        format!("Montado em {points}")
    } else {
        "Desmontado".to_string()
    };
    let status_color = if busy {
        theme.accent()
    } else if mounted {
        theme.success()
    } else {
        theme.text_muted()
    };
    let info = format!(
        "{} · {} · {}",
        volume.name,
        fs::format_size(volume.size),
        truncate_label(&status_text, 54).0
    );

    let mut actions = row![].spacing(6).align_y(Alignment::Center);

    if mounted && !busy {
        let mountpoint = volume.mount_points[0].clone();
        actions = actions.push(text_button(
            theme,
            "Abrir",
            ButtonTone::Ghost,
            Some(Message::Navigate(mountpoint)),
        ));
    }

    if volume.system {
        actions = actions.push(
            container(
                row![
                    icons::icon(icons::lock().clone(), 12.0, theme.text_muted()),
                    Space::new().width(5),
                    text(theme, "Protegido", 11.0, theme.text_muted()),
                ]
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([6.0, 4.0])),
        );
    } else {
        if mounted {
            actions = actions.push(text_button(
                theme,
                "Desmontar",
                ButtonTone::Ghost,
                (!busy).then_some(Message::DeviceUnmount(volume.path.clone())),
            ));
        } else {
            actions = actions.push(text_button(
                theme,
                "Montar",
                ButtonTone::Primary,
                (!busy).then_some(Message::DeviceMount(volume.path.clone())),
            ));
        }
        let can_format = !busy && !volume.read_only && !app.available_filesystems.is_empty();
        actions = actions.push(text_button(
            theme,
            "Formatar",
            ButtonTone::Danger,
            can_format.then_some(Message::DeviceFormatStart(volume.path.clone())),
        ));
    }

    let body = row![
        container(icons::icon(icon, 21.0, icon_color))
            .width(Length::Fixed(34.0))
            .height(Length::Fixed(34.0))
            .center_x(Length::Fixed(34.0))
            .center_y(Length::Fixed(34.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(alpha(icon_color, 0.10))),
                border: Border {
                    color: alpha(icon_color, 0.20),
                    width: 1.0,
                    radius: theme.radius_button().into(),
                },
                ..container::Style::default()
            }),
        Space::new().width(10),
        column![title_row, text(theme, info, 11.0, status_color)]
            .spacing(4)
            .width(Length::Fill),
        Space::new().width(8),
        actions,
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    container(body)
        .padding(Padding::from([9.0, 10.0]))
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.text_primary(), 0.025))),
            border: Border {
                color: alpha(theme.text_primary(), 0.07),
                width: 1.0,
                radius: theme.radius_button().into(),
            },
            ..container::Style::default()
        })
        .into()
}

fn compress_chip<'a>(
    theme: &'a RdeTheme,
    format: ArchiveFormat,
    selected: bool,
) -> Element<'a, Message> {
    let fg = if selected {
        theme.accent()
    } else {
        theme.text_secondary()
    };
    let content =
        container(text(theme, format.label(), 11.5, fg)).padding(Padding::from([5.0, 10.0]));

    pressable(
        content,
        Some(Message::CompressFormat(format)),
        move |hover, press| container::Style {
            background: Some(Background::Color(if selected {
                alpha(theme.accent(), 0.15 + hover * 0.05)
            } else {
                alpha(theme.text_primary(), 0.06 + hover * 0.05 + press * 0.04)
            })),
            text_color: Some(fg),
            border: Border {
                color: if selected {
                    alpha(theme.accent(), 0.38)
                } else {
                    alpha(theme.text_primary(), 0.12)
                },
                width: 1.0,
                radius: theme.radius_pill().into(),
            },
            ..container::Style::default()
        },
    )
}

fn format_chip<'a>(
    theme: &'a RdeTheme,
    filesystem: Filesystem,
    selected: bool,
) -> Element<'a, Message> {
    let fg = if selected {
        theme.accent()
    } else {
        theme.text_secondary()
    };
    let content =
        container(text(theme, filesystem.label(), 11.5, fg)).padding(Padding::from([5.0, 10.0]));

    pressable(
        content,
        Some(Message::DeviceFormatFilesystem(filesystem)),
        move |hover, press| container::Style {
            background: Some(Background::Color(if selected {
                alpha(theme.accent(), 0.15 + hover * 0.05)
            } else {
                alpha(theme.text_primary(), 0.06 + hover * 0.05 + press * 0.04)
            })),
            text_color: Some(fg),
            border: Border {
                color: if selected {
                    alpha(theme.accent(), 0.38)
                } else {
                    alpha(theme.text_primary(), 0.12)
                },
                width: 1.0,
                radius: theme.radius_pill().into(),
            },
            ..container::Style::default()
        },
    )
}

// ---------------------------------------------------------------------------
// Conteúdo
// ---------------------------------------------------------------------------

fn content<'a>(theme: &'a RdeTheme, app: &'a FilesApp) -> Element<'a, Message> {
    if let Some(error) = &app.load_error {
        return error_state(theme, error);
    }
    if app.loading && app.entries.is_empty() {
        return centered_state(
            theme,
            icons::folder_open().clone(),
            "Carregando…",
            "Lendo o conteúdo da pasta.",
            None,
        );
    }
    if app.visible.is_empty() {
        return if !app.query.trim().is_empty() {
            centered_state(
                theme,
                icons::search().clone(),
                "Nenhum resultado",
                format!("Nada nesta pasta corresponde a “{}”.", app.query.trim()),
                Some(text_button(
                    theme,
                    "Limpar busca",
                    ButtonTone::Ghost,
                    Some(Message::SearchClear),
                )),
            )
        } else if app.filters.is_active() {
            centered_state(
                theme,
                icons::filter().clone(),
                "Nenhum resultado",
                "Nenhum item corresponde aos filtros ativos.",
                Some(text_button(
                    theme,
                    "Limpar filtros",
                    ButtonTone::Ghost,
                    Some(Message::ClearFilters),
                )),
            )
        } else if app.entries.is_empty() {
            centered_state(
                theme,
                icons::folder_open().clone(),
                "Pasta vazia",
                "Crie uma pasta ou cole arquivos aqui.",
                Some(text_button(
                    theme,
                    "Nova pasta",
                    ButtonTone::Primary,
                    Some(Message::NewFolderStart),
                )),
            )
        } else {
            centered_state(
                theme,
                icons::eye_off().clone(),
                "Somente arquivos ocultos",
                "Ative a visualização de ocultos para vê-los.",
                Some(text_button(
                    theme,
                    "Mostrar ocultos",
                    ButtonTone::Ghost,
                    Some(Message::ToggleHidden),
                )),
            )
        };
    }

    let body: Element<'a, Message> = match app.config.view_mode {
        ViewMode::List => list_view(theme, app),
        ViewMode::Grid => grid_view(theme, app),
    };

    container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn viewport_msg(viewport: scrollable::Viewport) -> Message {
    let bounds = viewport.bounds();
    Message::Scrolled {
        offset_y: viewport.absolute_offset().y,
        viewport_height: bounds.height,
        viewport_width: bounds.width,
    }
}

fn clipped_name<'a>(
    theme: &'a RdeTheme,
    name: &'a str,
    size: f32,
    color: Color,
) -> Element<'a, Message> {
    iced_text(name)
        .size(size)
        .font(ui_font(&theme.tokens))
        .color(color)
        .wrapping(Wrapping::None)
        .into()
}

fn list_view<'a>(theme: &'a RdeTheme, app: &'a FilesApp) -> Element<'a, Message> {
    let header = row![
        Space::new().width(28),
        sort_header(theme, app, SortKey::Name, Length::Fill),
        sort_header(theme, app, SortKey::Size, Length::Fixed(COL_SIZE)),
        sort_header(theme, app, SortKey::Modified, Length::Fixed(COL_MODIFIED)),
        sort_header(theme, app, SortKey::Kind, Length::Fixed(COL_KIND)),
    ]
    .align_y(Alignment::Center)
    .spacing(0)
    .width(Length::Fill);

    let header = container(header)
        .padding(pad(6.0, 14.0, 6.0, 16.0))
        .width(Length::Fill);

    // Virtualização: só as linhas próximas do viewport entram na árvore de
    // widgets; espaçadores mantêm a altura total para a scrollbar e o
    // `scroll_to_selection` continuarem exatos.
    let total = app.visible.len();
    let step = LIST_ROW_HEIGHT + LIST_ROW_SPACING;
    let total_height = (total as f32 * step - LIST_ROW_SPACING).max(0.0) + 8.0;
    let viewport_height = app.viewport_height();
    let max_offset = (total_height - viewport_height).max(0.0);
    let offset = app.scroll_offset().clamp(0.0, max_offset);
    let first = ((offset / step).floor() as usize)
        .min(total)
        .saturating_sub(4);
    let last = (((offset + viewport_height) / step).ceil() as usize)
        .min(total)
        .saturating_add(4);
    let last = last.max(first).min(total);

    let mut rows = column![].spacing(LIST_ROW_SPACING).width(Length::Fill);
    if first > 0 {
        let height = (first as f32 * step - LIST_ROW_SPACING).max(0.0);
        rows = rows.push(Space::new().height(Length::Fixed(height)));
    }
    for &entry_index in &app.visible[first..last] {
        if let Some(entry) = app.entries.get(entry_index) {
            rows = rows.push(list_row(theme, app, entry));
        }
    }
    if last < total {
        let remaining = total - last;
        let height = (remaining as f32 * step - LIST_ROW_SPACING).max(0.0);
        rows = rows.push(Space::new().height(Length::Fixed(height)));
    }

    let scroll = scrollable(container(rows).padding(pad(0.0, 8.0, 8.0, 8.0)))
        .id(SCROLL_ID)
        .on_scroll(viewport_msg)
        .direction(style::thin_scrollbar())
        .style(style::scrollbar(theme))
        .width(Length::Fill)
        .height(Length::Fill);
    let scroll = MarqueeArea::new(scroll, theme.accent());

    column![header, scroll]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn sort_header<'a>(
    theme: &'a RdeTheme,
    app: &'a FilesApp,
    key: SortKey,
    width: Length,
) -> Element<'a, Message> {
    let active = app.config.sort_key == key;
    let arrow = if active {
        if app.config.sort_ascending {
            " ↑"
        } else {
            " ↓"
        }
    } else {
        ""
    };
    let label = format!("{}{arrow}", key.label());
    let fg = if active {
        theme.text_primary()
    } else {
        theme.text_muted()
    };

    let content = container(if active {
        strong(theme, label, 11.5, fg)
    } else {
        text(theme, label, 11.5, fg)
    })
    .width(width)
    .padding(Padding::from([4.0, 6.0]));

    pressable(content, Some(Message::SetSort(key)), move |hover, press| {
        container::Style {
            background: Some(Background::Color(alpha(
                theme.text_primary(),
                hover * 0.06 + press * 0.05,
            ))),
            text_color: Some(fg),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 6.0.into(),
            },
            ..container::Style::default()
        }
    })
}

fn list_row<'a>(
    theme: &'a RdeTheme,
    app: &'a FilesApp,
    entry: &'a EntryInfo,
) -> Element<'a, Message> {
    let selected = app.selection.contains(&entry.path);
    let drop_hover = app
        .drag
        .as_ref()
        .is_some_and(|drag| drag.active && drag.hover.as_deref() == Some(entry.path.as_path()));

    let content = container(
        row![
            entry_icon_element(theme, app, entry, 20.0, selected),
            Space::new().width(8),
            container(clipped_name(theme, &entry.name, 13.0, theme.text_primary()))
                .width(Length::Fill)
                .align_y(Alignment::Center)
                .clip(true),
            container(text(
                theme,
                entry.size_label.clone(),
                12.0,
                theme.text_muted()
            ))
            .width(Length::Fixed(COL_SIZE)),
            container(text(
                theme,
                entry.modified_label.clone(),
                12.0,
                theme.text_muted(),
            ))
            .width(Length::Fixed(COL_MODIFIED)),
            container(text(
                theme,
                entry.kind_label.clone(),
                12.0,
                theme.text_muted()
            ))
            .width(Length::Fixed(COL_KIND)),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding(Padding::from([0.0, 7.0]))
    .width(Length::Fill)
    .height(Length::Fixed(LIST_ROW_HEIGHT))
    .align_y(Alignment::Center);

    let row = Pressable::new(
        content,
        Some(Message::EntryClicked(entry.path.clone())),
        move |hover, press| container::Style {
            background: Some(Background::Color(if drop_hover {
                alpha(theme.accent(), 0.25 + hover * 0.05 + press * 0.04)
            } else if selected {
                alpha(theme.accent(), 0.17 + hover * 0.05 + press * 0.04)
            } else if hover > 0.0 || press > 0.0 {
                alpha(theme.text_primary(), hover * 0.055 + press * 0.06)
            } else {
                Color::TRANSPARENT
            })),
            text_color: Some(theme.text_primary()),
            border: Border {
                color: if drop_hover {
                    alpha(theme.accent(), 0.72)
                } else if selected {
                    alpha(theme.accent(), 0.38)
                } else {
                    Color::TRANSPARENT
                },
                width: 1.0,
                radius: theme.radius_button().into(),
            },
            ..container::Style::default()
        },
    )
    .on_press_start(Message::EntryPressStart(entry.path.clone()));
    let context_path = entry.path.clone();
    let base: Element<'a, Message> =
        RightClickArea::new(row, move |position| Message::ContextMenuOpen {
            path: Some(context_path.clone()),
            position,
        })
        .into();
    wrap_drag_item(base, entry)
}

fn grid_view<'a>(theme: &'a RdeTheme, app: &'a FilesApp) -> Element<'a, Message> {
    // Virtualização por linhas completas da grade: renderiza só as linhas
    // próximas do viewport, mantendo colunas alinhadas e a altura total.
    let columns = app.grid_columns().max(1);
    let total = app.visible.len();
    let total_rows = total.div_ceil(columns);
    let row_step = GRID_CELL_HEIGHT + GRID_SPACING;
    let total_height = if total_rows == 0 {
        GRID_PADDING_TOP + 10.0
    } else {
        GRID_PADDING_TOP
            + total_rows as f32 * GRID_CELL_HEIGHT
            + (total_rows - 1) as f32 * GRID_SPACING
            + 10.0
    };
    let viewport_height = app.viewport_height();
    let max_offset = (total_height - viewport_height).max(0.0);
    let offset = app.scroll_offset().clamp(0.0, max_offset);
    let relative = (offset - GRID_PADDING_TOP).max(0.0);
    let first_row = ((relative / row_step).floor() as usize)
        .min(total_rows)
        .saturating_sub(2);
    let last_row = ((((relative + viewport_height) / row_step).ceil() as usize)
        .min(total_rows)
        .saturating_add(4))
    .max(first_row)
    .min(total_rows);

    let start = (first_row * columns).min(total);
    let end = (last_row * columns).min(total);
    let mut cells: Vec<Element<'a, Message>> = Vec::with_capacity(end.saturating_sub(start));
    for &entry_index in &app.visible[start..end] {
        if let Some(entry) = app.entries.get(entry_index) {
            cells.push(grid_cell(theme, app, entry));
        }
    }

    // `Grid::height` define a altura total/distribuída da grade; para altura
    // fixa por célula usamos Shrink na grade e fixamos a altura no cartão.
    let grid = Grid::new()
        .fluid(GRID_MIN_CELL_WIDTH)
        .spacing(GRID_SPACING)
        .height(Length::Shrink)
        .extend(cells);

    let mut body = column![].spacing(0).width(Length::Fill);
    if first_row > 0 {
        body = body.push(Space::new().height(Length::Fixed(first_row as f32 * row_step)));
    }
    body = body.push(grid);
    if last_row < total_rows {
        let remaining = total_rows - last_row;
        body = body.push(Space::new().height(Length::Fixed(remaining as f32 * row_step)));
    }

    let scroll = scrollable(
        container(body)
            .padding(pad(GRID_PADDING_TOP, 10.0, 10.0, 10.0))
            .width(Length::Fill),
    )
    .id(SCROLL_ID)
    .on_scroll(viewport_msg)
    .direction(style::thin_scrollbar())
    .style(style::scrollbar(theme))
    .width(Length::Fill)
    .height(Length::Fill);
    let scroll = MarqueeArea::new(scroll, theme.accent());

    column![scroll]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn grid_cell<'a>(
    theme: &'a RdeTheme,
    app: &'a FilesApp,
    entry: &'a EntryInfo,
) -> Element<'a, Message> {
    let selected = app.selection.contains(&entry.path);
    let drop_hover = app
        .drag
        .as_ref()
        .is_some_and(|drag| drag.active && drag.hover.as_deref() == Some(entry.path.as_path()));

    let content = container(
        column![
            entry_icon_element(theme, app, entry, 80.0, selected),
            Space::new().height(6),
            container(clipped_name(theme, &entry.name, 12.0, theme.text_primary()))
                .width(Length::Fill)
                .align_x(Alignment::Center)
                .clip(true),
        ]
        .align_x(Alignment::Center)
        .spacing(0)
        .width(Length::Fill),
    )
    .padding(Padding::from([8.0, 8.0]))
    .width(Length::Fill)
    .height(Length::Fixed(GRID_CELL_HEIGHT))
    .align_x(Alignment::Center)
    .align_y(Alignment::Center);

    let cell = Pressable::new(
        content,
        Some(Message::EntryClicked(entry.path.clone())),
        move |hover, press| container::Style {
            background: Some(Background::Color(if drop_hover {
                alpha(theme.accent(), 0.25 + hover * 0.05 + press * 0.04)
            } else if selected {
                alpha(theme.accent(), 0.17 + hover * 0.05 + press * 0.04)
            } else if hover > 0.0 || press > 0.0 {
                alpha(theme.text_primary(), hover * 0.055 + press * 0.06)
            } else {
                Color::TRANSPARENT
            })),
            text_color: Some(theme.text_primary()),
            border: Border {
                color: if drop_hover {
                    alpha(theme.accent(), 0.72)
                } else if selected {
                    alpha(theme.accent(), 0.38)
                } else {
                    Color::TRANSPARENT
                },
                width: 1.0,
                radius: theme.radius_card().into(),
            },
            ..container::Style::default()
        },
    )
    .on_press_start(Message::EntryPressStart(entry.path.clone()));
    let context_path = entry.path.clone();
    let base: Element<'a, Message> =
        RightClickArea::new(cell, move |position| Message::ContextMenuOpen {
            path: Some(context_path.clone()),
            position,
        })
        .into();
    wrap_drag_item(base, entry)
}

/// Envolve um item da lista/grade com os alvos de drop. O início do arrasto
/// vem do `Pressable::on_press_start`, que recebe o evento antes de capturá-lo.
fn wrap_drag_item<'a>(element: Element<'a, Message>, entry: &'a EntryInfo) -> Element<'a, Message> {
    mouse_area(element)
        .on_enter(Message::DragTargetHover(entry.path.clone()))
        .on_exit(Message::DragTargetLeave(entry.path.clone()))
        .into()
}

fn entry_icon(entry: &EntryInfo) -> svg::Handle {
    if entry.is_dir {
        return icons::folder().clone();
    }
    match entry.category {
        EntryCategory::Folder => icons::folder().clone(),
        EntryCategory::Image => icons::file_image().clone(),
        EntryCategory::Audio => icons::file_audio().clone(),
        EntryCategory::Video => icons::file_video().clone(),
        EntryCategory::Archive => icons::file_archive().clone(),
        EntryCategory::AppImage => icons::package().clone(),
        EntryCategory::Code => icons::file_code().clone(),
        EntryCategory::Document => icons::file_text().clone(),
        EntryCategory::Pdf => icons::file_pdf().clone(),
        EntryCategory::Spreadsheet => icons::file_sheet().clone(),
        EntryCategory::Generic => icons::file().clone(),
    }
}

fn entry_icon_element<'a>(
    theme: &'a RdeTheme,
    app: &'a FilesApp,
    entry: &'a EntryInfo,
    size: f32,
    selected: bool,
) -> Element<'a, Message> {
    if entry.category == EntryCategory::AppImage
        && let Some(path) = entry.appimage_icon.as_deref()
        && let Some(element) = appimage_icon_from_file(path, size)
    {
        return element;
    }
    if let Some(ThumbCacheEntry::Ready(handle)) = app.thumbnail(entry) {
        return container(
            image(handle)
                .width(Length::Fixed(size))
                .height(Length::Fixed(size))
                .content_fit(ContentFit::Contain),
        )
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .clip(true)
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.text_primary(), 0.05))),
            border: Border {
                color: alpha(theme.text_primary(), 0.10),
                width: 1.0,
                radius: theme.radius_button().min(8.0).into(),
            },
            ..container::Style::default()
        })
        .into();
    }
    icons::icon(
        entry_icon(entry),
        size,
        entry_icon_color(theme, entry, selected),
    )
}

fn appimage_icon_from_file<'a>(path: &Path, size: f32) -> Option<Element<'a, Message>> {
    let ext = path.extension().and_then(|ext| ext.to_str())?;
    if ext.eq_ignore_ascii_case("svg") {
        Some(icons::icon_original(
            svg::Handle::from_path(path.to_path_buf()),
            size,
        ))
    } else if ["png", "jpg", "jpeg", "webp"]
        .iter()
        .any(|candidate| ext.eq_ignore_ascii_case(candidate))
    {
        Some(
            iced::widget::image(iced::widget::image::Handle::from_path(path.to_path_buf()))
                .width(Length::Fixed(size))
                .height(Length::Fixed(size))
                .content_fit(ContentFit::Contain)
                .into(),
        )
    } else {
        None
    }
}

fn entry_icon_color(theme: &RdeTheme, entry: &EntryInfo, selected: bool) -> Color {
    if entry.broken_link {
        theme.danger()
    } else if entry.is_dir {
        if selected {
            theme.accent()
        } else {
            mix(theme.accent(), theme.text_primary(), 0.2)
        }
    } else if selected {
        theme.text_primary()
    } else {
        theme.text_secondary()
    }
}

fn centered_state<'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    title: impl IntoFragment<'a>,
    subtitle: impl IntoFragment<'a>,
    action: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let mut body = column![
        icon_badge(theme, icon, false, 52.0),
        Space::new().height(14),
        strong(theme, title, 15.0, theme.text_primary()),
        Space::new().height(4),
        text(theme, subtitle, 12.0, theme.text_muted()),
    ]
    .align_x(Alignment::Center)
    .spacing(0);

    if let Some(action) = action {
        body = body.push(Space::new().height(14)).push(action);
    }

    container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
}

fn error_state<'a>(theme: &'a RdeTheme, error: &'a str) -> Element<'a, Message> {
    let body = column![
        icon_badge(theme, icons::folder_open().clone(), false, 52.0),
        Space::new().height(14),
        strong(
            theme,
            "Não foi possível abrir a pasta",
            15.0,
            theme.text_primary()
        ),
        Space::new().height(4),
        container(text(theme, error, 12.0, theme.text_muted()))
            .max_width(440.0)
            .align_x(Alignment::Center),
        Space::new().height(14),
        row![
            text_button(
                theme,
                "Tentar novamente",
                ButtonTone::Primary,
                Some(Message::Refresh),
            ),
            Space::new().width(8),
            text_button(
                theme,
                "Ir para o início",
                ButtonTone::Ghost,
                dirs::home_dir().map(Message::Navigate),
            ),
        ],
    ]
    .align_x(Alignment::Center)
    .spacing(0);

    container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
}

// ---------------------------------------------------------------------------
// Rodapé
// ---------------------------------------------------------------------------

fn footer<'a>(
    theme: &'a RdeTheme,
    app: &'a FilesApp,
    visible_count: usize,
) -> Element<'a, Message> {
    let selected_count = app.selection.len();
    let selected_bytes: u64 = app
        .selection
        .iter()
        .filter_map(|path| app.entry_index.get(path))
        .filter_map(|&index| app.entries.get(index))
        .filter(|entry| !entry.is_dir)
        .map(|entry| entry.size)
        .sum();

    // Rodapé puramente informativo: nenhum botão/controle fica aqui; todas as
    // ações vivem no menu de contexto (botão direito) e no menu hambúrguer.
    let info: Element<'a, Message> =
        if let Some(drag) = app.drag.as_ref().filter(|drag| drag.active) {
            let message = match &drag.hover {
                Some(target) => {
                    let name = target
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("destino");
                    format!("Solte para mover/copiar em “{name}”")
                }
                None => "Arraste até uma pasta ou local da barra lateral (Ctrl copia)".to_string(),
            };
            text(theme, message, 11.5, theme.accent()).into()
        } else if let Some(status) = &app.status {
            let color = match status.kind {
                StatusKind::Info => theme.text_secondary(),
                StatusKind::Success => theme.success(),
                StatusKind::Error => theme.danger(),
            };
            text(
                theme,
                truncate_label(&status.text, 110).0.into_owned(),
                11.5,
                color,
            )
        } else if app.loading && !app.entries.is_empty() {
            text(theme, "Atualizando…", 11.5, theme.text_muted())
        } else if selected_count > 0 {
            let extra = if selected_bytes > 0 {
                format!(" · {}", fs::format_size(selected_bytes))
            } else {
                String::new()
            };
            text(
                theme,
                format!("{selected_count} selecionado(s){extra}"),
                11.5,
                theme.text_secondary(),
            )
        } else {
            let word = if visible_count == 1 { "item" } else { "itens" };
            text(
                theme,
                format!("{visible_count} {word}"),
                11.5,
                theme.text_muted(),
            )
        };

    let line = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.text_primary(), 0.08))),
            ..container::Style::default()
        });

    let mut footer = column![line].width(Length::Fill);
    if let Some(progress) = operation_progress(theme, app) {
        footer = footer.push(progress);
    }
    footer
        .push(
            container(info)
                .padding(Padding::from([6.0, 12.0]))
                .width(Length::Fill)
                .align_y(Alignment::Center),
        )
        .into()
}

/// Barra de progresso da fila de cópia/movimento (exibida acima do rodapé).
fn operation_progress<'a>(theme: &'a RdeTheme, app: &'a FilesApp) -> Option<Element<'a, Message>> {
    let queued = app.pending_ops.len();
    let active = app.active_op.as_ref();
    if active.is_none() && queued == 0 {
        return None;
    }

    let (ratio, title, detail, icon) = if let Some(active) = active {
        let ratio = if active.total_bytes > 0 {
            active.done_bytes as f32 / active.total_bytes as f32
        } else if active.total_items > 0 {
            active.done_items as f32 / active.total_items as f32
        } else {
            0.0
        };
        let dest_name = active
            .dest
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| active.dest.display().to_string());
        let verb = if active.cut { "Movendo" } else { "Copiando" };
        let title = if active.preparing {
            format!(
                "Preparando envio para “{}”…",
                truncate_label(&dest_name, 28).0
            )
        } else if active.current_name.is_empty() {
            format!("{verb} para “{}”…", truncate_label(&dest_name, 28).0)
        } else {
            format!(
                "{verb} “{}” para “{}”…",
                truncate_label(&active.current_name, 32).0,
                truncate_label(&dest_name, 24).0
            )
        };
        let mut detail = if active.total_bytes > 0 {
            format!(
                "{}% · {} / {}",
                (ratio.clamp(0.0, 1.0) * 100.0).round() as u32,
                fs::format_size(active.done_bytes),
                fs::format_size(active.total_bytes)
            )
        } else if active.total_items > 0 {
            format!("{} / {} itens", active.done_items, active.total_items)
        } else {
            "Preparando…".to_string()
        };
        if queued > 0 {
            detail.push_str(&format!(" · +{queued} na fila"));
        }
        let icon = if active.cut {
            icons::scissors().clone()
        } else {
            icons::copy().clone()
        };
        (ratio, title, detail, icon)
    } else {
        (
            0.0,
            "Aguardando operações na fila…".to_string(),
            format!("{queued} na fila"),
            icons::copy().clone(),
        )
    };

    let header = row![
        icons::icon(icon, 13.0, theme.accent()),
        Space::new().width(7),
        container(text(theme, title, 11.5, theme.text_secondary()))
            .width(Length::Fill)
            .clip(true),
        Space::new().width(8),
        text(theme, detail, 11.0, theme.text_muted()),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let body = column![header, progress_bar(theme, ratio, theme.accent(), 5.0),]
        .spacing(5)
        .width(Length::Fill);

    Some(
        container(body)
            .padding(Padding::from([6.0, 12.0]))
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(alpha(theme.accent(), 0.06))),
                ..container::Style::default()
            })
            .into(),
    )
}

// ---------------------------------------------------------------------------
// Diálogos
// ---------------------------------------------------------------------------

fn dialog_panel<'a>(
    theme: &'a RdeTheme,
    app: &'a FilesApp,
    dialog: &'a Dialog,
) -> Element<'a, Message> {
    match dialog {
        Dialog::NewFolder { name, error } => {
            let body = column![
                dialog_header(
                    theme,
                    icons::folder_plus().clone(),
                    "Nova pasta",
                    "Criar uma pasta dentro da pasta atual.",
                ),
                Space::new().height(16),
                dialog_input(
                    theme,
                    NEW_FOLDER_INPUT_ID,
                    "Nome da pasta",
                    name,
                    error.as_deref()
                ),
                Space::new().height(18),
                dialog_actions(
                    theme,
                    "Criar pasta",
                    ButtonTone::Primary,
                    Some(Message::DialogSubmit),
                ),
            ]
            .width(Length::Fill);

            panel(theme, body, Padding::from(20.0))
                .width(Length::Fixed(440.0))
                .into()
        }
        Dialog::Rename {
            target: _,
            name,
            error,
        } => {
            let body = column![
                dialog_header(
                    theme,
                    icons::pencil().clone(),
                    "Renomear",
                    "Informe o novo nome do item selecionado.",
                ),
                Space::new().height(16),
                dialog_input(theme, RENAME_INPUT_ID, "Novo nome", name, error.as_deref()),
                Space::new().height(18),
                dialog_actions(
                    theme,
                    "Renomear",
                    ButtonTone::Primary,
                    Some(Message::DialogSubmit),
                ),
            ]
            .width(Length::Fill);

            panel(theme, body, Padding::from(20.0))
                .width(Length::Fixed(440.0))
                .into()
        }
        Dialog::Delete { targets } => {
            let count = targets.len();
            let title = if count == 1 {
                "Mover para a lixeira?".to_string()
            } else {
                format!("Mover {count} itens para a lixeira?")
            };

            let mut names = column![].spacing(4).width(Length::Fill);
            for target in targets.iter().take(5) {
                let label = target
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| target.display().to_string());
                names = names.push(text(
                    theme,
                    format!("• {label}"),
                    12.0,
                    theme.text_primary(),
                ));
            }
            if count > 5 {
                names = names.push(text(
                    theme,
                    format!("… e mais {} item(ns)", count - 5),
                    11.5,
                    theme.text_muted(),
                ));
            }

            let body = column![
                dialog_header(
                    theme,
                    icons::trash().clone(),
                    title,
                    "Os itens vão para a pasta Lixeira e podem ser recuperados manualmente.",
                ),
                Space::new().height(14),
                subtle_card(theme, names),
                Space::new().height(18),
                dialog_actions(
                    theme,
                    "Mover para lixeira",
                    ButtonTone::Danger,
                    Some(Message::DialogSubmit),
                ),
            ]
            .width(Length::Fill);

            panel(theme, body, Padding::from(20.0))
                .width(Length::Fixed(460.0))
                .into()
        }
        Dialog::Format {
            target,
            filesystem,
            label,
            error,
        } => {
            let mut warning = column![
                row![
                    icons::icon(icons::eraser().clone(), 16.0, theme.danger()),
                    Space::new().width(8),
                    strong(theme, "Todos os dados serão apagados", 12.5, theme.danger(),),
                ]
                .align_y(Alignment::Center),
                text(
                    theme,
                    format!(
                        "O volume “{}” ({}) será formatado. Essa ação não pode ser desfeita.",
                        truncate_label(&target.title(), 30).0,
                        target.path.display()
                    ),
                    11.5,
                    theme.text_secondary(),
                ),
            ]
            .spacing(6)
            .width(Length::Fill);
            if target.is_mounted() {
                warning = warning.push(text(
                    theme,
                    "O volume está montado e será desmontado antes da formatação.",
                    11.5,
                    theme.text_secondary(),
                ));
            }
            if target.whole_disk {
                warning = warning.push(text(
                    theme,
                    "O disco inteiro será formatado sem criar tabela de partições.",
                    11.5,
                    theme.text_secondary(),
                ));
            }
            let warning = container(warning)
                .padding(Padding::from([10.0, 12.0]))
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(alpha(theme.danger(), 0.10))),
                    border: Border {
                        color: alpha(theme.danger(), 0.35),
                        width: 1.0,
                        radius: theme.radius_button().into(),
                    },
                    ..container::Style::default()
                });

            let mut choices = row![].spacing(6).align_y(Alignment::Center);
            for choice in Filesystem::ALL {
                if !app.available_filesystems.contains(&choice) {
                    continue;
                }
                choices = choices.push(format_chip(theme, choice, choice == *filesystem));
            }
            let missing: Vec<String> = Filesystem::ALL
                .into_iter()
                .filter(|choice| !app.available_filesystems.contains(choice))
                .map(|choice| format!("{} ({})", choice.label(), choice.tool_package()))
                .collect();
            let missing_hint = if missing.is_empty() {
                None
            } else {
                Some(format!(
                    "Indisponíveis neste sistema: {}. Instale os pacotes para habilitá-los.",
                    missing.join(", ")
                ))
            };

            let fs_hint = format!(
                "{} · rótulo de até {} caracteres",
                filesystem.description(),
                filesystem.max_label_chars()
            );

            let body = column![
                dialog_header(
                    theme,
                    icons::eraser().clone(),
                    "Formatar volume?",
                    format!("{} · {}", target.title(), target.path.display()),
                ),
                Space::new().height(14),
                warning,
                Space::new().height(16),
                text(theme, "Sistema de arquivos", 11.5, theme.text_secondary()),
                Space::new().height(6),
                choices,
                Space::new().height(6),
                text(theme, fs_hint, 11.0, theme.text_muted()),
                if let Some(missing_hint) = missing_hint {
                    column![
                        Space::new().height(4),
                        text(theme, missing_hint, 10.5, theme.text_muted()),
                    ]
                } else {
                    column![]
                },
                Space::new().height(14),
                dialog_input(
                    theme,
                    FORMAT_LABEL_INPUT_ID,
                    format!(
                        "Rótulo (opcional, até {} caracteres)",
                        filesystem.max_label_chars()
                    ),
                    label,
                    error.as_deref(),
                ),
                Space::new().height(18),
                dialog_actions(
                    theme,
                    format!("Formatar como {}", filesystem.label()),
                    ButtonTone::Danger,
                    Some(Message::DialogSubmit),
                ),
            ]
            .width(Length::Fill);

            panel(theme, body, Padding::from(20.0))
                .width(Length::Fixed(500.0))
                .into()
        }
        Dialog::Elevate {
            pending,
            password,
            error,
        } => {
            let input = text_input("", password)
                .id(ELEVATE_PASSWORD_INPUT_ID)
                .font(ui_font(&theme.tokens))
                .secure(true)
                .size(style::INPUT_TEXT_SIZE)
                .on_input(Message::DialogInput)
                .on_submit(Message::DialogSubmit)
                .line_height(style::INPUT_LINE_HEIGHT)
                .padding(style::INPUT_PADDING_COMPACT)
                .width(Length::Fill)
                .style(style::text_input_status(theme, 9.0));

            let mut password_field = column![
                text(
                    theme,
                    "Senha de administrador",
                    11.5,
                    theme.text_secondary()
                ),
                input,
            ]
            .spacing(6)
            .width(Length::Fill);
            if let Some(error) = error {
                password_field = password_field.push(text(theme, error, 11.5, theme.danger()));
            }

            let body = column![
                dialog_header(
                    theme,
                    icons::lock().clone(),
                    "Autenticação necessária",
                    format!(
                        "Para {}, é necessária permissão de administrador.",
                        pending.description()
                    ),
                ),
                Space::new().height(14),
                subtle_card(
                    theme,
                    text(
                        theme,
                        "A senha é usada apenas para executar esta operação com privilégios administrativos via sudo e não é armazenada.",
                        11.5,
                        theme.text_muted(),
                    ),
                ),
                Space::new().height(14),
                password_field,
                Space::new().height(18),
                dialog_actions(
                    theme,
                    "Autenticar e continuar",
                    ButtonTone::Primary,
                    Some(Message::DialogSubmit),
                ),
            ]
            .width(Length::Fill);

            panel(theme, body, Padding::from(20.0))
                .width(Length::Fixed(470.0))
                .into()
        }
        Dialog::Compress {
            paths,
            name,
            format,
            level,
            error,
        } => {
            let count = paths.len();
            let mut names_card = column![].spacing(3).width(Length::Fill);
            for path in paths.iter().take(4) {
                let label = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
                names_card = names_card.push(text(
                    theme,
                    format!("• {}", truncate_label(&label, 46).0),
                    11.5,
                    theme.text_secondary(),
                ));
            }
            if count > 4 {
                names_card = names_card.push(text(
                    theme,
                    format!("… e mais {} item(ns)", count - 4),
                    11.0,
                    theme.text_muted(),
                ));
            }

            let row1 = row![]
                .spacing(6)
                .align_y(Alignment::Center)
                .push(compress_chip(
                    theme,
                    ArchiveFormat::Tar,
                    *format == ArchiveFormat::Tar,
                ))
                .push(compress_chip(
                    theme,
                    ArchiveFormat::TarGz,
                    *format == ArchiveFormat::TarGz,
                ))
                .push(compress_chip(
                    theme,
                    ArchiveFormat::TarBz2,
                    *format == ArchiveFormat::TarBz2,
                ))
                .push(compress_chip(
                    theme,
                    ArchiveFormat::TarXz,
                    *format == ArchiveFormat::TarXz,
                ));
            let row2 = row![]
                .spacing(6)
                .align_y(Alignment::Center)
                .push(compress_chip(
                    theme,
                    ArchiveFormat::TarZst,
                    *format == ArchiveFormat::TarZst,
                ))
                .push(compress_chip(
                    theme,
                    ArchiveFormat::Zip,
                    *format == ArchiveFormat::Zip,
                ))
                .push(compress_chip(
                    theme,
                    ArchiveFormat::SevenZip,
                    *format == ArchiveFormat::SevenZip,
                ));

            let preview_name = if name.trim().is_empty() {
                "arquivo"
            } else {
                name.trim()
            };

            let level_section: Element<'a, Message> = if format.supports_level() {
                let level_desc = match *level {
                    1..=2 => "Mais rápida",
                    3..=5 => "Leve",
                    6..=7 => "Equilibrada",
                    _ => "Máxima",
                };
                column![
                    row![
                        text(theme, "Nível de compressão", 11.5, theme.text_secondary()),
                        Space::new().width(Length::Fill),
                        strong(
                            theme,
                            format!("{level} · {level_desc}"),
                            11.5,
                            theme.accent(),
                        ),
                    ]
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                    level_slider_range(
                        theme,
                        *level,
                        format.min_level(),
                        format.max_level(),
                        Message::CompressLevel,
                        Message::CompressLevel(*level),
                    ),
                    row![
                        text(theme, "1 · rápida", 10.5, theme.text_muted()),
                        Space::new().width(Length::Fill),
                        text(
                            theme,
                            format!("{} · máxima", format.max_level()),
                            10.5,
                            theme.text_muted(),
                        ),
                    ]
                    .width(Length::Fill),
                ]
                .spacing(6)
                .width(Length::Fill)
                .into()
            } else {
                subtle_card(
                    theme,
                    text(
                        theme,
                        "O formato .tar empacota sem compressão — o nível de compressão não se aplica.",
                        11.5,
                        theme.text_muted(),
                    ),
                )
            };

            let body = column![
                dialog_header(
                    theme,
                    icons::package().clone(),
                    "Compactar arquivos",
                    format!("{count} item(ns) selecionado(s)"),
                ),
                Space::new().height(14),
                subtle_card(theme, names_card),
                Space::new().height(14),
                dialog_input(
                    theme,
                    COMPRESS_NAME_INPUT_ID,
                    "Nome do arquivo (sem extensão)",
                    name,
                    error.as_deref(),
                ),
                Space::new().height(4),
                text(
                    theme,
                    format!("Arquivo final: {}.{}", preview_name, format.extension()),
                    10.5,
                    theme.text_muted(),
                ),
                Space::new().height(14),
                text(theme, "Formato", 11.5, theme.text_secondary()),
                Space::new().height(6),
                row1,
                Space::new().height(4),
                row2,
                Space::new().height(6),
                text(theme, format.description(), 11.0, theme.text_muted()),
                Space::new().height(14),
                level_section,
                Space::new().height(18),
                dialog_actions(
                    theme,
                    format!("Compactar em {}", format.label()),
                    ButtonTone::Primary,
                    Some(Message::DialogSubmit),
                ),
            ]
            .width(Length::Fill);

            panel(theme, body, Padding::from(20.0))
                .width(Length::Fixed(510.0))
                .into()
        }
        Dialog::VirtualDisk {
            editing,
            name,
            host,
            port,
            user,
            remote_path,
            error,
        } => {
            let title = if editing.is_some() {
                "Editar disco virtual"
            } else {
                "Adicionar disco virtual"
            };
            let name_field = dialog_field(
                theme,
                VDISK_NAME_INPUT_ID,
                "Nome (opcional)",
                "Meu servidor",
                name,
                None,
                |value| Message::VirtualDiskInput {
                    field: VirtualDiskField::Name,
                    value,
                },
            );
            let host_field = dialog_field(
                theme,
                VDISK_HOST_INPUT_ID,
                "Servidor",
                "exemplo.com ou 192.168.1.10",
                host,
                None,
                |value| Message::VirtualDiskInput {
                    field: VirtualDiskField::Host,
                    value,
                },
            );
            let port_field = dialog_field(
                theme,
                VDISK_PORT_INPUT_ID,
                "Porta",
                "22",
                port,
                None,
                |value| Message::VirtualDiskInput {
                    field: VirtualDiskField::Port,
                    value,
                },
            );
            let user_field = dialog_field(
                theme,
                VDISK_USER_INPUT_ID,
                "Usuário",
                "padrão: seu usuário local",
                user,
                None,
                |value| Message::VirtualDiskInput {
                    field: VirtualDiskField::User,
                    value,
                },
            );
            let remote_field = dialog_field(
                theme,
                VDISK_REMOTE_INPUT_ID,
                "Pasta remota (opcional)",
                "/home/usuario",
                remote_path,
                None,
                |value| Message::VirtualDiskInput {
                    field: VirtualDiskField::RemotePath,
                    value,
                },
            );

            let fields = column![
                name_field,
                row![
                    container(host_field).width(Length::Fill),
                    Space::new().width(10),
                    container(port_field).width(Length::Fixed(96.0)),
                ]
                .align_y(Alignment::Start),
                row![
                    container(user_field).width(Length::Fixed(186.0)),
                    Space::new().width(10),
                    container(remote_field).width(Length::Fill),
                ]
                .align_y(Alignment::Start),
            ]
            .spacing(12)
            .width(Length::Fill);

            let security = subtle_card(
                theme,
                row![
                    icons::icon(icons::lock().clone(), 15.0, theme.text_secondary()),
                    Space::new().width(8),
                    text(
                        theme,
                        "Chaves SSH e ssh-agent conectam automaticamente. Se o servidor pedir senha, ela será solicitada ao conectar e não é salva.",
                        11.0,
                        theme.text_muted(),
                    ),
                ]
                .align_y(Alignment::Center)
                .width(Length::Fill),
            );

            let mut body = column![
                dialog_header(
                    theme,
                    icons::server().clone(),
                    title,
                    "Acesse arquivos remotos via SSH/SFTP como uma pasta local.",
                ),
                Space::new().height(16),
                if !vdisk::sshfs_available() {
                    column![
                        subtle_card(
                            theme,
                            row![
                                icons::icon(icons::lock().clone(), 15.0, theme.danger()),
                                Space::new().width(8),
                                text(
                                    theme,
                                    "O componente sshfs não foi encontrado. Instale o pacote sshfs (no Arch Linux: sudo pacman -S sshfs) para conectar.",
                                    11.0,
                                    theme.danger(),
                                ),
                            ]
                            .align_y(Alignment::Center)
                            .width(Length::Fill),
                        ),
                        Space::new().height(12),
                    ]
                    .width(Length::Fill)
                } else {
                    column![].width(Length::Fill)
                },
                fields,
                Space::new().height(8),
                text(
                    theme,
                    "Pasta remota vazia monta o diretório inicial do usuário. Porta padrão: 22.",
                    10.5,
                    theme.text_muted(),
                ),
                Space::new().height(14),
                security,
            ]
            .width(Length::Fill);
            if let Some(error) = error {
                body = body.push(Space::new().height(10)).push(text(
                    theme,
                    error,
                    11.5,
                    theme.danger(),
                ));
            }
            body = body.push(Space::new().height(18)).push(dialog_actions(
                theme,
                if editing.is_some() {
                    "Salvar alterações"
                } else {
                    "Adicionar disco virtual"
                },
                ButtonTone::Primary,
                Some(Message::DialogSubmit),
            ));

            panel(theme, body, Padding::from(20.0))
                .width(Length::Fixed(520.0))
                .into()
        }
        Dialog::VirtualDiskAuth {
            target,
            password,
            error,
            open_after,
        } => {
            let input = text_input("", password)
                .id(VDISK_PASSWORD_INPUT_ID)
                .font(ui_font(&theme.tokens))
                .secure(true)
                .size(style::INPUT_TEXT_SIZE)
                .on_input(Message::VirtualDiskPasswordInput)
                .on_submit(Message::DialogSubmit)
                .line_height(style::INPUT_LINE_HEIGHT)
                .padding(style::INPUT_PADDING_COMPACT)
                .width(Length::Fill)
                .style(style::text_input_status(theme, 9.0));

            let mut password_field =
                column![text(theme, "Senha", 11.5, theme.text_secondary()), input,]
                    .spacing(6)
                    .width(Length::Fill);
            if let Some(error) = error {
                password_field = password_field.push(text(theme, error, 11.5, theme.danger()));
            }

            let mut subtitle =
                format!("{} · porta {}", target.user_host(), target.effective_port());
            let remote = target.remote_path.trim();
            if !remote.is_empty() {
                subtitle.push_str(" · ");
                subtitle.push_str(remote);
            }

            let body = column![
                dialog_header(
                    theme,
                    icons::lock().clone(),
                    "Entrar no servidor SSH",
                    subtitle,
                ),
                Space::new().height(14),
                subtle_card(
                    theme,
                    text(
                        theme,
                        format!(
                            "{} pediu autenticação. A senha é usada apenas para montar este disco virtual e não é armazenada.",
                            target.user_host()
                        ),
                        11.5,
                        theme.text_muted(),
                    ),
                ),
                Space::new().height(14),
                password_field,
                Space::new().height(18),
                dialog_actions(
                    theme,
                    if *open_after {
                        "Entrar e abrir"
                    } else {
                        "Entrar e montar"
                    },
                    ButtonTone::Primary,
                    Some(Message::DialogSubmit),
                ),
            ]
            .width(Length::Fill);

            panel(theme, body, Padding::from(20.0))
                .width(Length::Fixed(470.0))
                .into()
        }
        Dialog::VirtualDiskRemove { target } => {
            let mounted = app.vdisk_mounts.contains_key(&target.id);
            let mut details = column![
                strong(theme, target.display_name(), 12.5, theme.text_primary()),
                text(theme, target.connection_label(), 11.5, theme.text_muted()),
            ]
            .spacing(4)
            .width(Length::Fill);
            if mounted {
                details = details.push(text(
                    theme,
                    "Ele está conectado agora e será desmontado antes de ser removido.",
                    11.0,
                    theme.text_secondary(),
                ));
            }
            let body = column![
                dialog_header(
                    theme,
                    icons::trash().clone(),
                    "Remover disco virtual?",
                    "O disco virtual será retirado da barra lateral e dos dispositivos.",
                ),
                Space::new().height(14),
                subtle_card(theme, details),
                Space::new().height(14),
                text(
                    theme,
                    "Os arquivos no servidor remoto não são apagados.",
                    11.0,
                    theme.text_muted(),
                ),
                Space::new().height(18),
                dialog_actions(
                    theme,
                    "Remover disco virtual",
                    ButtonTone::Danger,
                    Some(Message::DialogSubmit),
                ),
            ]
            .width(Length::Fill);

            panel(theme, body, Padding::from(20.0))
                .width(Length::Fixed(470.0))
                .into()
        }
        Dialog::Shortcuts => {
            let left = column![
                shortcut_group(theme, "Arquivos", SHORTCUTS_FILES),
                shortcut_group(theme, "Seleção e navegação", SHORTCUTS_SELECTION),
            ]
            .spacing(16)
            .width(Length::Fill);
            let right = column![
                shortcut_group(theme, "Visualização", SHORTCUTS_VIEW),
                shortcut_group(theme, "Mouse e arrasto", SHORTCUTS_MOUSE),
            ]
            .spacing(16)
            .width(Length::Fill);

            let body = column![
                dialog_header(
                    theme,
                    icons::mouse_pointer_click().clone(),
                    "Atalhos de teclado",
                    "Trabalhe sem precisar clicar nos botões.",
                ),
                Space::new().height(16),
                row![left, Space::new().width(22), right].width(Length::Fill),
                Space::new().height(6),
                text(
                    theme,
                    "Dica: selecione vários itens arrastando no fundo vazio ou com Ctrl/Shift e arraste-os para uma pasta, barra lateral ou caminho.",
                    10.5,
                    theme.text_muted(),
                ),
            ]
            .width(Length::Fill);

            panel(theme, body, Padding::from(20.0))
                .width(Length::Fixed(720.0))
                .into()
        }
    }
}

const SHORTCUTS_FILES: &[(&str, &str)] = &[
    ("Copiar seleção", "Ctrl+C"),
    ("Recortar seleção", "Ctrl+X"),
    ("Colar na pasta atual", "Ctrl+V"),
    ("Renomear", "F2"),
    ("Mover para a lixeira", "Delete"),
    ("Nova pasta", "Ctrl+Shift+N"),
];

const SHORTCUTS_SELECTION: &[(&str, &str)] = &[
    ("Selecionar tudo", "Ctrl+A"),
    ("Limpar seleção", "Ctrl+Shift+A"),
    ("Abrir item", "Enter"),
    ("Pasta acima", "Backspace / Alt+↑"),
    ("Voltar / avançar", "Alt+← / Alt+→"),
    ("Início / fim", "Home / End"),
    ("Página anterior / próxima", "PgUp / PgDn"),
];

const SHORTCUTS_VIEW: &[(&str, &str)] = &[
    ("Atualizar", "F5 / Ctrl+R"),
    ("Mostrar/ocultar ocultos", "Ctrl+H"),
    ("Lista / grade", "Ctrl+1 / Ctrl+2"),
    ("Editar caminho", "Ctrl+L"),
    ("Filtrar nesta pasta", "Ctrl+F"),
    ("Dispositivos e unidades", "Ctrl+D"),
    ("Ajuda de atalhos", "F1 / Ctrl+/"),
];

const SHORTCUTS_MOUSE: &[(&str, &str)] = &[
    ("Selecionar área", "Arrastar no fundo"),
    ("Seleção alternada", "Ctrl+clique"),
    ("Seleção em intervalo", "Shift+clique"),
    ("Mover itens", "Arrastar até pasta/local"),
    ("Copiar ao arrastar", "Ctrl+arrastar"),
    ("Soltar na Lixeira", "Arrastar até Lixeira"),
    ("Cancelar / fechar", "Esc"),
];

fn shortcut_group<'a>(
    theme: &'a RdeTheme,
    title: &'a str,
    items: &'static [(&'static str, &'static str)],
) -> Element<'a, Message> {
    let mut body = column![
        container(text(theme, title, 11.0, theme.accent())).width(Length::Fill),
        Space::new().height(2),
    ]
    .spacing(4)
    .width(Length::Fill);
    for (label, keys) in items {
        let key = container(text(theme, *keys, 10.0, theme.text_primary()))
            .padding(Padding::from([2.0, 6.0]))
            .style(move |_| container::Style {
                background: Some(Background::Color(alpha(theme.text_primary(), 0.08))),
                border: Border {
                    color: alpha(theme.text_primary(), 0.12),
                    width: 1.0,
                    radius: 5.0.into(),
                },
                ..container::Style::default()
            });
        body = body.push(
            row![
                text(theme, *label, 11.5, theme.text_secondary()),
                Space::new().width(Length::Fill),
                Space::new().width(8),
                key,
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
        );
    }
    body.into()
}

fn dialog_header<'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    title: impl IntoFragment<'a>,
    subtitle: impl IntoFragment<'a>,
) -> Element<'a, Message> {
    row![
        icon_badge(theme, icon, true, 36.0),
        Space::new().width(10),
        column![
            strong(theme, title, 15.0, theme.text_primary()),
            text(theme, subtitle, 11.5, theme.text_muted()),
        ]
        .spacing(2)
        .width(Length::Fill),
        icon_button(
            theme,
            icons::x().clone(),
            Some("Cancelar (Esc)"),
            false,
            Some(Message::DialogCancel),
            28.0,
        ),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn dialog_field<'a>(
    theme: &'a RdeTheme,
    id: &'static str,
    label: impl IntoFragment<'a>,
    placeholder: &'a str,
    value: &'a str,
    error: Option<&'a str>,
    on_input: impl Fn(String) -> Message + 'a,
) -> Element<'a, Message> {
    let mut body = column![
        text(theme, label, 11.5, theme.text_secondary()),
        text_input(placeholder, value)
            .id(id)
            .font(ui_font(&theme.tokens))
            .size(style::INPUT_TEXT_SIZE)
            .on_input(on_input)
            .on_submit(Message::DialogSubmit)
            .line_height(style::INPUT_LINE_HEIGHT)
            .padding(style::INPUT_PADDING_COMPACT)
            .width(Length::Fill)
            .style(style::text_input_status(theme, 9.0)),
    ]
    .spacing(6)
    .width(Length::Fill);

    if let Some(error) = error {
        body = body.push(text(theme, error, 11.5, theme.danger()));
    }

    body.into()
}

fn dialog_input<'a>(
    theme: &'a RdeTheme,
    id: &'static str,
    label: impl IntoFragment<'a>,
    value: &'a str,
    error: Option<&'a str>,
) -> Element<'a, Message> {
    dialog_field(theme, id, label, "", value, error, Message::DialogInput)
}

fn dialog_actions<'a>(
    theme: &'a RdeTheme,
    confirm_label: impl IntoFragment<'a>,
    tone: ButtonTone,
    confirm: Option<Message>,
) -> Element<'a, Message> {
    row![
        Space::new().width(Length::Fill),
        text_button(
            theme,
            "Cancelar",
            ButtonTone::Ghost,
            Some(Message::DialogCancel),
        ),
        Space::new().width(8),
        text_button(theme, confirm_label, tone, confirm),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}
