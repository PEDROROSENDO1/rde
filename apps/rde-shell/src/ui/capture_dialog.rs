//! Diálogo "Capturar e gravar" aberto pelo Control Center.
//!
//! Duas abas no estilo GNOME:
//! - **Captura de tela**: tela inteira (`grim`), região (`slurp` + `grim -g`) ou
//!   uma janela da lista do compositor (`grim -T <id>`);
//! - **Gravar tela**: tela/região ou janela, abrindo o seletor do portal
//!   ScreenCast do Pila; quando já há uma gravação, mostra o estado e o botão
//!   para pará-la.

use crate::shell::CaptureState;
use crate::ui::{CaptureDialogMode, Message};
use iced::widget::{Space, column, container, mouse_area, row, scrollable, svg};
use iced::{Alignment, Background, Border, Element, Length, Padding};
use rde_core::truncate_label;
use rde_platform::capture_config::RecordingSource;
use rde_platform::windows::WindowInfo;
use rde_ui::icons;
use rde_ui::prelude::*;

const DIALOG_WIDTH: f32 = 560.0;

#[derive(Clone, Copy)]
enum DialogButtonTone {
    Danger,
}

pub fn view<'a>(theme: &'a RdeTheme, state: &'a CaptureState, appear: f32) -> Element<'a, Message> {
    let appear = appear.clamp(0.0, 1.0);
    let mode = state.dialog_mode;

    let body = match mode {
        CaptureDialogMode::Screenshot => screenshot_body(theme, state),
        CaptureDialogMode::Record => record_body(theme, state),
    };

    let content = column![
        header(theme, mode),
        mode_switcher(theme, mode),
        body,
        footer(theme, mode),
    ]
    .spacing(12)
    .width(Length::Fill);

    let card = container(content)
        .width(Length::Fixed(DIALOG_WIDTH))
        .padding(Padding::from([17.0, 18.0]))
        .style(move |_| style::popover(theme));
    let card = mouse_area(card).on_press(Message::Noop);

    let center = container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .padding(Padding {
            top: (1.0 - appear) * 28.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        });

    mouse_area(scrim(center))
        .on_press(Message::CloseOverlays)
        .into()
}

fn header<'a>(theme: &'a RdeTheme, mode: CaptureDialogMode) -> Element<'a, Message> {
    let (icon, subtitle) = match mode {
        CaptureDialogMode::Screenshot => (
            icons::monitor().clone(),
            "Captura em WebP da tela inteira, de uma região ou janela",
        ),
        CaptureDialogMode::Record => (
            icons::video().clone(),
            "Gravação em WebM da tela, de uma região ou janela",
        ),
    };

    row![
        icon_badge(theme, icon, true, 38.0),
        Space::new().width(11),
        column![
            strong(theme, "Capturar e gravar", 16.0, theme.text_primary()),
            text(theme, subtitle, 11.0, theme.text_muted()),
        ]
        .spacing(1),
        Space::new().width(Length::Fill),
        icon_pill(
            theme,
            icons::x().clone(),
            Some("Fechar"),
            false,
            Message::CloseOverlays,
        ),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn mode_switcher<'a>(theme: &'a RdeTheme, mode: CaptureDialogMode) -> Element<'a, Message> {
    row![
        mode_tab(
            theme,
            icons::image().clone(),
            "Captura de tela",
            mode == CaptureDialogMode::Screenshot,
            Message::CaptureDialogModeChanged(CaptureDialogMode::Screenshot),
        ),
        Space::new().width(8),
        mode_tab(
            theme,
            icons::video().clone(),
            "Gravar tela",
            mode == CaptureDialogMode::Record,
            Message::CaptureDialogModeChanged(CaptureDialogMode::Record),
        ),
    ]
    .width(Length::Fill)
    .into()
}

fn mode_tab<'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    label: &'a str,
    active: bool,
    message: Message,
) -> Element<'a, Message> {
    let icon_color = if active {
        theme.accent()
    } else {
        theme.text_muted()
    };
    let label_color = if active {
        theme.text_primary()
    } else {
        theme.text_secondary()
    };
    let content = row![
        icons::icon(icon, 14.0, icon_color),
        Space::new().width(7),
        strong(theme, label, 11.5, label_color),
    ]
    .align_y(Alignment::Center);

    let tab = container(button_align(content, Alignment::Center))
        .width(Length::FillPortion(1))
        .height(Length::Fixed(38.0));

    pressable(tab, Some(message), move |hover, press| {
        let background = if active {
            alpha(theme.accent(), 0.14 + 0.05 * hover + 0.04 * press)
        } else {
            alpha(theme.text_primary(), 0.035 + 0.045 * hover + 0.035 * press)
        };
        let border = if active {
            alpha(theme.accent(), 0.34 + 0.14 * hover)
        } else {
            alpha(theme.text_primary(), 0.08 + 0.05 * hover)
        };
        container::Style {
            background: Some(Background::Color(background)),
            text_color: Some(label_color),
            border: Border {
                color: border,
                width: 1.0,
                radius: 11.0.into(),
            },
            ..container::Style::default()
        }
    })
}

fn screenshot_body<'a>(theme: &'a RdeTheme, state: &'a CaptureState) -> Element<'a, Message> {
    let busy = state.screenshot_pending;
    let mut body = column![].spacing(11).width(Length::Fill);

    if busy {
        body = body.push(notice(
            theme,
            icons::image().clone(),
            theme.accent(),
            "Capturando tela… o arquivo será salvo em ~/Pictures.",
        ));
    }

    body = body.push(
        row![
            target_card(
                theme,
                icons::monitor().clone(),
                "Tela inteira",
                "Captura todos os monitores",
                !busy,
                (!busy).then_some(Message::TakeScreenshot),
            ),
            Space::new().width(8),
            target_card(
                theme,
                icons::scissors().clone(),
                "Região",
                "Arraste para selecionar a área",
                !busy,
                (!busy).then_some(Message::TakeScreenshotRegion),
            ),
        ]
        .width(Length::Fill),
    );

    let list_header = window_list_header(theme, state);
    body = body.push(list_header).push(window_list(theme, state, busy));

    surface_card(theme, body)
}

fn window_list_header<'a>(theme: &'a RdeTheme, state: &'a CaptureState) -> Element<'a, Message> {
    let mut header = row![section_label(theme, "JANELAS ABERTAS")]
        .align_y(Alignment::Center)
        .width(Length::Fill);

    if !state.windows_loading && !state.windows_failed && !state.windows.is_empty() {
        header = header
            .push(Space::new().width(6))
            .push(count_pill(theme, state.windows.len()));
    }

    header = header
        .push(Space::new().width(Length::Fill))
        .push(refresh_chip(theme, state.windows_loading));

    header.into()
}

fn count_pill<'a>(theme: &'a RdeTheme, count: usize) -> Element<'a, Message> {
    container(text(theme, format!("{count}"), 9.5, theme.text_secondary()))
        .padding(Padding::from([2.0, 7.0]))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.text_primary(), 0.055))),
            border: Border {
                color: alpha(theme.text_primary(), 0.08),
                width: 1.0,
                radius: 999.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

fn refresh_chip<'a>(theme: &'a RdeTheme, loading: bool) -> Element<'a, Message> {
    let label = if loading {
        "Atualizando…"
    } else {
        "Atualizar"
    };
    let foreground = if loading {
        alpha(theme.text_muted(), 0.65)
    } else {
        theme.text_secondary()
    };
    let message = (!loading).then_some(Message::RefreshCaptureWindows);

    let content = row![
        icons::icon(icons::rotate_cw().clone(), 11.0, foreground),
        Space::new().width(4),
        text(theme, label, 9.5, foreground),
    ]
    .align_y(Alignment::Center);

    let chip = container(content)
        .height(Length::Fixed(25.0))
        .padding(Padding::from([0.0, 8.0]))
        .align_y(Alignment::Center);

    pressable(chip, message, move |hover, press| {
        if loading {
            return container::Style::default();
        }
        container::Style {
            background: Some(Background::Color(alpha(
                theme.text_primary(),
                0.05 + 0.045 * hover + 0.035 * press,
            ))),
            text_color: Some(foreground),
            border: Border {
                color: alpha(theme.text_primary(), 0.09 + 0.06 * hover),
                width: 1.0,
                radius: 999.0.into(),
            },
            ..container::Style::default()
        }
    })
}

fn window_list<'a>(
    theme: &'a RdeTheme,
    state: &'a CaptureState,
    busy: bool,
) -> Element<'a, Message> {
    if state.windows_loading {
        return list_state(
            theme,
            icons::rotate_cw().clone(),
            "Carregando janelas…",
            "Consultando o compositor via Pila.",
            None,
        );
    }
    if state.windows_failed {
        return list_state(
            theme,
            icons::monitor().clone(),
            "Não foi possível listar as janelas",
            "O Pila não respondeu. Tente atualizar ou capture a tela inteira.",
            None,
        );
    }
    if state.windows.is_empty() {
        return list_state(
            theme,
            icons::copy().clone(),
            "Nenhuma janela aberta",
            "Abra um aplicativo ou use Tela inteira / Região.",
            None,
        );
    }

    let mut list = column![].spacing(3).width(Length::Fill);
    for window in &state.windows {
        list = list.push(window_row(theme, window, busy));
    }

    if state.windows.len() > 4 {
        container(
            scrollable(list)
                .direction(style::thin_scrollbar())
                .style(style::scrollbar(theme))
                .height(Length::Fixed(193.0)),
        )
        .width(Length::Fill)
        .into()
    } else {
        list.into()
    }
}

fn list_state<'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    title: &'a str,
    subtitle: &'a str,
    extra: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let mut content = column![
        icon_badge(theme, icon, false, 32.0),
        Space::new().height(8),
        strong(theme, title, 12.0, theme.text_secondary()),
        text(theme, subtitle, 10.5, theme.text_muted()),
    ]
    .spacing(0)
    .align_x(Alignment::Center);
    if let Some(extra) = extra {
        content = content.push(Space::new().height(8)).push(extra);
    }

    container(content)
        .width(Length::Fill)
        .height(Length::Fixed(128.0))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
}

fn window_row<'a>(theme: &'a RdeTheme, window: &'a WindowInfo, busy: bool) -> Element<'a, Message> {
    let raw_title = if window.title.trim().is_empty() {
        if window.app_id.trim().is_empty() {
            "Janela sem título".to_string()
        } else {
            window.app_id.clone()
        }
    } else {
        window.title.clone()
    };
    let (short_title, _) = truncate_label(&raw_title, 44);
    let short_title = short_title.into_owned();

    let app_label = if window.app_id.trim().is_empty() {
        "aplicativo".to_string()
    } else {
        let (short, _) = truncate_label(window.app_id.trim(), 24);
        short.into_owned()
    };
    let subtitle = format!(
        "{app_label} · {}×{}",
        window.width.max(0),
        window.height.max(0)
    );

    let foreground = if busy {
        alpha(theme.text_primary(), 0.45)
    } else {
        theme.text_primary()
    };
    let muted = if busy {
        alpha(theme.text_muted(), 0.55)
    } else {
        theme.text_muted()
    };

    let glyph = container(strong(
        theme,
        app_initial(window),
        11.5,
        if window.focused && !busy {
            theme.accent()
        } else {
            theme.text_secondary()
        },
    ))
    .width(Length::Fixed(28.0))
    .height(Length::Fixed(28.0))
    .center_x(Length::Fixed(28.0))
    .center_y(Length::Fixed(28.0))
    .style(move |_| container::Style {
        background: Some(Background::Color(if window.focused {
            alpha(theme.accent(), 0.15)
        } else {
            alpha(theme.text_primary(), 0.055)
        })),
        border: Border {
            color: if window.focused {
                alpha(theme.accent(), 0.30)
            } else {
                alpha(theme.text_primary(), 0.09)
            },
            width: 1.0,
            radius: 8.0.into(),
        },
        ..container::Style::default()
    });

    let mut content = row![
        glyph,
        Space::new().width(10),
        column![
            strong(theme, short_title, 11.5, foreground),
            text(theme, subtitle, 10.0, muted),
        ]
        .spacing(1),
        Space::new().width(Length::Fill),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if window.focused {
        content = content
            .push(focused_pill(theme, busy))
            .push(Space::new().width(6));
    }
    content = content.push(icons::icon(
        icons::chevron_right().clone(),
        14.0,
        if busy {
            alpha(theme.text_muted(), 0.4)
        } else {
            theme.text_muted()
        },
    ));

    let item = container(button_align(content, Alignment::Start))
        .width(Length::Fill)
        .height(Length::Fixed(46.0))
        .padding(Padding::from([0.0, 7.0]));

    let message = (!busy).then(|| Message::TakeScreenshotWindow(window.id.clone()));
    pressable(item, message, move |hover, press| container::Style {
        background: Some(Background::Color(alpha(
            theme.accent(),
            0.055 * hover + 0.05 * press,
        ))),
        text_color: Some(foreground),
        border: Border {
            color: alpha(theme.accent(), 0.24 * hover + 0.10 * press),
            width: 1.0,
            radius: 9.0.into(),
        },
        ..container::Style::default()
    })
}

fn focused_pill<'a>(theme: &'a RdeTheme, busy: bool) -> Element<'a, Message> {
    let color = if busy {
        alpha(theme.accent(), 0.55)
    } else {
        theme.accent()
    };
    container(text(theme, "Em foco", 9.0, color))
        .padding(Padding::from([2.0, 7.0]))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.accent(), 0.10))),
            border: Border {
                color: alpha(theme.accent(), 0.24),
                width: 1.0,
                radius: 999.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

fn app_initial(window: &WindowInfo) -> String {
    let source = if !window.app_id.trim().is_empty() {
        window.app_id.trim()
    } else {
        window.title.trim()
    };
    source
        .chars()
        .next()
        .map(|ch| ch.to_uppercase().collect::<String>())
        .unwrap_or_else(|| "•".to_string())
}

fn target_card<'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    title: &'a str,
    subtitle: &'a str,
    enabled: bool,
    message: Option<Message>,
) -> Element<'a, Message> {
    let foreground = if enabled {
        theme.text_primary()
    } else {
        alpha(theme.text_primary(), 0.45)
    };
    let muted = if enabled {
        theme.text_muted()
    } else {
        alpha(theme.text_muted(), 0.55)
    };

    let content = column![
        icon_badge(theme, icon, enabled, 32.0),
        Space::new().height(8),
        strong(theme, title, 12.5, foreground),
        container(text(theme, subtitle, 10.5, muted)).width(Length::Fill),
    ]
    .spacing(1)
    .width(Length::Fill);

    let card = container(content)
        .width(Length::FillPortion(1))
        .height(Length::Fixed(98.0))
        .padding(Padding::from([11.0, 12.0]));

    pressable(card, message, move |hover, press| {
        let background = if enabled {
            alpha(theme.accent(), 0.025 + 0.06 * hover + 0.045 * press)
        } else {
            alpha(theme.text_primary(), 0.02)
        };
        let border = if enabled {
            alpha(theme.accent(), 0.14 + 0.34 * hover + 0.10 * press)
        } else {
            alpha(theme.text_primary(), 0.06)
        };
        container::Style {
            background: Some(Background::Color(background)),
            text_color: Some(foreground),
            border: Border {
                color: border,
                width: 1.0,
                radius: 12.0.into(),
            },
            ..container::Style::default()
        }
    })
}

fn record_body<'a>(theme: &'a RdeTheme, state: &'a CaptureState) -> Element<'a, Message> {
    let active = state.recording || state.recording_starting;
    if active {
        return surface_card(theme, active_recording(theme, state));
    }

    let busy = state.record_pending;
    let mut body = column![].spacing(10).width(Length::Fill);

    if busy {
        body = body.push(notice(
            theme,
            icons::video().clone(),
            theme.accent(),
            "Abrindo o seletor de captura do Pila…",
        ));
    }

    body = body
        .push(source_row(
            theme,
            icons::monitor().clone(),
            "Tela ou região",
            "Escolha o monitor ou uma região no seletor do Pila",
            !busy,
            (!busy).then_some(Message::StartRecordingSource(RecordingSource::Monitor)),
        ))
        .push(source_row(
            theme,
            icons::copy().clone(),
            "Janela",
            "Escolha uma janela aberta no seletor do Pila",
            !busy,
            (!busy).then_some(Message::StartRecordingSource(RecordingSource::Window)),
        ))
        .push(notice(
            theme,
            icons::folder().clone(),
            theme.text_muted(),
            "O seletor do portal ScreenCast será aberto. O vídeo é salvo em ~/Vídeos/recording_*.webm.",
        ));

    surface_card(theme, body)
}

fn active_recording<'a>(theme: &'a RdeTheme, state: &'a CaptureState) -> Element<'a, Message> {
    let starting = state.recording_starting;
    let pending = state.record_pending;
    let (title, subtitle, pill, button_label) = if starting {
        (
            "Aguardando seleção no portal…",
            "Escolha a tela, região ou janela no seletor do Pila.",
            "AGUARDANDO",
            if pending {
                "Cancelando…"
            } else {
                "Cancelar gravação"
            },
        )
    } else {
        (
            "Gravação em andamento",
            "O arquivo WebM é finalizado e salvo em ~/Vídeos ao parar.",
            "REC",
            if pending {
                "Parando gravação…"
            } else {
                "Parar gravação"
            },
        )
    };

    let badge = container(icons::icon(icons::video().clone(), 17.0, theme.danger()))
        .width(Length::Fixed(42.0))
        .height(Length::Fixed(42.0))
        .center_x(Length::Fixed(42.0))
        .center_y(Length::Fixed(42.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.danger(), 0.16))),
            border: Border {
                color: alpha(theme.danger(), 0.34),
                width: 1.0,
                radius: 13.0.into(),
            },
            ..container::Style::default()
        });

    let status = row![
        badge,
        Space::new().width(11),
        column![
            row![
                strong(theme, title, 13.0, theme.text_primary()),
                Space::new().width(7),
                rec_badge(theme, pill),
            ]
            .align_y(Alignment::Center),
            container(text(theme, subtitle, 10.5, theme.text_muted())).width(Length::Fill),
        ]
        .spacing(2)
        .width(Length::Fill),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    column![
        status,
        Space::new().height(13),
        dialog_button(
            theme,
            icons::x().clone(),
            button_label,
            DialogButtonTone::Danger,
            (!pending).then_some(Message::ToggleRecording),
        ),
        Space::new().height(10),
        row![
            icons::icon(icons::folder().clone(), 12.0, theme.text_muted()),
            Space::new().width(6),
            text(
                theme,
                "O vídeo será salvo em ~/Vídeos/recording_*.webm",
                10.0,
                theme.text_muted()
            ),
        ]
        .align_y(Alignment::Center),
    ]
    .width(Length::Fill)
    .into()
}

fn rec_badge<'a>(theme: &'a RdeTheme, label: &'a str) -> Element<'a, Message> {
    let dot = container(Space::new())
        .width(Length::Fixed(6.0))
        .height(Length::Fixed(6.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(theme.danger())),
            border: Border {
                radius: 999.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        });

    container(
        row![
            dot,
            Space::new().width(5),
            text(theme, label, 9.0, theme.danger()),
        ]
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([3.0, 8.0]))
    .style(move |_| container::Style {
        background: Some(Background::Color(alpha(theme.danger(), 0.13))),
        border: Border {
            color: alpha(theme.danger(), 0.30),
            width: 1.0,
            radius: 999.0.into(),
        },
        ..container::Style::default()
    })
    .into()
}

fn source_row<'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    title: &'a str,
    subtitle: &'a str,
    enabled: bool,
    message: Option<Message>,
) -> Element<'a, Message> {
    let foreground = if enabled {
        theme.text_primary()
    } else {
        alpha(theme.text_primary(), 0.45)
    };
    let muted = if enabled {
        theme.text_muted()
    } else {
        alpha(theme.text_muted(), 0.55)
    };

    let content = row![
        icon_badge(theme, icon, enabled, 34.0),
        Space::new().width(11),
        column![
            strong(theme, title, 12.5, foreground),
            container(text(theme, subtitle, 10.5, muted)).width(Length::Fill),
        ]
        .spacing(1)
        .width(Length::Fill),
        Space::new().width(8),
        icons::icon(
            icons::chevron_right().clone(),
            15.0,
            if enabled {
                theme.text_muted()
            } else {
                alpha(theme.text_muted(), 0.4)
            },
        ),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let item = container(button_align(content, Alignment::Start))
        .width(Length::Fill)
        .height(Length::Fixed(66.0))
        .padding(Padding::from([0.0, 11.0]));

    pressable(item, message, move |hover, press| {
        let background = if enabled {
            alpha(theme.accent(), 0.02 + 0.055 * hover + 0.045 * press)
        } else {
            alpha(theme.text_primary(), 0.02)
        };
        let border = if enabled {
            alpha(theme.accent(), 0.12 + 0.30 * hover + 0.10 * press)
        } else {
            alpha(theme.text_primary(), 0.06)
        };
        container::Style {
            background: Some(Background::Color(background)),
            text_color: Some(foreground),
            border: Border {
                color: border,
                width: 1.0,
                radius: 12.0.into(),
            },
            ..container::Style::default()
        }
    })
}

fn notice<'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    icon_color: iced::Color,
    message: &'a str,
) -> Element<'a, Message> {
    let content = row![
        icons::icon(icon, 13.0, icon_color),
        Space::new().width(8),
        container(text(theme, message, 10.0, theme.text_muted()))
            .width(Length::Fill)
            .align_y(Alignment::Center),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    container(content)
        .width(Length::Fill)
        .padding(Padding::from([9.0, 10.0]))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(icon_color, 0.055))),
            border: Border {
                color: alpha(icon_color, 0.14),
                width: 1.0,
                radius: 10.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

fn dialog_button<'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    label: &'a str,
    tone: DialogButtonTone,
    message: Option<Message>,
) -> Element<'a, Message> {
    let enabled = message.is_some();
    let (foreground, icon_color) = if enabled {
        match tone {
            DialogButtonTone::Danger => (theme.danger(), theme.danger()),
        }
    } else {
        (
            alpha(theme.text_muted(), 0.6),
            alpha(theme.text_muted(), 0.6),
        )
    };

    let content = row![
        icons::icon(icon, 14.0, icon_color),
        Space::new().width(7),
        strong(theme, label, 11.5, foreground),
    ]
    .align_y(Alignment::Center);

    let button = container(button_align(content, Alignment::Center))
        .width(Length::Fill)
        .height(Length::Fixed(40.0));

    pressable(button, message, move |hover, press| {
        let (background, border) = if !enabled {
            (
                alpha(theme.text_primary(), 0.025),
                alpha(theme.text_primary(), 0.06),
            )
        } else {
            match tone {
                DialogButtonTone::Danger => (
                    alpha(theme.danger(), 0.14 + 0.08 * hover + 0.06 * press),
                    alpha(theme.danger(), 0.32 + 0.18 * hover),
                ),
            }
        };
        container::Style {
            background: Some(Background::Color(background)),
            text_color: Some(foreground),
            border: Border {
                color: border,
                width: 1.0,
                radius: 11.0.into(),
            },
            ..container::Style::default()
        }
    })
}

fn surface_card<'a>(
    theme: &'a RdeTheme,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    container(content)
        .width(Length::Fill)
        .padding(Padding::from([14.0, 14.0]))
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(theme.text_primary(), 0.025))),
            border: Border {
                color: alpha(theme.text_primary(), 0.075),
                width: 1.0,
                radius: 14.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

fn footer<'a>(theme: &'a RdeTheme, mode: CaptureDialogMode) -> Element<'a, Message> {
    let (icon, hint) = match mode {
        CaptureDialogMode::Screenshot => (
            icons::image().clone(),
            "Salvo em ~/Pictures/screenshot_*.webp",
        ),
        CaptureDialogMode::Record => (icons::video().clone(), "Salvo em ~/Vídeos/recording_*.webm"),
    };

    row![
        icons::icon(icon, 12.0, theme.text_muted()),
        Space::new().width(6),
        text(theme, hint, 10.0, theme.text_muted()),
        Space::new().width(Length::Fill),
        text_button(
            theme,
            "Fechar",
            ButtonTone::Ghost,
            Some(Message::CloseOverlays),
        ),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}
